//! CPU sessions. Implements [PROF-CPU-SESSIONS].
//!
//! One session per PID. Each session owns its backend's [`SamplerHandle`] and
//! drains batches into its [`ProfileData`] on demand — on progress ticks,
//! listings, snapshots and stop — through the runtime's frame filter.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use tokio::sync::Mutex;
use tracing::{debug, info};

use crate::aggregate::{HotspotConfig, ProfileData, saturating_i64};
use crate::clock::rfc3339_now;
use crate::error::ProfilerError;
use crate::runtime::Runtime;
use crate::sampler::{SampleBatch, SamplerHandle, SamplerStop};
use crate::wire::{HotFunction, ProfileProgress, ProfileSessionInfo, StartProfileResult};

/// Most recordings kept for sessions that ended but were never stopped; the
/// oldest is dropped beyond this. [PROF-CPU-SESSIONS]
pub const MAX_ENDED_SESSIONS: usize = 8;

/// One active CPU session.
struct CpuSession {
    /// Public identifier used by progress, snapshot, listing, and stop requests.
    session_id: String,
    /// Runtime supplies frame filtering and export identity for this recording.
    runtime: Arc<dyn Runtime>,
    /// Monotonic origin used for duration limits and elapsed recording time.
    started_at: Instant,
    /// Wall-clock start timestamp presented in session metadata.
    started_at_iso: String,
    /// Incrementally aggregated samples drained from the backend.
    data: ProfileData,
    /// Backend consumer used to drain samples and coordinate barriers or stop.
    sampler: SamplerHandle,
    /// Requested sampling frequency, also the fallback batch-weight denominator.
    sample_rate: u64,
    /// Whether idle thread stacks contribute to the aggregate.
    include_idle: bool,
    /// The requested duration: sampling ends there, so recorded time does too.
    limit: Option<Duration>,
}

impl CpuSession {
    /// Initial recording state for one attached runtime sampler.
    fn new(
        runtime: Arc<dyn Runtime>,
        sampler: SamplerHandle,
        sample_rate: u64,
        limit: Option<Duration>,
    ) -> Self {
        Self {
            session_id: mint_id("prof", 0),
            runtime,
            started_at: sampler.started_at(),
            started_at_iso: rfc3339_now(),
            data: ProfileData::default(),
            sampler,
            sample_rate,
            include_idle: false,
            limit,
        }
    }

    /// The public start identity, derived from the same session metadata as listings.
    fn started(&self) -> StartProfileResult {
        let info = self.info();
        StartProfileResult {
            session_id: info.session_id,
            pid: info.pid,
            runtime: info.runtime,
            runtime_version: info.runtime_version,
            started_at: info.started_at,
        }
    }

    /// Seconds recorded: the time since start, capped at the requested
    /// duration once the session has ended by itself ([PROF-CPU-SESSIONS]).
    fn recorded_secs(&self) -> f64 {
        let elapsed = self.started_at.elapsed();
        self.limit
            .map_or(elapsed, |limit| elapsed.min(limit))
            .as_secs_f64()
    }

    /// True once a requested duration has elapsed or the producer is gone (its
    /// target exited): the session ended by itself and only its recording
    /// remains, kept for the next `stop` ([PROF-CPU-SESSIONS]).
    fn ended(&self) -> bool {
        self.sampler.receiver.is_closed()
            || self
                .limit
                .is_some_and(|limit| self.started_at.elapsed() >= limit)
    }

    /// Seconds one batch represents when the backend gives no weight.
    fn weight(&self) -> f64 {
        1.0 / f64::from(u32::try_from(self.sample_rate).unwrap_or(u32::MAX).max(1))
    }

    /// Share the same batch weighting and frame filtering at every sampler barrier.
    fn collector(&mut self) -> (&mut SamplerHandle, impl FnMut(SampleBatch) + '_) {
        let (weight, include_idle) = (self.weight(), self.include_idle);
        let (data, runtime) = (&mut self.data, &self.runtime);
        (&mut self.sampler, move |batch| {
            data.ingest(&batch, weight, include_idle, runtime.frame_filter());
        })
    }

    /// Finish the producer and ingest every final batch before reporting a stop.
    async fn finish(&mut self) {
        let (sampler, collect) = self.collector();
        sampler.stop(collect).await;
        self.drain();
    }

