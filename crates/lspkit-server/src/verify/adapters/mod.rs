//! Built-in language-neutral verifier adapters for v1: Muro (`v0.28.23`) and Lean 4 batch check.
//! Implements [LSP-VERIFY-ADAPTERS].

use crate::verify::backend::VerifyContext;
use crate::verify::process::probe_version;
use crate::verify::wire::{
    Freshness, Verdict, VerificationFileReport, VerificationObligation, VerifierCapabilities,
    VerifierInfo, VerifyDiagnostic,
};

/// Lean binary and elan toolchain selection ([LSP-VERIFY-ADAPTER-LEAN]).
pub mod elan;
/// Confined, non-destructive destinations for generated tests ([LSP-VERIFY-EMIT-CONFINEMENT]).
pub mod emit_destination;
/// Lean 4 batch checking and soundness audit adapter ([LSP-VERIFY-ADAPTER-LEAN]).
pub mod lean;
/// `#print axioms` audit behind every Lean `Proved` ([LSP-VERIFY-ADAPTER-LEAN-AXIOMS]).
pub mod lean_audit;
/// Muro `v0.28.23` adapter (`muro check --json`, F#/C# xUnit & Lean emission) ([LSP-VERIFY-ADAPTER-MURO]).
pub mod muro;
/// A declaration's promise in its author's words ([LSP-VERIFY-GENERIC-WORDS]).
pub mod statement;

pub use lean::LeanBackend;
pub use muro::MuroBackend;

/// Static metadata describing one CLI-backed verifier.
#[derive(Debug, Clone, Copy)]
pub struct ToolVerifierSpec {
    /// Stable lowercase verifier ID.
    pub id: &'static str,
    /// Human-readable display name.
    pub display_name: &'static str,
    /// One-sentence capability summary.
    pub summary: &'static str,
    /// Handled source file extensions (with leading dot).
    pub extensions: &'static [&'static str],
    /// Project files this verifier checks by name; never its settings or build files.
    pub manifest_files: &'static [&'static str],
    /// Default binary name searched on `PATH`.
    pub binary: &'static str,
    /// Install command shown when absent.
    pub install_hint: &'static str,
    /// Primary documentation homepage URL.
    pub homepage: &'static str,
    /// Version probe CLI arguments.
    pub version_args: &'static [&'static str],
    /// Extra environment variables for probing.
    pub env: &'static [(&'static str, &'static str)],
}

/// Build [`VerifierInfo`] by resolving the tool binary and probing its version.
pub async fn probe_tool_verifier_info(
    ctx: &VerifyContext,
    spec: &ToolVerifierSpec,
    capabilities: VerifierCapabilities,
) -> VerifierInfo {
    let resolved = ctx
        .resolve_tool(spec.id, spec.id, spec.binary, spec.install_hint)
        .ok();
    let version = match &resolved {
        Some(bin) => probe_version(bin, spec.version_args, spec.env).await,
        None => None,
    };
    let enabled =
        ctx.config.verifiers.is_empty() || ctx.config.verifiers.iter().any(|v| v == spec.id);
    VerifierInfo {
        id: spec.id.to_owned(),
        display_name: spec.display_name.to_owned(),
        summary: spec.summary.to_owned(),
        extensions: spec.extensions.iter().map(|s| (*s).to_owned()).collect(),
        manifest_files: spec
            .manifest_files
            .iter()
            .map(|s| (*s).to_owned())
            .collect(),
        capabilities,
        available: resolved.is_some(),
        version,
        install_hint: spec.install_hint.to_owned(),
        homepage: spec.homepage.to_owned(),
        enabled,
    }
}

/// Assemble a `Freshness::Current` file report from classified obligations and diagnostics.
/// Definitions that merely check are left out ([LSP-VERIFY-GENERIC-WORDS]); `verdict`
/// already covers them. A failed file always lists a failure ([LSP-VERIFY-GENERIC-FAILED]).
#[must_use]
pub fn current_file_report(
    file_path: &str,
    verifier_id: &str,
    verdict: Verdict,
    duration_ms: i64,
    obligations: Vec<VerificationObligation>,
    diagnostics: Vec<VerifyDiagnostic>,
) -> VerificationFileReport {
    let mut obligations: Vec<_> = obligations
        .into_iter()
        .filter(statement::is_guarantee)
        .collect();
    if verdict == Verdict::Failed {
        statement::show_failure(&mut obligations, file_path, verifier_id, &diagnostics);
    }
    VerificationFileReport {
        file_path: file_path.to_owned(),
        verifier_id: verifier_id.to_owned(),
        generation: 0,
        verdict,
        freshness: Freshness::Current,
        duration_ms,
        obligations,
        diagnostics,
        artifacts: Vec::new(),
        witnesses: Vec::new(),
        coverage: None,
    }
}
