//! Verifier-neutral orchestration service and command dispatcher.
//! Implements [LSP-VERIFY-INVARIANTS], [LSP-VERIFY-WIRE-METHODS], and [LSP-VERIFY-LIFETIMES].

use std::fmt::Debug;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock, RwLockReadGuard, RwLockWriteGuard};

use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::verify::adapters::{LeanBackend, MuroBackend};
use crate::verify::backend::{VerifierBackend, VerifyConfig, VerifyContext};
use crate::verify::commands::{self, Method};
use crate::verify::error::VerifyError;
use crate::verify::paths;
use crate::verify::state::{VerifyStore, refresh};
use crate::verify::wire::{
    DetectToolsParams, Freshness, GenerateTestsParams, GeneratedArtifactReport, ToolDetectionEntry,
    ToolDetectionReport, VerificationFileReport, VerificationWorkspaceReport, VerifyCapabilities,
    VerifyFileParams, VerifyWorkspaceParams,
};

/// Callback sink notified whenever workspace verification state changes.
pub trait VerifyEvents: Send + Sync + Debug {
    /// Called with the latest aggregated workspace report after state transitions.
    fn on_state_changed(&self, report: &VerificationWorkspaceReport);
}

/// Default no-op event sink.
#[derive(Debug, Default)]
pub struct NoopEvents;

impl VerifyEvents for NoopEvents {
    fn on_state_changed(&self, _report: &VerificationWorkspaceReport) {}
}

/// Verifier-neutral verification engine shared across all lspkit language servers.
#[derive(Debug)]
pub struct VerificationService {
    /// Mounted verifier backends (built-in Muro/Lean plus host-registered code bridges).
    backends: RwLock<Vec<Arc<dyn VerifierBackend>>>,
    /// Single-root verification state store with per-URI eviction.
    store: RwLock<VerifyStore>,
    /// Active verification configuration.
    config: RwLock<VerifyConfig>,
    /// Current workspace root, if set.
    workspace_root: RwLock<Option<PathBuf>>,
    /// Notification sink for state pushes.
    events: Arc<dyn VerifyEvents>,
}

impl VerificationService {
    /// Create a service with an explicit backend list and event sink.
    #[must_use]
    pub fn new(backends: Vec<Arc<dyn VerifierBackend>>, events: Arc<dyn VerifyEvents>) -> Self {
        Self {
            backends: RwLock::new(backends),
            store: RwLock::new(VerifyStore::new()),
            config: RwLock::new(VerifyConfig::default()),
            workspace_root: RwLock::new(None),
            events,
        }
    }

    /// Create a service pre-populated with built-in v1 adapters (`Muro`, `Lean 4`).
    #[must_use]
    pub fn with_default_backends(events: Arc<dyn VerifyEvents>) -> Self {
        let backends: Vec<Arc<dyn VerifierBackend>> =
            vec![Arc::new(MuroBackend::new()), Arc::new(LeanBackend::new())];
        Self::new(backends, events)
    }

    /// Register an additional host-owned backend (e.g. `SharpLsp`'s `LeanTesting`/`LeanCIL`/Sizzle).
    pub fn register_backend(&self, backend: Arc<dyn VerifierBackend>) {
        write(&self.backends).push(backend);
    }

    /// Update the active workspace root.
    pub fn set_workspace_root(&self, root: Option<PathBuf>) {
        *write(&self.workspace_root) = root.map(|p| lspkit::path::normalize_path(&p));
    }

    /// Replace the active configuration snapshot.
    pub fn update_config(&self, config: VerifyConfig) {
        *write(&self.config) = config;
    }

    /// Snapshot current execution context without holding any lock across `.await`.
    #[must_use]
    pub fn context(&self) -> VerifyContext {
        VerifyContext {
            workspace_root: read(&self.workspace_root).clone(),
            config: read(&self.config).clone(),
        }
    }