    /// Drain every pending batch into the aggregate.
    fn drain(&mut self) {
        let weight = self.weight();
        let mut batches = 0_u64;
        while let Ok(batch) = self.sampler.receiver.try_recv() {
            self.data.ingest(
                &batch,
                weight,
                self.include_idle,
                self.runtime.frame_filter(),
            );
            batches += 1;
        }
        if batches > 0 {
            debug!(session_id = %self.session_id, batches, total = self.data.total_samples, "drained sample batches");
        }
    }

    /// Project current recording state into the session-listing wire model.
    fn info(&self) -> ProfileSessionInfo {
        ProfileSessionInfo {
            session_id: self.session_id.clone(),
            pid: i64::from(self.sampler.pid),
            runtime: self.runtime.id().to_owned(),
            runtime_version: self.sampler.runtime_version.clone(),
            started_at: self.started_at_iso.clone(),
            sample_count: saturating_i64(self.data.total_samples),
            duration_secs: self.recorded_secs(),
        }
    }

    /// Clone the aggregate and metadata needed for an independent report.
    fn recorded(&self) -> RecordedProfile {
        RecordedProfile {
            session_id: self.session_id.clone(),
            pid: self.sampler.pid,
            runtime: Arc::clone(&self.runtime),
            duration_secs: self.recorded_secs(),
            sample_rate: self.sample_rate,
            data: self.data.clone(),
        }
    }

    /// Current progress from this recording's own aggregate.
    fn progress(&mut self, hotspots: &HotspotConfig) -> ProfileProgress {
        self.drain();
        let info = self.info();
        ProfileProgress {
            session_id: info.session_id,
            sample_count: info.sample_count,
            duration_secs: info.duration_secs,
            top_function: hottest_by_self(&self.data.hot_functions(hotspots)),
        }
    }
}

/// Everything recorded by a session, ready for reporting.
#[derive(Debug, Clone)]
pub struct RecordedProfile {
    /// Session identifier.
    pub session_id: String,
    /// Profiled process.
    pub pid: u32,
    /// Runtime that owned the session.
    pub runtime: Arc<dyn Runtime>,
    /// Seconds recorded.
    pub duration_secs: f64,
    /// Samples per second.
    pub sample_rate: u64,
    /// The aggregate.
    pub data: ProfileData,
}

/// Every CPU session of one language server. Clones share the table, so a
/// clone can drive the live-progress task.
#[derive(Clone, Default)]
pub struct CpuSessionManager {
    /// Shared live-session table keyed by public session identifier.
    sessions: Arc<Mutex<HashMap<String, Arc<SessionEntry>>>>,
}

/// Stable identity and stop control, independent of the recording's async lock.
struct SessionEntry {
    /// Profiled process ID used to enforce one active session per process.
    pid: u32,
    /// Lock-free stop signal available even while recording state is locked.
    stop: SamplerStop,
    /// Recording state, removed at stop while its identity remains available.
    state: Mutex<Option<CpuSession>>,
}

impl std::fmt::Debug for CpuSessionManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CpuSessionManager").finish_non_exhaustive()
    }
}

impl CpuSessionManager {
    /// Fail when `pid` already has a session that is still recording.
    ///
    /// # Errors
    ///
    /// Returns [`ProfilerError::AlreadyProfiling`].
    pub async fn ensure_free(&self, pid: u32) -> Result<(), ProfilerError> {
        refuse_recorded(&*self.sessions.lock().await, pid)
    }

    /// Register a freshly attached sampler as a session.
    ///
    /// # Errors
    ///
    /// Returns [`ProfilerError::AlreadyProfiling`] if the PID gained a session meanwhile.
    pub async fn adopt(
        &self,
        runtime: Arc<dyn Runtime>,
        sampler: SamplerHandle,
        sample_rate: u64,
        limit: Option<Duration>,
    ) -> Result<StartProfileResult, ProfilerError> {
        let session = CpuSession::new(runtime, sampler, sample_rate, limit);
        let started = session.started();
        self.register(session).await?;
        info!(session_id = %started.session_id, pid = started.pid, runtime = %started.runtime, sample_rate, "profiling session started");
        Ok(started)
    }

