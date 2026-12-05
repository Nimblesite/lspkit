//! Concurrent session cap enforcement. Implements [PROF-CPU-START].

use super::ProfilerService;
use crate::error::ProfilerError;

impl ProfilerService {
    /// Fail with [`ProfilerError::Other`] listing active sessions when the
    /// configured concurrent session cap is already reached ([PROF-CPU-START]).
    pub(super) async fn enforce_session_cap(&self) -> Result<(), ProfilerError> {
        let Some(cap) = self.inner.config.max_concurrent_sessions else {
            return Ok(());
        };
        let active = self.active_session_labels().await;
        if active.len() < cap {
            return Ok(());
        }
        let listing = if active.is_empty() {
            "none".to_owned()
        } else {
            active.join(", ")
        };
        Err(ProfilerError::Other(format!(
            "session cap of {cap} reached; active sessions: {listing}"
        )))
    }

    /// Sorted human-readable labels for every active CPU and memory session.
    async fn active_session_labels(&self) -> Vec<String> {
        let mut labels: Vec<String> = self
            .inner
            .cpu
            .list()
            .await
            .into_iter()
            .map(|info| format!("{} (cpu, pid {})", info.session_id, info.pid))
            .collect();
        labels.extend(
            self.inner
                .memory
                .active_ids()
                .await
                .into_iter()
                .map(|(id, pid)| format!("{id} (memory, pid {pid})")),
        );
        labels.sort();
        labels
    }
}
