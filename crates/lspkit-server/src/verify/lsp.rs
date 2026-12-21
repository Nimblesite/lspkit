//! Standard LSP projections (`CodeLens`, code actions, human labels) derived purely
//! from [`VerificationFileReport`] ([LSP-VERIFY-LSP]).

use crate::verify::commands;
use crate::verify::state::is_effective_proved;
use crate::verify::wire::{
    Freshness, SourceRange, UnknownReason, Verdict, VerificationFileReport, VerificationObligation,
    methods,
};

/// Language-neutral `CodeLens` descriptor ready for a host server to convert into `lsp_types::CodeLens`.
#[derive(Debug, Clone, PartialEq)]
pub struct VerifyCodeLens {
    /// Source span where the lens attaches.
    pub range: SourceRange,
    /// Human-readable lens title.
    pub title: String,
    /// LSP command identifier (`<prefix>.lspVerify.*`).
    pub command: String,
    /// Target file path passed in the command payload.
    pub file_path: String,
}

/// Language-neutral code action descriptor ready for a host server to convert into `lsp_types::CodeAction`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifyCodeAction {
    /// Action title shown in the lightbulb menu.
    pub title: String,
    /// LSP command identifier.
    pub command: String,
    /// Target file path passed in the command payload.
    pub file_path: String,
}

/// Concise icon + text badge honoring the separation of [`Verdict`] and [`Freshness`].
/// A `Stale` or `Running` `Proved` verdict is NEVER rendered as currently proved.
#[must_use]
pub fn obligation_badge(obl: &VerificationObligation) -> String {
    let base = match (&obl.verdict, &obl.freshness) {
        (_, Freshness::Running) => "⟳ Checking…".to_owned(),
        (Verdict::Proved, Freshness::Stale) => "◌ Stale (re-verify required)".to_owned(),
        (Verdict::Failed, Freshness::Stale) => "✗ Failed (stale)".to_owned(),
        (Verdict::Unknown { reason }, Freshness::Stale) => {
            format!("{} (stale)", unknown_badge(reason))
        }
        (Verdict::Proved, Freshness::Current) => "✓ Proved".to_owned(),
        (Verdict::Failed, Freshness::Current) => "✗ Failed".to_owned(),
        (Verdict::Unknown { reason }, Freshness::Current) => unknown_badge(reason),
    };
    if obl.bridge.is_none() && is_effective_proved(&obl.verdict, &obl.freshness) {
        format!("{base} · model only, not linked to code")
    } else if let Some(bridge) = &obl.bridge
        && bridge.drifted
    {
        format!("{base} · bridge drifted")
    } else {
        base
    }
}

/// Badge for an [`UnknownReason`]: `OutOfFuel`/`Timeout` use a clock glyph while still Unknown.
#[must_use]
pub fn unknown_badge(reason: &UnknownReason) -> String {
    match reason {
        UnknownReason::OutOfFuel => "⏱ Unknown (out of fuel)".to_owned(),
        UnknownReason::Timeout => "⏱ Unknown (timeout)".to_owned(),
        UnknownReason::Hole => "? Unknown (unsolved hole)".to_owned(),
        UnknownReason::AxiomDependency => "? Unknown (axiom dependency)".to_owned(),
        UnknownReason::MissingEvidence => "? Unknown (missing evidence)".to_owned(),
        UnknownReason::Unsupported => "? Unknown (unsupported)".to_owned(),
        UnknownReason::ToolError => "? Unknown (tool error)".to_owned(),
    }
}

/// Build per-obligation `CodeLenses` for a verified file.
#[must_use]
pub fn file_code_lenses(prefix: &str, report: &VerificationFileReport) -> Vec<VerifyCodeLens> {
    let verify_cmd = commands::command_for(prefix, methods::VERIFY_FILE);
    report
        .obligations
        .iter()
        .map(|obl| VerifyCodeLens {
            range: obl.range.clone(),
            title: obligation_badge(obl),
            command: verify_cmd.clone(),
            file_path: report.file_path.clone(),
        })
        .collect()
}

/// Build quick code actions for a verified file (always offers Re-verify File).
#[must_use]
pub fn file_code_actions(
    prefix: &str,
    report: &VerificationFileReport,
    supports_code_generation: bool,
) -> Vec<VerifyCodeAction> {
    let mut actions = vec![VerifyCodeAction {
        title: "Verify file".to_owned(),
        command: commands::command_for(prefix, methods::VERIFY_FILE),
        file_path: report.file_path.clone(),
    }];
    if supports_code_generation {
        actions.push(VerifyCodeAction {
            title: "Generate tests from proof".to_owned(),
            command: commands::command_for(prefix, methods::GENERATE_TESTS),
            file_path: report.file_path.clone(),
        });
    }
    actions
}