    /// Insert the stable identity without holding the registry across recording work.
    /// The PID check and the insert share one lock, so concurrent starts on one
    /// process cannot both succeed.
    async fn register(&self, session: CpuSession) -> Result<(), ProfilerError> {
        let session_id = session.session_id.clone();
        let entry = Arc::new(SessionEntry {
            pid: session.sampler.pid,
            stop: session.sampler.stop_control(),
            state: Mutex::new(Some(session)),
        });
        register(&mut *self.sessions.lock().await, session_id, entry)
    }

    /// Stop a session, wait for its producer's last batch, and return the recording.
    ///
    /// # Errors
    ///
    /// Returns [`ProfilerError::SessionNotFound`] for an unknown ID.
    pub async fn stop(&self, session_id: &str) -> Result<RecordedProfile, ProfilerError> {
        let entry = self.entry(session_id).await?;
        entry.stop.request();
        let mut session = entry
            .state
            .lock()
            .await
            .take()
            .ok_or_else(|| ProfilerError::SessionNotFound(session_id.to_owned()))?;
        drop(self.sessions.lock().await.remove(session_id));
        session.finish().await;
        info!(
            session_id,
            total = session.data.total_samples,
            "session stopped"
        );
        Ok(session.recorded())
    }

    /// The recording so far, without stopping.
    ///
    /// # Errors
    ///
    /// Returns [`ProfilerError::SessionNotFound`] for an unknown ID.
    pub async fn snapshot(&self, session_id: &str) -> Result<RecordedProfile, ProfilerError> {
        let entry = self.entry(session_id).await?;
        let mut state = entry.state.lock().await;
        let recorded = snapshot_of(state.as_mut(), session_id).await;
        drop(state);
        recorded
    }

    /// Clone under the registry lock, then await only this recording's lock.
    async fn entry(&self, session_id: &str) -> Result<Arc<SessionEntry>, ProfilerError> {
        self.sessions
            .lock()
            .await
            .get(session_id)
            .map(Arc::clone)
            .ok_or_else(|| ProfilerError::SessionNotFound(session_id.to_owned()))
    }

    /// Live progress for one session; `None` once it has ended.
    /// Implements [PROF-CPU-PROGRESS].
    pub async fn progress(
        &self,
        session_id: &str,
        hotspots: &HotspotConfig,
    ) -> Option<ProfileProgress> {
        let entry = self.entry(session_id).await.ok()?;
        entry
            .state
            .lock()
            .await
            .as_mut()
            .filter(|session| !session.ended())
            .map(|session| session.progress(hotspots))
    }

    /// Every active session; one past its duration has ended and is not listed.
    pub async fn list(&self) -> Vec<ProfileSessionInfo> {
        let entries: Vec<_> = self
            .sessions
            .lock()
            .await
            .values()
            .map(Arc::clone)
            .collect();
        let mut listed = Vec::new();
        for entry in entries {
            let mut state = entry.state.lock().await;
            if let Some(session) = state.as_mut().filter(|session| !session.ended()) {
                session.drain();
                listed.push(session.info());
            }
        }
        listed
    }

    /// Signal every session to stop. Called on shutdown.
    pub async fn stop_all(&self) {
        let entries: Vec<_> = self
            .sessions
            .lock()
            .await
            .drain()
            .map(|(_, entry)| entry)
            .collect();
        if !entries.is_empty() {
            info!(count = entries.len(), "stopping all profiling sessions");
        }
        for entry in entries {
            entry.stop.request();
        }
    }
}

/// Drain a live session's producer into its recording, then report it.
async fn snapshot_of(
    session: Option<&mut CpuSession>,
    session_id: &str,
) -> Result<RecordedProfile, ProfilerError> {
    let session = session.ok_or_else(|| ProfilerError::SessionNotFound(session_id.to_owned()))?;
    let (sampler, collect) = session.collector();
    sampler.snapshot(collect).await?;
    session.drain();
    Ok(session.recorded())
}

/// Register `entry` unless its process is already recorded, then evict ended sessions.
fn register(
    sessions: &mut HashMap<String, Arc<SessionEntry>>,
    session_id: String,
    entry: Arc<SessionEntry>,
) -> Result<(), ProfilerError> {
    refuse_recorded(sessions, entry.pid)?;
    drop(sessions.insert(session_id, entry));
    evict_ended(sessions);
    Ok(())
}