    /// Snapshot registered backends without holding the lock across `.await`.
    fn backends_snapshot(&self) -> Vec<Arc<dyn VerifierBackend>> {
        read(&self.backends).iter().map(Arc::clone).collect()
    }

    /// Immediately retire a document's freshness to `Stale` on edit (`didChange`).
    /// Returns the new monotonic document generation, or 0 when it was never verified.
    pub fn on_document_changed(&self, file_path: &Path) -> u64 {
        self.on_documents_changed([file_path])
    }

    /// Retire several documents at once, pushing one report for all of them. Returns the
    /// newest document generation, or 0 when none of them was ever verified.
    pub fn on_documents_changed<'a>(&self, files: impl IntoIterator<Item = &'a Path>) -> u64 {
        // Only a report turning stale changes what the UI shows: repeat keystrokes and
        // untracked files push nothing.
        let normalized: Vec<String> = files.into_iter().map(paths::normalize_string).collect();
        let (newest, snapshot) = self.with_store(|guard| {
            let turns_stale = normalized.iter().any(|file| {
                let report = guard.file_report(file);
                report.is_some_and(|report| report.freshness != Freshness::Stale)
            });
            let generations = normalized.iter().filter_map(|file| guard.mark_stale(file));
            let newest = generations.max().unwrap_or(0);
            (newest, turns_stale.then(|| guard.workspace_report()))
        });
        self.push(snapshot);
        newest
    }

    /// Evict per-URI state on `didClose` ([LSP-VERIFY-LIFETIMES]).
    pub fn forget_document(&self, file_path: &Path) {
        let normalized = paths::normalize_string(file_path);
        let snapshot = self.with_store(|guard| {
            guard.forget_document(&normalized);
            guard.workspace_report()
        });
        self.push(Some(snapshot));
    }

    /// Evict all stored verification state (solution switch or teardown).
    pub fn clear(&self) {
        let snapshot = self.with_store(|guard| {
            guard.clear();
            guard.workspace_report()
        });
        self.push(Some(snapshot));
    }

    /// Number of tracked documents currently retained in memory.
    #[must_use]
    pub fn tracked_document_count(&self) -> usize {
        read(&self.store).tracked_count()
    }

    /// Return the current workspace report snapshot.
    #[must_use]
    pub fn workspace_report(&self) -> VerificationWorkspaceReport {
        read(&self.store).workspace_report()
    }

    /// Return the latest stored file report for `file_path`, if any.
    #[must_use]
    pub fn file_report(&self, file_path: &Path) -> Option<VerificationFileReport> {
        let key = paths::normalize_string(file_path);
        read(&self.store).file_report(&key).cloned()
    }

    /// Advertise registered verifiers and capabilities (`lspVerify/capabilities`).
    pub async fn capabilities(&self) -> VerifyCapabilities {
        let ctx = self.context();
        let backends = self.backends_snapshot();
        let mut verifiers = Vec::with_capacity(backends.len());
        for backend in backends {
            verifiers.push(backend.info(&ctx).await);
        }
        VerifyCapabilities { verifiers }
    }

    /// Snapshot context with an optional request-level workspace root override.
    fn context_with_root(&self, override_root: Option<&str>) -> VerifyContext {
        let mut ctx = self.context();
        if let Some(root) = override_root {
            ctx.workspace_root = Some(lspkit::path::normalize_path(Path::new(root)));
        }
        ctx
    }

    /// Resolve a file path and the backend responsible for it.
    fn resolve_target(
        &self,
        ctx: &VerifyContext,
        file_path: &str,
        verifier_id: Option<&str>,
    ) -> Result<(PathBuf, Arc<dyn VerifierBackend>), VerifyError> {
        let resolved =
            paths::resolve_normalized(Path::new(file_path), ctx.workspace_root.as_deref());
        let backend = self.resolve_backend(ctx, verifier_id, &resolved)?;
        Ok((resolved, backend))
    }

    /// Probe installed tools and workspace proof files (`lspVerify/detectTools`).
    pub async fn detect_tools(&self, params: &DetectToolsParams) -> ToolDetectionReport {
        let ctx = self.context_with_root(params.workspace_root.as_deref());
        let backends = self.backends_snapshot();
        let scanned = scan_by_backend(ctx.workspace_root.as_deref(), &backends).await;
        let mut tools = Vec::with_capacity(backends.len());
        let mut active = Vec::new();
        for (backend, detected_files) in backends.into_iter().zip(scanned) {
            let info = backend.info(&ctx).await;
            let explicit = ctx.config.verifiers.iter().any(|v| v == &info.id);
            if explicit || !detected_files.is_empty() {
                active.push(info.id.clone());
            }
            tools.push(ToolDetectionEntry {
                verifier_id: info.id,
                display_name: info.display_name,
                available: info.available,
                version: info.version,
                resolved_path: None,
                install_hint: info.install_hint,
                detected_files,
            });
        }
        ToolDetectionReport {
            tools,
            active_verifiers: active,
            workspace_root: ctx.workspace_root.as_deref().map(paths::normalize_string),
        }
    }

    /// Verify one file (`lspVerify/verifyFile`).
    ///
    /// # Errors
    /// Returns [`VerifyError`] when no backend handles the file, a tool is missing,
    /// workspace trust blocks a custom path, or verification times out.
    pub async fn verify_file(
        &self,
        params: &VerifyFileParams,
    ) -> Result<VerificationFileReport, VerifyError> {
        self.verify_file_notifying(params, true).await
    }

    /// [`Self::verify_file`], pushing the workspace report only when `notify` is set.
    async fn verify_file_notifying(
        &self,
        params: &VerifyFileParams,
        notify: bool,
    ) -> Result<VerificationFileReport, VerifyError> {
        let ctx = self.context();
        let (resolved, backend) =
            self.resolve_target(&ctx, &params.file_path, params.verifier_id.as_deref())?;
        let key = paths::normalize_string(&resolved);
        let run_gen = self.begin_run(&key, notify);
        let result = backend.verify_file(&ctx, params).await;
        match result {
            Ok(mut report) => {
                // Stored under the key `begin_run` used, however the backend spells it.
                report.file_path.clone_from(&key);
                let (stored, ws_snapshot) = self.finish_run(report, run_gen);
                self.push(ws_snapshot.filter(|_| notify));
                Ok(stored)
            }
            Err(err) => {
                self.fail_run(&key, notify);
                Err(err)
            }
        }
    }

    /// Verify every matching proof file in the workspace (`lspVerify/verifyWorkspace`).
    ///
    /// # Errors
    /// Returns [`VerifyError::InvalidParams`] if no workspace root is configured.
    pub async fn verify_workspace(
        &self,
        params: &VerifyWorkspaceParams,
    ) -> Result<VerificationWorkspaceReport, VerifyError> {
        let ctx = self.context_with_root(params.workspace_root.as_deref());
        let root = ctx.workspace_root.clone().ok_or_else(|| {
            VerifyError::InvalidParams("workspace_root is required for verifyWorkspace".to_owned())
        })?;
        let backends = self.select_workspace_backends(&ctx, params.verifier_ids.as_deref());
        let scanned = scan_by_backend(Some(&root), &backends).await;
        for (backend, files) in backends.into_iter().zip(scanned) {
            for file in files {
                let file_params = VerifyFileParams {
                    file_path: file,
                    verifier_id: Some(backend.id().to_owned()),
                    content: None,
                    fuel: None,
                    timeout_secs: None,
                    generate_tests: params.generate_tests,
                };
                if let Err(err) = self.verify_file_notifying(&file_params, false).await {
                    tracing::warn!(
                        verifier = backend.id(),
                        error = %err,
                        "skipping workspace verification file error"
                    );
                }
            }
        }
        // One push for the whole run, not one full-report clone per file.
        let report = self.workspace_report();
        self.events.on_state_changed(&report);
        Ok(report)
    }

    /// Generate tests or Lean cross-check files (`lspVerify/generateTests`).
    ///
    /// # Errors
    /// Returns [`VerifyError`] when no backend handles the file or generation fails.
    pub async fn generate_tests(
        &self,
        params: &GenerateTestsParams,
    ) -> Result<GeneratedArtifactReport, VerifyError> {
        let ctx = self.context();
        let (_resolved, backend) =
            self.resolve_target(&ctx, &params.file_path, params.verifier_id.as_deref())?;
        backend.generate_tests(&ctx, params).await
    }

    /// Dispatch a `workspace/executeCommand` call (`<prefix>.lspVerify.<action>`).
    ///
    /// # Errors
    /// Returns [`VerifyError`] on unknown command, invalid JSON params, or backend failure.
    pub async fn dispatch_command(
        &self,
        prefix: &str,
        command: &str,
        params: Value,
    ) -> Result<Value, VerifyError> {
        let method = commands::method_for(prefix, command).ok_or_else(|| {
            VerifyError::InvalidParams(format!("unknown verify command '{command}'"))
        })?;
        match method {
            Method::Capabilities => serialize_result(&self.capabilities().await),
            Method::DetectTools => {
                let p: DetectToolsParams = decode_optional_params(params)?;
                serialize_result(&self.detect_tools(&p).await)
            }
            Method::VerifyFile => {
                let p: VerifyFileParams = decode_params(params)?;
                serialize_result(&self.verify_file(&p).await?)
            }
            Method::VerifyWorkspace => {
                let p: VerifyWorkspaceParams = decode_optional_params(params)?;
                serialize_result(&self.verify_workspace(&p).await?)
            }
            Method::GenerateTests => {
                let p: GenerateTestsParams = decode_params(params)?;
                serialize_result(&self.generate_tests(&p).await?)
            }
        }
    }

    /// Pick a backend by explicit ID or file extension/manifest match.
    fn resolve_backend(
        &self,
        ctx: &VerifyContext,
        explicit_id: Option<&str>,
        file_path: &Path,
    ) -> Result<Arc<dyn VerifierBackend>, VerifyError> {
        let backends = self.enabled_backends(ctx);
        if let Some(id) = explicit_id {
            return backends
                .into_iter()
                .find(|b| b.id() == id)
                .ok_or_else(|| VerifyError::VerifierNotFound(id.to_owned()));
        }
        backends
            .into_iter()
            .find(|b| b.handles_file(file_path))
            .ok_or_else(|| {
                VerifyError::VerifierNotFound(format!(
                    "no verifier handles {}",
                    file_path.display()
                ))
            })
    }

    /// Filter backends for a workspace scan.
    fn select_workspace_backends(
        &self,
        ctx: &VerifyContext,
        filter: Option<&[String]>,
    ) -> Vec<Arc<dyn VerifierBackend>> {
        let all = self.enabled_backends(ctx);
        let Some(ids) = filter else {
            return all;
        };
        if ids.is_empty() {
            return all;
        }
        all.into_iter()
            .filter(|b| ids.iter().any(|wanted| wanted == b.id()))
            .collect()
    }

    /// Backends `config.verifiers` enables: every registered one when the list is empty.
    fn enabled_backends(&self, ctx: &VerifyContext) -> Vec<Arc<dyn VerifierBackend>> {
        let enabled = &ctx.config.verifiers;
        self.backends_snapshot()
            .into_iter()
            .filter(|b| enabled.is_empty() || enabled.iter().any(|id| id == b.id()))
            .collect()
    }

    /// Capture current document generation and transition stored state to `Running`.
    /// A tracked document's ⟳ is pushed when `notify` is set.
    fn begin_run(&self, key: &str, notify: bool) -> u64 {
        let (cur_gen, snapshot) = self.with_store(|guard| {
            let cur_gen = guard.begin_run(key);
            let tracked = guard.file_report(key).is_some();
            (
                cur_gen,
                (notify && tracked).then(|| guard.workspace_report()),
            )
        });
        self.push(snapshot);
        cur_gen
    }

    /// Retire a failed run's tracked report to `Stale`, pushed when `notify` is set.
    fn fail_run(&self, key: &str, notify: bool) {
        let snapshot = self.with_store(|guard| {
            let tracked = guard.file_report(key).is_some();
            guard.fail_run(key);
            (notify && tracked).then(|| guard.workspace_report())
        });
        self.push(snapshot);
    }

    /// Run `change` on the store under its write lock, released before returning.
    fn with_store<R>(&self, change: impl FnOnce(&mut VerifyStore) -> R) -> R {
        change(&mut write(&self.store))
    }

    /// Send a workspace report to the event sink, if there is one.
    fn push(&self, snapshot: Option<VerificationWorkspaceReport>) {
        if let Some(report) = snapshot {
            self.events.on_state_changed(&report);
        }
    }

    /// Record a completed report if its run was not superseded. A superseded result with
    /// nothing newer to show comes back `Stale`: it describes text that is gone.
    fn finish_run(
        &self,
        mut report: VerificationFileReport,
        run_gen: u64,
    ) -> (VerificationFileReport, Option<VerificationWorkspaceReport>) {
        self.with_store(|guard| {
            let key = report.file_path.clone();
            let accepted = guard.record_report(report.clone(), run_gen);
            let final_report = guard.file_report(&key).cloned().unwrap_or_else(|| {
                refresh(&mut report, &Freshness::Stale);
                report
            });
            (final_report, accepted.then(|| guard.workspace_report()))
        })
    }
}

