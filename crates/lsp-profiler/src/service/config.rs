//! Service configuration and host event transport trait ([PROF-SERVICE],
//! [PROF-HOST-CONFIG]).

use std::path::PathBuf;

use async_trait::async_trait;
use serde_json::Value;

use crate::aggregate::HotspotConfig;
use crate::diagnostics::DiagnosticStyle;
use crate::memory::diagnostics::MemoryHotspotConfig;

/// Delivers server-to-client notifications for the host's transport.
#[async_trait]
pub trait ProfilerEvents: Send + Sync + std::fmt::Debug {
    /// Send notification `method` with `params`.
    async fn notify(&self, method: &'static str, params: Value);

    /// Called when the service's per-URI diagnostics changed ([PROF-DIAGNOSTICS]).
    /// Hosts republish each named URI with their own diagnostics merged with
    /// [`crate::ProfilerService::diagnostics_for`] ([PROF-HOST-DIAGNOSTICS]).
    async fn diagnostics_changed(&self, _uris: Vec<String>) {}

    /// Request that the client open `uri` via `window/showDocument`
    /// ([PROF-EXPORT]). Returns whether the client opened it.
    ///
    /// # Errors
    ///
    /// Returns a message when the host cannot deliver the request.
    async fn show_document(&self, _uri: &str, _external: bool) -> Result<bool, String> {
        Ok(false)
    }

    /// Begin a work-done progress stream for a CPU session ([PROF-CPU-PROGRESS]).
    async fn progress_begin(&self, _token: &str, _title: &str, _cancellable: bool) {}

    /// Update a running work-done progress stream ([PROF-CPU-PROGRESS]).
    async fn progress_report(&self, _token: &str, _message: &str) {}

    /// End a work-done progress stream ([PROF-CPU-PROGRESS]).
    async fn progress_end(&self, _token: &str, _message: Option<&str>) {}
}

/// Tunables of a service.
#[derive(Debug, Clone)]
pub struct ProfilerConfig {
    /// Diagnostic branding.
    pub style: DiagnosticStyle,
    /// CPU hotspot thresholds.
    pub hotspots: HotspotConfig,
    /// Memory hotspot thresholds.
    pub memory_hotspots: MemoryHotspotConfig,
    /// Directory for exported artifacts.
    pub output_dir: PathBuf,
    /// Maximum concurrent active CPU and memory sessions; `None` is unlimited
    /// ([PROF-CPU-START]).
    pub max_concurrent_sessions: Option<usize>,
}

impl Default for ProfilerConfig {
    fn default() -> Self {
        Self {
            style: DiagnosticStyle::default(),
            hotspots: HotspotConfig::default(),
            memory_hotspots: MemoryHotspotConfig::default(),
            output_dir: std::env::temp_dir().join("lsp-profiler"),
            max_concurrent_sessions: None,
        }
    }
}
