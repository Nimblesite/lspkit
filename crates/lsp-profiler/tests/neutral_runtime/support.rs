//! A live child process to profile and the service that profiles it.

use std::process::Command;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use lsp_profiler::{ProfilerConfig, ProfilerError, ProfilerEvents, ProfilerService, Runtime};
use serde_json::Value;

use crate::runtime::{CourierRuntime, ScriptedRuntime};

/// How long a child idles: far longer than any suite.
const CHILD_LIFE: &str = "600";
/// Bounds a regression that would otherwise hang a wait.
pub const GUARD: Duration = Duration::from_secs(30);

/// A spawned idle process, killed when the test ends.
pub struct Child(std::process::Child);

impl Child {
    /// Start an idle process the test runtimes can claim, on every platform.
    pub fn spawn() -> std::io::Result<Self> {
        idle_command().spawn().map(Self)
    }

    /// The child's PID.
    pub fn pid(&self) -> u32 {
        self.0.id()
    }

    /// Whether the child has exited.
    pub fn exited(&mut self) -> bool {
        self.0.try_wait().is_ok_and(|status| status.is_some())
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        drop(self.0.kill());
        drop(self.0.wait());
    }
}

/// `sleep` on Unix; the same wait through PowerShell on Windows.
fn idle_command() -> Command {
    if cfg!(windows) {
        let mut command = Command::new("powershell.exe");
        let _ = command.args([
            "-NoProfile",
            "-Command",
            "Start-Sleep",
            "-Seconds",
            CHILD_LIFE,
        ]);
        command
    } else {
        let mut command = Command::new("sleep");
        let _ = command.arg(CHILD_LIFE);
        command
    }
}

/// Every notification and diagnostics change the service sent, in order.
#[derive(Debug, Default)]
pub struct Recorder {
    /// Raw `(method, params)` notifications.
    events: Mutex<Vec<(String, Value)>>,
    /// Each `diagnostics_changed` URI batch.
    diag_changes: Mutex<Vec<Vec<String>>>,
    /// Each `show_document(uri, external)` request.
    shown_docs: Mutex<Vec<(String, bool)>>,
    /// Each work-done progress lifecycle event (`"begin"`, `"report"`, `"end"`).
    progress_events: Mutex<Vec<(String, String)>>,
}

impl Recorder {
    /// The params of every `method` notification so far.
    pub fn sent(&self, method: &str) -> Vec<Value> {
        let sent = self.events.lock().unwrap_or_else(PoisonError::into_inner);
        sent.iter()
            .filter(|(m, _)| m == method)
            .map(|(_, p)| p.clone())
            .collect()
    }

    /// Every `diagnostics_changed` URI batch recorded so far.
    pub fn diagnostics_changes(&self) -> Vec<Vec<String>> {
        self.diag_changes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Every `(uri, external)` passed to `show_document` so far.
    pub fn shown_documents(&self) -> Vec<(String, bool)> {
        self.shown_docs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Every `(kind, token)` work-done progress event recorded so far.
    pub fn progress_lifecycle(&self) -> Vec<(String, String)> {
        self.progress_events
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

#[async_trait]
impl ProfilerEvents for Recorder {
    async fn notify(&self, method: &'static str, params: Value) {
        let mut sent = self.events.lock().unwrap_or_else(PoisonError::into_inner);
        sent.push((method.to_owned(), params));
    }

    async fn diagnostics_changed(&self, uris: Vec<String>) {
        let mut changes = self
            .diag_changes
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        changes.push(uris);
    }

    async fn show_document(&self, uri: &str, external: bool) -> Result<bool, String> {
        self.shown_docs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((uri.to_owned(), external));
        Ok(true)
    }

    async fn progress_begin(&self, token: &str, _title: &str, _cancellable: bool) {
        self.progress_events
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(("begin".to_owned(), token.to_owned()));
    }

    async fn progress_report(&self, token: &str, _message: &str) {
        self.progress_events
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(("report".to_owned(), token.to_owned()));
    }

    async fn progress_end(&self, token: &str, _message: Option<&str>) {
        self.progress_events
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(("end".to_owned(), token.to_owned()));
    }
}

/// The service with both test runtimes, claiming `claimed`, writing under `output`.
pub fn service(claimed: &[u32], output: &std::path::Path) -> (ProfilerService, Arc<Recorder>) {
    let scripted: Arc<dyn Runtime> = Arc::new(ScriptedRuntime::new(claimed.to_vec()));
    let courier: Arc<dyn Runtime> = Arc::new(CourierRuntime::new(claimed.to_vec()));
    let recorder = Arc::new(Recorder::default());
    let events: Arc<dyn ProfilerEvents> = Arc::<Recorder>::clone(&recorder);
    let config = ProfilerConfig {
        output_dir: output.to_path_buf(),
        ..ProfilerConfig::default()
    };
    (
        ProfilerService::new(vec![scripted, courier], config, events),
        recorder,
    )
}

/// Call `method` and return its result.
pub async fn call(service: &ProfilerService, method: &str, params: Value) -> Value {
    let answer = service.handle(method, params).await;
    assert!(answer.is_ok(), "{method} failed: {answer:?}");
    answer.unwrap_or_default()
}

/// Call `method` and return the error code it must fail with.
pub async fn refused(service: &ProfilerService, method: &str, params: Value) -> (i64, String) {
    let answer = service.handle(method, params).await;
    assert!(answer.is_err(), "{method} must fail: {answer:?}");
    answer
        .err()
        .map_or((0, String::new()), |error: ProfilerError| {
            (error.code(), error.to_string())
        })
}

/// The JSON at `pointer` inside `value`, or `null` when absent.
pub fn at<'a>(value: &'a Value, pointer: &str) -> &'a Value {
    value.pointer(pointer).unwrap_or(&Value::Null)
}