/// Deserialize a required JSON command parameter object.
fn decode_params<T: DeserializeOwned>(value: Value) -> Result<T, VerifyError> {
    serde_json::from_value(value).map_err(|err| VerifyError::InvalidParams(err.to_string()))
}

/// Deserialize an optional JSON command parameter object (treating `Null` as `{}`).
fn decode_optional_params<T: DeserializeOwned>(value: Value) -> Result<T, VerifyError> {
    let normalized = if value.is_null() {
        serde_json::json!({})
    } else {
        value
    };
    decode_params(normalized)
}

/// Serialize a command result into JSON.
fn serialize_result<T: serde::Serialize>(value: &T) -> Result<Value, VerifyError> {
    serde_json::to_value(value).map_err(|err| VerifyError::Other(err.to_string()))
}

/// One bounded workspace walk, off the async runtime, split into each backend's files
/// (aligned with `backends`). No root, or a failed walk, finds nothing.
async fn scan_by_backend(
    root: Option<&Path>,
    backends: &[Arc<dyn VerifierBackend>],
) -> Vec<Vec<String>> {
    let files = match root {
        Some(root) => {
            let (root, walkers) = (root.to_path_buf(), backends.to_vec());
            tokio::task::spawn_blocking(move || {
                paths::scan_workspace_files(&root, |path| {
                    walkers.iter().any(|backend| backend.handles_file(path))
                })
            })
            .await
            .unwrap_or_else(|err| {
                tracing::warn!(error = %err, "workspace proof-file scan failed");
                Vec::new()
            })
        }
        None => Vec::new(),
    };
    backends
        .iter()
        .map(|backend| {
            files
                .iter()
                .filter(|file| backend.handles_file(Path::new(file)))
                .cloned()
                .collect()
        })
        .collect()
}

/// Read `lock`, recovering the state a panicking writer left behind rather than
/// silently dropping it ([LSP-VERIFY-LIFETIMES]).
fn read<T>(lock: &RwLock<T>) -> RwLockReadGuard<'_, T> {
    lock.read().unwrap_or_else(|poisoned| {
        tracing::warn!("recovering verify state after a panic");
        poisoned.into_inner()
    })
}

/// Write `lock`, recovering the state a panicking writer left behind.
fn write<T>(lock: &RwLock<T>) -> RwLockWriteGuard<'_, T> {
    lock.write().unwrap_or_else(|poisoned| {
        tracing::warn!("recovering verify state after a panic");
        poisoned.into_inner()
    })
}
