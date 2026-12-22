//! Verifier backend trait, configuration, and execution context.
//! Implements [LSP-VERIFY-BOUNDARY] and [LSP-VERIFY-INVARIANTS].

use std::collections::BTreeMap;
use std::fmt::Debug;
use std::path::{Path, PathBuf};

use async_trait::async_trait;

use crate::verify::error::VerifyError;
use crate::verify::paths;
use crate::verify::wire::{
    GenerateTestsParams, GeneratedArtifactReport, VerificationFileReport, VerifierInfo,
    VerifyFileParams,
};

/// Default per-file verification timeout in seconds.
pub const DEFAULT_TIMEOUT_SECS: u64 = 30;

/// Default reduction fuel budget for Muro (`--fuel`, matches Muro's built-in default 2000).
pub const DEFAULT_FUEL: u64 = 2000;

/// Host-supplied verification configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifyConfig {
    /// Explicitly enabled verifier IDs; empty means auto-detect from workspace files.
    pub verifiers: Vec<String>,
    /// Re-verify proof files on save.
    pub verify_on_save: bool,
    /// Per-file timeout in seconds.
    pub timeout_secs: u64,
    /// Default reduction fuel budget.
    pub default_fuel: u64,
    /// Emit generated tests during verification runs when supported.
    pub generate_tests_on_verify: bool,
    /// Optional explicit binary paths keyed by tool name (`muro`, `lean`, etc.).
    pub tool_paths: BTreeMap<String, String>,
    /// False (the default) until the host confirms Workspace Trust; blocks custom binary
    /// paths and generated-test writes.
    pub trusted_workspace: bool,
}

impl Default for VerifyConfig {
    fn default() -> Self {
        Self {
            verifiers: Vec::new(),
            verify_on_save: true,
            timeout_secs: DEFAULT_TIMEOUT_SECS,
            default_fuel: DEFAULT_FUEL,
            generate_tests_on_verify: false,
            tool_paths: BTreeMap::new(),
            trusted_workspace: false,
        }
    }
}

/// Execution context passed to every [`VerifierBackend`] call.
#[derive(Debug, Clone)]
pub struct VerifyContext {
    /// Current workspace root, if known.
    pub workspace_root: Option<PathBuf>,
    /// Active verification configuration snapshot.
    pub config: VerifyConfig,
}

impl VerifyContext {
    /// Refuse `what`, which runs code the workspace supplies, before the user trusts it.
    /// Every backend whose checker executes what it checks calls this first
    /// ([LSP-VERIFY-ERRORS]).
    ///
    /// # Errors
    /// Returns [`VerifyError::UntrustedWorkspace`] in an untrusted workspace.
    pub fn require_trust(&self, what: &str) -> Result<(), VerifyError> {
        if self.config.trusted_workspace {
            return Ok(());
        }
        Err(VerifyError::UntrustedWorkspace(what.to_owned()))
    }

    /// Resolve a verifier executable, enforcing Workspace Trust for custom paths.
    ///
    /// # Errors
    /// Returns [`VerifyError::UntrustedWorkspace`] when a custom path is configured
    /// in an untrusted workspace, or [`VerifyError::ToolMissing`] when absent.
    pub fn resolve_tool(
        &self,
        verifier_id: &str,
        tool_key: &str,
        default_binary: &str,
        install_hint: &str,
    ) -> Result<PathBuf, VerifyError> {
        if let Some(configured) = self.config.tool_paths.get(tool_key) {
            let trimmed = configured.trim();
            if !trimmed.is_empty() {
                self.require_trust(&format!("custom verifier path for '{tool_key}'"))?;
                let path =
                    paths::resolve_normalized(Path::new(trimmed), self.workspace_root.as_deref());
                if path.is_file() {
                    return Ok(path);
                }
                return Err(VerifyError::ToolMissing {
                    verifier: verifier_id.to_owned(),
                    binary: trimmed.to_owned(),
                    install_hint: install_hint.to_owned(),
                });
            }
        }
        let extra = paths::default_tool_dirs();
        paths::find_command(default_binary, &extra).ok_or_else(|| VerifyError::ToolMissing {
            verifier: verifier_id.to_owned(),
            binary: default_binary.to_owned(),
            install_hint: install_hint.to_owned(),
        })
    }

    /// Resolve the effective timeout in seconds for a request.
    #[must_use]
    pub fn effective_timeout_secs(&self, override_secs: Option<i64>) -> u64 {
        override_secs
            .and_then(|val| u64::try_from(val).ok())
            .filter(|val| *val > 0)
            .unwrap_or(self.config.timeout_secs)
            .max(1)
    }

    /// Resolve the effective reduction fuel budget for a request.
    #[must_use]
    pub fn effective_fuel(&self, override_fuel: Option<i64>) -> u64 {
        override_fuel
            .and_then(|val| u64::try_from(val).ok())
            .filter(|val| *val > 0)
            .unwrap_or(self.config.default_fuel)
            .max(1)
    }
}

/// Pluggable formal verifier backend implemented by built-in adapters (Muro, Lean 4)
/// and host-owned language bridges (e.g. `SharpLsp`'s `LeanTesting`, `LeanCIL`, Sizzle).
#[async_trait]
pub trait VerifierBackend: Send + Sync + Debug {
    /// Stable lowercase verifier ID (e.g. `muro`, `lean`, `leantesting`).
    fn id(&self) -> &'static str;

    /// Describe capabilities, extensions, availability, and version.
    async fn info(&self, ctx: &VerifyContext) -> VerifierInfo;

    /// Return `true` when this backend handles `file_path`.
    fn handles_file(&self, file_path: &Path) -> bool;

    /// Verify one file and return its classified report.
    async fn verify_file(
        &self,
        ctx: &VerifyContext,
        params: &VerifyFileParams,
    ) -> Result<VerificationFileReport, VerifyError>;

    /// Emit generated tests or cross-check proof artifacts when `code_generation` is supported.
    async fn generate_tests(
        &self,
        _ctx: &VerifyContext,
        _params: &GenerateTestsParams,
    ) -> Result<GeneratedArtifactReport, VerifyError> {
        Err(VerifyError::CapabilityUnsupported {
            verifier: self.id().to_owned(),
            capability: "code_generation".to_owned(),
        })
    }
}
