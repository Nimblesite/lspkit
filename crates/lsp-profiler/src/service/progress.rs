//! Live CPU progress notifications and LSP work-done progress lifecycle
//! ([PROF-CPU-PROGRESS]).
//!
//! [PROF-CPU-PROGRESS] The task holds only a weak back-reference, upgraded
//! per tick, so it never keeps a dropped service (and its transport) alive.

use std::collections::HashSet;
use std::sync::{Mutex, PoisonError, Weak};
use std::time::Duration;

use tracing::{debug, warn};

use super::{Inner, ProfilerService};
use crate::wire::{ProfileProgress, methods};

/// How often a live session publishes progress.
const PROGRESS_INTERVAL: Duration = Duration::from_secs(1);

/// Tracks active work-done progress tokens so `progress_end` fires at most once
/// per session regardless of whether stop, cancel, timeout or shutdown wins.
#[derive(Debug, Default)]
pub(super) struct ProgressTracker {
    /// Tokens that received `progress_begin` and have not yet received `progress_end`.
    active: Mutex<HashSet<String>>,
}

impl ProgressTracker {
    /// Mark `token` active and emit `progress_begin`.
    pub(super) async fn begin(&self, inner: &Inner, token: &str) {
        let inserted = self
            .active
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(token.to_owned());
        if inserted {
            inner
                .events
                .progress_begin(token, "CPU profiling", true)
                .await;
        }
    }

    /// Emit `progress_end` once when `token` is still active.
    pub(super) async fn end(&self, inner: &Inner, token: &str, message: Option<&str>) {
        let removed = self
            .active
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(token);
        if removed {
            inner.events.progress_end(token, message).await;
        }
    }

    /// End every still-active token (used on service shutdown).
    pub(super) async fn end_all(&self, inner: &Inner) {
        let tokens: Vec<String> = {
            let mut guard = self.active.lock().unwrap_or_else(PoisonError::into_inner);
            guard.drain().collect()
        };
        for token in tokens {
            inner.events.progress_end(&token, None).await;
        }
    }
}

/// Spawn the notifier for one session. It ends when the session leaves the
/// manager or the service is dropped.
pub(super) fn spawn(service: Weak<Inner>, session_id: String) {
    let _task = tokio::spawn(async move {
        let mut ticker = tokio::time::interval(PROGRESS_INTERVAL);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            let _tick = ticker.tick().await;
            let Some(inner) = service.upgrade() else {
                debug!(%session_id, "progress notifier outlived its service");
                return;
            };
            if !publish(&inner, &session_id).await {
                inner.progress.end(&inner, &session_id, None).await;
                return;
            }
        }
    });
}

/// Publish one progress notification; `false` once the session is gone.
async fn publish(inner: &Inner, session_id: &str) -> bool {
    let Some(progress) = inner.cpu.progress(session_id, &inner.config.hotspots).await else {
        debug!(%session_id, "progress notifier finished");
        return false;
    };
    let summary = format_summary(&progress);
    inner.events.progress_report(session_id, &summary).await;
    match serde_json::to_value(&progress) {
        Ok(params) => inner.events.notify(methods::CPU_PROGRESS, params).await,
        Err(error) => warn!(%error, "cannot encode progress"),
    }
    true
}

/// Human-readable one-line work-done progress message.
fn format_summary(progress: &ProfileProgress) -> String {
    match progress.top_function.as_deref() {
        Some(top) => format!(
            "{} samples ({:.1}s) — {top}",
            progress.sample_count, progress.duration_secs
        ),
        None => format!(
            "{} samples ({:.1}s)",
            progress.sample_count, progress.duration_secs
        ),
    }
}

impl ProfilerService {
    /// Handle LSP `window/workDoneProgress/cancel` for `token` ([PROF-CPU-PROGRESS]).
    /// Stops the matching CPU session and ends its work-done progress; returns
    /// `true` if `token` matched a running session.
    pub async fn cancel_progress(&self, token: &str) -> bool {
        let stopped = self.inner.cpu.stop(token).await.is_ok();
        if stopped {
            self.inner
                .progress
                .end(&self.inner, token, Some("cancelled"))
                .await;
        }
        stopped
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_summary_includes_top_function_when_present() {
        let with_top = ProfileProgress {
            session_id: "s1".to_owned(),
            sample_count: 42,
            duration_secs: 1.5,
            top_function: Some("hot::spin".to_owned()),
        };
        assert_eq!(format_summary(&with_top), "42 samples (1.5s) — hot::spin");

        let without_top = ProfileProgress {
            top_function: None,
            ..with_top
        };
        assert_eq!(format_summary(&without_top), "42 samples (1.5s)");
    }
}
