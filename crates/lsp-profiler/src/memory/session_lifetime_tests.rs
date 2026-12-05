//! Lifetime regressions for memory sessions. [PROF-MEMORY-SESSION]
//!
//! A backend keeps per-session state (the .NET backend: a map entry and the
//! `heap-<id>` graph directory) until its `stop` runs. Every way a session
//! leaves the manager must reach that `stop`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError, Weak};

use async_trait::async_trait;

use super::{MAX_SESSIONS, MemorySessionManager, MemorySettings};
use crate::diagnostics::DiagnosticStyle;
use crate::memory::diagnostics::MemoryHotspotConfig;
use crate::memory::{MemoryAction, MemoryError, MemoryPayload};
use crate::runtime::{MemoryBackend, MemoryContext, Runtime, TypeQuery};
use crate::test_stubs::{StubRuntime, ack, direct_caps};
use crate::wire::MemoryCapabilities;

/// Runtime identity.
const RUNTIME_ID: &str = "holding";
/// Sessions a shutdown test opens.
const SHUTDOWN_SESSIONS: usize = 3;

/// A backend holding one marker per started session until `stop`.
#[derive(Debug, Default)]
struct Holding {
    /// Per-session backend state.
    sessions: Mutex<HashMap<String, Arc<()>>>,
}

impl Holding {
    /// A weak view of a started session's backend state.
    fn marker(&self, session_id: &str) -> Option<Weak<()>> {
        self.lock().get(session_id).map(Arc::downgrade)
    }

    /// The state map.
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Arc<()>>> {
        self.sessions.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[async_trait]
impl MemoryBackend for Holding {
    fn capabilities(&self) -> MemoryCapabilities {
        direct_caps()
    }
    async fn start(&self, context: &MemoryContext) -> Result<MemoryAction, MemoryError> {
        drop(self.lock().insert(context.session_id.clone(), Arc::new(())));
        Ok(ack())
    }
    async fn snapshot(&self, _context: &MemoryContext) -> Result<MemoryAction, MemoryError> {
        Ok(ack())
    }
    async fn diff(&self, _context: &MemoryContext) -> Result<MemoryAction, MemoryError> {
        Ok(ack())
    }
    async fn references(
        &self,
        _context: &MemoryContext,
        _query: &TypeQuery,
    ) -> Result<MemoryAction, MemoryError> {
        Ok(ack())
    }
    async fn objects_by_type(
        &self,
        _context: &MemoryContext,
        _query: &TypeQuery,
    ) -> Result<MemoryAction, MemoryError> {
        Ok(ack())
    }
    async fn gc_collect(&self, _context: &MemoryContext) -> Result<MemoryAction, MemoryError> {
        Ok(ack())
    }
    async fn stop(&self, context: &MemoryContext) -> Result<MemoryAction, MemoryError> {
        drop(self.lock().remove(&context.session_id));
        Ok(ack())
    }
    async fn parse(
        &self,
        _context: &MemoryContext,
        _output: &str,
    ) -> Result<MemoryPayload, MemoryError> {
        Ok(MemoryPayload::Ack)
    }
}

/// A manager with default scoring.
fn manager() -> MemorySessionManager {
    MemorySessionManager::new(MemorySettings {
        style: DiagnosticStyle::default(),
        hotspots: MemoryHotspotConfig::default(),
        output_dir: std::env::temp_dir().join("lsp-profiler-memory-lifetime"),
    })
}

/// Open and start `count` sessions as the service does; returns their markers.
async fn start_sessions(
    manager: &MemorySessionManager,
    backend: &Arc<Holding>,
    runtime: &Arc<dyn Runtime>,
    count: usize,
) -> Result<Vec<Weak<()>>, String> {
    let mut markers = Vec::with_capacity(count);
    for _ in 0..count {
        let context = manager
            .open(Arc::clone(runtime), std::process::id(), None)
            .await;
        drop(backend.start(&context).await.map_err(|e| e.to_string())?);
        markers.push(
            backend
                .marker(&context.session_id)
                .ok_or("the backend did not record the session")?,
        );
    }
    Ok(markers)
}

/// How many markers still have an owner.
fn alive(markers: &[Weak<()>]) -> usize {
    markers
        .iter()
        .filter(|marker| marker.strong_count() > 0)
        .count()
}

/// Build a [`Holding`] backend and its stub runtime.
fn holding_pair() -> (Arc<Holding>, Arc<dyn Runtime>) {
    let backend = Arc::new(Holding::default());
    let runtime: Arc<dyn Runtime> = Arc::new(StubRuntime::with_memory(
        RUNTIME_ID,
        None,
        Arc::<Holding>::clone(&backend),
    ));
    (backend, runtime)
}

#[tokio::test]
async fn an_evicted_memory_session_is_stopped_in_its_backend() -> Result<(), String> {
    let manager = manager();
    let (backend, runtime) = holding_pair();
    let markers = start_sessions(&manager, &backend, &runtime, MAX_SESSIONS + 1).await?;
    let held = alive(&markers);
    if held != MAX_SESSIONS {
        return Err(format!(
            "{held} backend sessions alive for {MAX_SESSIONS} open sessions: eviction never reached the backend's stop"
        ));
    }
    Ok(())
}

#[tokio::test]
async fn stopping_every_memory_session_releases_every_backend_session() -> Result<(), String> {
    let manager = manager();
    let (backend, runtime) = holding_pair();
    let markers = start_sessions(&manager, &backend, &runtime, SHUTDOWN_SESSIONS).await?;
    manager.stop_all().await;
    let held = alive(&markers);
    if held != 0 {
        return Err(format!("{held} backend sessions alive after stop_all"));
    }
    Ok(())
}