/// Drop the oldest ended recordings beyond [`MAX_ENDED_SESSIONS`], so a
/// client that never stops its sessions cannot grow the registry.
/// A recording that is busy (locked by a snapshot or stop) is never evicted.
/// [PROF-CPU-SESSIONS]
fn evict_ended(sessions: &mut HashMap<String, Arc<SessionEntry>>) {
    let mut ended: Vec<(Instant, String)> = sessions
        .iter()
        .filter_map(|(id, entry)| ended_at(entry).map(|started| (started, id.clone())))
        .collect();
    ended.sort_unstable();
    let excess = ended.len().saturating_sub(MAX_ENDED_SESSIONS);
    for (_, id) in ended.into_iter().take(excess) {
        if let Some(entry) = sessions.remove(&id) {
            entry.stop.request();
            debug!(session_id = %id, "dropped an ended recording that was never stopped");
        }
    }
}

/// Refuse `pid` while a session still records it. An ended recording, kept
/// only so `stop` can return it, does not hold its process. [PROF-CPU-SESSIONS]
fn refuse_recorded(
    sessions: &HashMap<String, Arc<SessionEntry>>,
    pid: u32,
) -> Result<(), ProfilerError> {
    match sessions
        .iter()
        .find(|(_, entry)| entry.pid == pid && ended_at(entry).is_none())
    {
        Some((session_id, _)) => Err(ProfilerError::AlreadyProfiling {
            pid,
            session_id: session_id.clone(),
        }),
        None => Ok(()),
    }
}

/// When an idle, ended session started; `None` while it records or is busy.
fn ended_at(entry: &SessionEntry) -> Option<Instant> {
    let state = entry.state.try_lock().ok()?;
    state
        .as_ref()
        .filter(|session| session.ended())
        .map(|session| session.started_at)
}

/// A unique identifier: `<prefix>-<8 hex>-<sequence hex>`.
#[must_use]
pub fn mint_id(prefix: &str, sequence: u64) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let tie_break = COUNTER.fetch_add(1, Ordering::Relaxed);
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default();
    let secs_low = u32::try_from(now.as_secs() % u64::from(u32::MAX)).unwrap_or(0);
    let mixed = now
        .subsec_nanos()
        .wrapping_mul(2_654_435_761)
        .wrapping_add(secs_low);
    format!(
        "{prefix}-{mixed:08x}-{:x}",
        sequence.wrapping_add(tie_break)
    )
}

/// The function the program spends its own time in: the most self samples,
/// ties broken by name. Ranked by inclusive samples, the root of every whole
/// stack would always be the hottest [PROF-CPU-PROGRESS].
fn hottest_by_self(functions: &[HotFunction]) -> Option<String> {
    functions
        .iter()
        .max_by(|a, b| {
            a.self_samples
                .cmp(&b.self_samples)
                .then_with(|| b.name.cmp(&a.name))
        })
        .map(|hot| hot.name.clone())
}

#[cfg(test)]
#[path = "session_lifetime_tests.rs"]
mod lifetime_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn hot(name: &str, samples: i64, self_samples: i64) -> HotFunction {
        HotFunction {
            name: name.to_owned(),
            file: None,
            line: None,
            samples,
            percentage: 0.0,
            self_samples,
            self_percentage: 0.0,
        }
    }

    // [PROF-CPU-PROGRESS] The live top function is where the time is spent,
    // never the root every whole stack shares.
    #[test]
    fn progress_names_the_function_with_the_most_self_samples() {
        let functions = [hot("main", 10, 0), hot("spin", 9, 9), hot("helper", 9, 1)];
        assert_eq!(hottest_by_self(&functions).as_deref(), Some("spin"));
    }

    #[test]
    fn progress_breaks_equal_self_samples_by_name() {
        let functions = [hot("zeta", 4, 4), hot("alpha", 4, 4)];
        assert_eq!(hottest_by_self(&functions).as_deref(), Some("alpha"));
        assert_eq!(hottest_by_self(&[]), None);
    }

    #[test]
    fn minted_ids_are_unique_and_prefixed() {
        let ids: std::collections::HashSet<String> =
            (0..1000).map(|n| mint_id("prof", n)).collect();
        assert_eq!(ids.len(), 1000);
        assert!(ids.iter().all(|id| id.starts_with("prof-")));
    }
}
