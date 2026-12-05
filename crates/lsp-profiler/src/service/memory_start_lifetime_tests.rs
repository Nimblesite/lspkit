//! Lifetime regressions for a failed `memory/start`. [PROF-MEMORY-START]
//!
//! `memory/start` opens the session before it runs the backend's first step.
//! When that step fails the client never receives the session id, so nothing
//! outside the manager can stop it: the failed start must release the session
//! itself, the way `memory/stop` and shutdown do.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use serde_json::{Value, json};

use super::{ProfilerEvents, ProfilerService};
use crate::error::ProfilerError;
use crate::memory::{MemoryAction, MemoryError, MemoryPayload};
use crate::runtime::{MemoryBackend, MemoryContext, Runtime, TypeQuery};
use crate::test_stubs::{Discard, StubRuntime, ack, direct_caps, temp_config};
use crate::wire::{MemoryCapabilities, methods};

/// Runtime identity.
const RUNTIME_ID: &str = "refusing";
/// Failed starts per test: below the manager's session capacity, so eviction
/// can never hide a leaked session.
const ATTEMPTS: usize = 8;
/// Why the backend refuses every start.
const REFUSED: &str = "tracking refused";
/// Where exports from the test service go.
const OUTPUT_DIR: &str = "lsp-profiler-memstart-lifetime";
/// How long the spawned child outlives the test's tracking attempts.
const CHILD_LIFE: &str = "600";

/// A backend that refuses every start and records what it was asked to do.
#[derive(Debug, Default)]
struct Refusing {
    /// Sessions whose start was attempted.
    started: Mutex<Vec<String>>,
    /// Sessions whose stop ran.
    stopped: Mutex<Vec<String>>,
}

impl Refusing {
    /// Sessions whose start was attempted.
    fn starts(&self) -> Vec<String> {
        lock(&self.started).clone()
    }

    /// Sessions whose stop ran.
    fn stops(&self) -> Vec<String> {
        lock(&self.stopped).clone()
    }

    /// Record `session_id` in `list`.
    fn push(list: &Mutex<Vec<String>>, session_id: &str) {
        lock(list).push(session_id.to_owned());
    }
}

/// `list` under its lock, poison-tolerant like the other lifetime tests.
fn lock(list: &Mutex<Vec<String>>) -> MutexGuard<'_, Vec<String>> {
    list.lock().unwrap_or_else(PoisonError::into_inner)
}

#[async_trait]
impl MemoryBackend for Refusing {
    fn capabilities(&self) -> MemoryCapabilities {
        direct_caps()
    }
    async fn start(&self, context: &MemoryContext) -> Result<MemoryAction, MemoryError> {
        Self::push(&self.started, &context.session_id);
        Err(MemoryError::Backend(REFUSED.to_owned()))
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
        Self::push(&self.stopped, &context.session_id);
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

/// A spawned idle process, killed when the test ends. The process table excludes
/// the test binary itself, so the runtime needs another live process to claim.
struct Child(std::process::Child);

impl Drop for Child {
    fn drop(&mut self) {
        drop(self.0.kill());
        drop(self.0.wait());
    }
}

/// A live process the refusing runtime can claim, on every platform.
fn child() -> Result<Child, String> {
    idle_command()
        .spawn()
        .map(Child)
        .map_err(|error| format!("cannot spawn a child process to track: {error}"))
}

/// A command that idles for [`CHILD_LIFE`] seconds: `sleep` on Unix, and the
/// same wait through PowerShell on Windows, which has no `sleep` binary.
fn idle_command() -> std::process::Command {
    if cfg!(windows) {
        let mut command = std::process::Command::new("powershell.exe");
        let _ = command.args([
            "-NoProfile",
            "-Command",
            "Start-Sleep",
            "-Seconds",
            CHILD_LIFE,
        ]);
        command
    } else {
        let mut command = std::process::Command::new("sleep");
        let _ = command.arg(CHILD_LIFE);
        command
    }
}

/// A `memory/start` request for `pid` on the refusing runtime.
fn start_params(pid: u32) -> Value {
    json!({"pid": i64::from(pid), "runtime": RUNTIME_ID})
}

/// A service whose only runtime is `runtime`.
fn service(runtime: Arc<dyn Runtime>) -> ProfilerService {
    let events: Arc<dyn ProfilerEvents> = Arc::new(Discard);
    ProfilerService::new(vec![runtime], temp_config(OUTPUT_DIR), events)
}

#[tokio::test]
async fn a_failed_memory_start_releases_the_session_it_opened() -> Result<(), String> {
    let tracked = child()?;
    let pid = tracked.0.id();
    let backend = Arc::new(Refusing::default());
    let runtime: Arc<dyn Runtime> = Arc::new(StubRuntime::with_memory(
        RUNTIME_ID,
        Some(pid),
        Arc::<Refusing>::clone(&backend),
    ));
    let service = service(Arc::clone(&runtime));
    let baseline = Arc::strong_count(&runtime);
    for _ in 0..ATTEMPTS {
        refuse_once(&service, pid).await?;
    }
    check_backend(&backend)?;
    check_manager(&runtime, baseline)
}

/// One refused `memory/start` through the real dispatch path.
async fn refuse_once(service: &ProfilerService, pid: u32) -> Result<(), String> {
    let error = service
        .handle(methods::MEMORY_START, start_params(pid))
        .await
        .err()
        .ok_or("a refused backend start still answered")?;
    match error {
        ProfilerError::Memory(MemoryError::Backend(message)) if message == REFUSED => Ok(()),
        other => Err(format!("unexpected error for a refused start: {other}")),
    }
}

/// Every attempted start must have reached the backend's `stop`.
fn check_backend(backend: &Refusing) -> Result<(), String> {
    let started = backend.starts();
    let stopped = backend.stops();
    if started.len() != ATTEMPTS {
        return Err(format!(
            "{} of {ATTEMPTS} starts reached the backend",
            started.len()
        ));
    }
    if stopped != started {
        return Err(format!(
            "a failed start never stopped its session: {} stops for {} starts",
            stopped.len(),
            started.len()
        ));
    }
    Ok(())
}

/// Every open session holds a clone of its runtime, so while the service is
/// alive the runtime's strong count is back at its pre-start baseline only if
/// the manager kept no session from the failed starts.
fn check_manager(runtime: &Arc<dyn Runtime>, baseline: usize) -> Result<(), String> {
    let retained = Arc::strong_count(runtime).saturating_sub(baseline);
    if retained != 0 {
        return Err(format!(
            "{retained} of {ATTEMPTS} failed starts left their sessions in the manager"
        ));
    }
    Ok(())
}
