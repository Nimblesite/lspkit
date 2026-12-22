//! Muro `v0.28.23` verifier adapter (`muro check --json` `muro.check/v1`,
//! `muro emit --backend fsharp-test | csharp-test | lean`).
//! Implements [LSP-VERIFY-ADAPTER-MURO].

use std::path::Path;

use async_trait::async_trait;
use serde::Deserialize;

use crate::verify::adapters::emit_destination::emit_destination;
use crate::verify::adapters::statement::comment_above;
use crate::verify::adapters::{ToolVerifierSpec, current_file_report, probe_tool_verifier_info};
use crate::verify::backend::{VerifierBackend, VerifyContext};
use crate::verify::error::VerifyError;
use crate::verify::paths;
use crate::verify::process::{CheckTarget, run_command_bounded};
use crate::verify::state::{AxiomUsage, ObligationFacts, aggregate_verdicts, classify_obligation};
use crate::verify::wire::{
    ArtifactKind, DiagnosticSeverityKind, Freshness, GenerateTestsParams, GeneratedArtifact,
    GeneratedArtifactReport, ObligationKind, SourceLocation, SourceRange, TargetLanguage,
    UnknownReason, Verdict, VerificationFileReport, VerificationObligation, VerifierCapabilities,
    VerifierInfo, VerifyDiagnostic, VerifyFileParams,
};

/// Pinned Muro release verified against `murolang/muro` manual docs.
pub const MURO_PINNED_VERSION: &str = "0.28.23";

/// Canonical installation command for Muro `v0.28.23` (`manual/binary.md`).
pub const MURO_INSTALL_HINT: &str = "mise use -g github:murolang/muro@0.28.23";

/// Child environment suppressing Muro's ambient GitHub update check (`manual/binary.md`).
const MURO_ENV: [(&str, &str); 1] = [("MURO_NO_UPDATE_CHECK", "1")];

/// Origin metadata parsed from a generated Muro F# or C# xUnit test `DisplayName`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedTestOrigin {
    /// Originating `.muro` path label recorded by Muro.
    pub source_file: String,
    /// One-based line number in the `.muro` file.
    pub source_line: i64,
    /// Originating Muro evidence definition name.
    pub definition: String,
    /// True when the emitted test is marked `Skip = "..."`.
    pub skipped: bool,
}

/// Built-in Muro (`v0.28.23`) verifier backend.
#[derive(Debug, Default)]
pub struct MuroBackend;

impl MuroBackend {
    /// Create a new Muro backend.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

/// Static specification of the Muro CLI backend.
const MURO_SPEC: ToolVerifierSpec = ToolVerifierSpec {
    id: "muro",
    display_name: "Muro",
    summary: "Proves equations and protocols about a model of your code and generates F# and C# tests.",
    extensions: &[".muro"],
    manifest_files: &["muro.toml"],
    binary: "muro",
    install_hint: MURO_INSTALL_HINT,
    homepage: "https://muro-lang.dev",
    version_args: &["--version"],
    env: &MURO_ENV,
};

#[async_trait]
impl VerifierBackend for MuroBackend {
    fn id(&self) -> &'static str {
        "muro"
    }

    async fn info(&self, ctx: &VerifyContext) -> VerifierInfo {
        probe_tool_verifier_info(
            ctx,
            &MURO_SPEC,
            VerifierCapabilities {
                batch_check: true,
                counterexamples: false,
                code_generation: true,
                code_bridge: false,
                axiom_audit: true,
            },
        )
        .await
    }

    fn handles_file(&self, file_path: &Path) -> bool {
        paths::dotted_extension_lower(file_path).as_deref() == Some(".muro")
    }

    async fn verify_file(
        &self,
        ctx: &VerifyContext,
        params: &VerifyFileParams,
    ) -> Result<VerificationFileReport, VerifyError> {
        let bin = ctx.resolve_tool("muro", "muro", "muro", MURO_INSTALL_HINT)?;
        let target_path =
            paths::resolve_normalized(Path::new(&params.file_path), ctx.workspace_root.as_deref());
        let check_target = CheckTarget::prepare(&target_path, params.content.as_deref(), "muro")?;
        let fuel = ctx.effective_fuel(params.fuel);
        let timeout = ctx.effective_timeout_secs(params.timeout_secs);
        let args = vec![
            "check".to_owned(),
            "--json".to_owned(),
            "--fuel".to_owned(),
            fuel.to_string(),
            check_target.path_string(),
        ];
        let output = run_command_bounded(
            &bin,
            &args,
            ctx.workspace_root.as_deref(),
            &MURO_ENV,
            timeout,
        )
        .await?;
        // Muro does not report comments; without its text a promise is known by its name.
        let source = params
            .content
            .clone()
            .or_else(|| std::fs::read_to_string(&target_path).ok())
            .unwrap_or_default();
        parse_muro_check_json(
            &output.stdout,
            &source,
            &paths::normalize_string(&target_path),
            output.duration_ms,
        )
    }

    async fn generate_tests(
        &self,
        ctx: &VerifyContext,
        params: &GenerateTestsParams,
    ) -> Result<GeneratedArtifactReport, VerifyError> {
        let bin = ctx.resolve_tool("muro", "muro", "muro", MURO_INSTALL_HINT)?;
        let src =
            paths::resolve_normalized(Path::new(&params.file_path), ctx.workspace_root.as_deref());
        let (backend_flag, artifact_kind, ext) = emit_target_spec(&params.target_language);
        let dest = emit_destination(
            &src,
            params.output_path.as_deref(),
            ext,
            generated_marker(&params.target_language),
            ctx,
        )?;
        let mut args = vec![
            "emit".to_owned(),
            paths::normalize_string(&src),
            "--backend".to_owned(),
            backend_flag.to_owned(),
        ];
        if let Some(impl_mod) = &params.impl_module
            && !impl_mod.trim().is_empty()
            && backend_flag != "lean"
        {
            args.push("--impl".to_owned());
            args.push(impl_mod.trim().to_owned());
        }
        let timeout = ctx.effective_timeout_secs(None);
        let output = run_command_bounded(
            &bin,
            &args,
            ctx.workspace_root.as_deref(),
            &MURO_ENV,
            timeout,
        )
        .await?;
        if !output.success {
            return Err(VerifyError::Other(format!(
                "muro emit --backend {backend_flag} failed: {}",
                output.stderr.trim()
            )));
        }
        std::fs::write(&dest, &output.stdout).map_err(|err| {
            VerifyError::Other(format!("failed to write {}: {err}", dest.display()))
        })?;
        let origins = extract_generated_test_origins(&output.stdout);
        let skipped = i64::try_from(origins.iter().filter(|o| o.skipped).count()).unwrap_or(0);
        let runnable = i64::try_from(origins.len())
            .unwrap_or(0)
            .saturating_sub(skipped);
        let first_origin = origins.first();
        let artifact = GeneratedArtifact {
            id: format!("muro:{backend_flag}:{}", paths::normalize_string(&dest)),
            verifier_id: "muro".to_owned(),
            kind: artifact_kind,
            title: paths::file_name_lower(&dest).unwrap_or_else(|| format!("generated.{ext}")),
            file_path: paths::normalize_string(&dest),
            source_file: paths::normalize_string(&src),
            source_definition: first_origin.map(|o| o.definition.clone()),
            source_line: first_origin.map(|o| o.source_line),
            test_count: (backend_flag != "lean").then_some(runnable),
            skipped_count: (backend_flag != "lean").then_some(skipped),
        };
        Ok(GeneratedArtifactReport {
            verifier_id: "muro".to_owned(),
            artifacts: vec![artifact],
            summary: format!("{runnable} generated, {skipped} skipped ({backend_flag})"),
        })
    }
}

/// The line every file `muro emit` writes for this target carries (Muro `v0.28.23`).
const fn generated_marker(lang: &TargetLanguage) -> &'static str {
    match lang {
        TargetLanguage::FSharp | TargetLanguage::CSharp => "MURO_BOOK",
        TargetLanguage::Proof => "-- Generated by muro ",
    }
}

/// Map [`TargetLanguage`] to `(muro --backend flag, ArtifactKind, file extension)`.
const fn emit_target_spec(lang: &TargetLanguage) -> (&'static str, ArtifactKind, &'static str) {
    match lang {
        TargetLanguage::FSharp => ("fsharp-test", ArtifactKind::FSharpTest, "Tests.fs"),
        TargetLanguage::CSharp => ("csharp-test", ArtifactKind::CSharpTest, "Tests.cs"),
        TargetLanguage::Proof => ("lean", ArtifactKind::LeanProof, ".lean"),
    }
}

// ---------------------------------------------------------------------------
// `muro.check/v1` JSON parser (`manual/check-json.md`, Muro v0.28.23)
// ---------------------------------------------------------------------------

/// Top-level `muro.check/v1` JSON document.
#[derive(Debug, Deserialize)]
struct MuroCheckDoc {
    /// Expected to be `"muro.check/v1"`.
    schema: String,
    /// Per-file verification outcomes.
    #[serde(default)]
    files: Vec<MuroFileEntry>,
}

/// One file entry inside `muro.check/v1`.
#[derive(Debug, Deserialize)]
struct MuroFileEntry {
    /// File-level status (`"proved"`, `"failed"`, `"unknown"`).
    status: String,
    /// File-level diagnostics not attached to a declaration.
    #[serde(default)]
    diagnostics: Vec<MuroDiagnosticEntry>,
    /// Declarations in source order.
    #[serde(default)]
    definitions: Vec<MuroDefinitionEntry>,
}

/// One declaration inside `muro.check/v1`.
#[derive(Debug, Deserialize)]
struct MuroDefinitionEntry {
    /// Declaration name, if present.
    name: Option<String>,
    /// Kind atom (`spec`, `run`, `evidence`, `session`, `meet`, `choreography`, `axiom`, ...).
    kind: String,
    /// Raw Muro status (`proved`, `failed`, `unknown`).
    status: String,
    /// Source extent in 1-based line/column coordinates.
    range: Option<MuroRange>,
    /// Messages attached to this declaration.
    #[serde(default)]
    messages: Vec<MuroMessageEntry>,
    /// Optional reason for `unknown` status.
    reason: Option<String>,
    /// Participating parties for `meet` / `choreography` divergence.
    parties: Option<Vec<MuroPartyEntry>>,
    /// Optional documentation comment.
    doc: Option<String>,
}

/// One message attached to a declaration.
#[derive(Debug, Deserialize)]
struct MuroMessageEntry {
    /// `"error"` or `"info"`.
    severity: String,
    /// Message body text.
    text: String,
    /// Optional source range.
    range: Option<MuroRange>,
}

/// One file-level diagnostic in `muro.check/v1`.
#[derive(Debug, Deserialize)]
struct MuroDiagnosticEntry {
    /// Diagnostic text.
    text: String,
    /// Optional diagnostic range.
    range: Option<MuroRange>,
    /// Optional file path (or `"prelude"`).
    path: Option<String>,
}

/// One party in a `meet` or `choreography` mismatch.
#[derive(Debug, Deserialize)]
struct MuroPartyEntry {
    /// Party or role identifier.
    name: String,
    /// `"left"`, `"right"`, or absent for choreography roles.
    side: Option<String>,
    /// Party source range.
    range: Option<MuroRange>,
}

/// One 1-based line/column coordinate.
#[derive(Debug, Deserialize)]
struct MuroPoint {
    /// 1-based line number.
    line: i64,
    /// 1-based byte column.
    column: i64,
}

/// One 1-based Muro source span.
#[derive(Debug, Deserialize)]
struct MuroRange {
    /// Inclusive start point.
    start: MuroPoint,
    /// Exclusive end point, when available.
    end: Option<MuroPoint>,
}

/// Convert a 1-based `MuroRange` to a 0-based [`SourceRange`].
fn convert_muro_range(range: Option<&MuroRange>) -> SourceRange {
    let Some(r) = range else {
        return zero_range();
    };
    let start_line = r.start.line.saturating_sub(1).max(0);
    let start_col = r.start.column.saturating_sub(1).max(0);
    let (end_line, end_col) = match &r.end {
        Some(end) => (
            end.line.saturating_sub(1).max(start_line),
            end.column.saturating_sub(1).max(0),
        ),
        None => (start_line, start_col.saturating_add(1)),
    };
    SourceRange {
        start_line,
        start_col,
        end_line,
        end_col,
    }
}

/// Zero source span fallback.
const fn zero_range() -> SourceRange {
    SourceRange {
        start_line: 0,
        start_col: 0,
        end_line: 0,
        end_col: 0,
    }
}

/// Map Muro declaration kind atom to [`ObligationKind`].
fn map_muro_kind(kind: &str) -> ObligationKind {
    match kind {
        "spec" => ObligationKind::Spec,
        "run" => ObligationKind::Run,
        "evidence" => ObligationKind::Evidence,
        "session" | "conform" | "meet" | "choreography" | "family" | "temporal" => {
            ObligationKind::Protocol
        }
        "axiom" => ObligationKind::Axiom,
        _ => ObligationKind::Theorem,
    }
}

/// Parse a `muro.check/v1` JSON document about `source` into a [`VerificationFileReport`].
///
/// # Errors
/// Returns [`VerifyError::Other`] if the payload is not valid `muro.check/v1` JSON.
pub fn parse_muro_check_json(
    raw_json: &str,
    source: &str,
    file_path: &str,
    duration_ms: i64,
) -> Result<VerificationFileReport, VerifyError> {
    let doc: MuroCheckDoc = serde_json::from_str(raw_json)
        .map_err(|err| VerifyError::Other(format!("invalid muro.check/v1 JSON: {err}")))?;
    if doc.schema != "muro.check/v1" {
        return Err(VerifyError::Other(format!(
            "unsupported muro check schema '{}', expected 'muro.check/v1'",
            doc.schema
        )));
    }
    let Some(file) = doc.files.into_iter().next() else {
        return Ok(empty_muro_report(file_path, duration_ms));
    };
    let mut obligations = Vec::with_capacity(file.definitions.len());
    let mut diagnostics = Vec::new();
    for diag in &file.diagnostics {
        diagnostics.push(build_file_diagnostic(diag, file_path));
    }
    for (idx, def) in file.definitions.into_iter().enumerate() {
        let (obl, def_diags) = convert_muro_definition(idx, def, source, file_path);
        diagnostics.extend(def_diags);
        obligations.push(obl);
    }
    let verdict = compute_muro_file_verdict(&file.status, &obligations, &diagnostics);
    Ok(current_file_report(
        file_path,
        "muro",
        verdict,
        duration_ms,
        obligations,
        diagnostics,
    ))
}

/// Construct an empty report when `muro.check/v1` contains no file entries.
fn empty_muro_report(file_path: &str, duration_ms: i64) -> VerificationFileReport {
    current_file_report(
        file_path,
        "muro",
        Verdict::Unknown {
            reason: UnknownReason::MissingEvidence,
        },
        duration_ms,
        Vec::new(),
        Vec::new(),
    )
}

/// Convert one file-level Muro diagnostic.
fn build_file_diagnostic(diag: &MuroDiagnosticEntry, default_path: &str) -> VerifyDiagnostic {
    let range = convert_muro_range(diag.range.as_ref());
    let related = diag
        .path
        .as_deref()
        .filter(|p| *p != default_path)
        .map_or_default(|p| {
            vec![SourceLocation {
                file_path: p.to_owned(),
                range: range.clone(),
                label: Some("imported or prelude source".to_owned()),
            }]
        });
    VerifyDiagnostic {
        message: diag.text.clone(),
        severity: DiagnosticSeverityKind::Error,
        code: Some("muro".to_owned()),
        range,
        related,
    }
}

/// Convert one `muro.check/v1` declaration into a classified obligation and diagnostics.
fn convert_muro_definition(
    idx: usize,
    def: MuroDefinitionEntry,
    source: &str,
    file_path: &str,
) -> (VerificationObligation, Vec<VerifyDiagnostic>) {
    let name = def
        .name
        .unwrap_or_else(|| format!("{}_{}", def.kind, idx.saturating_add(1)));
    let range = convert_muro_range(def.range.as_ref());
    let start_line = range.start_line;
    let parties = convert_parties(def.parties.as_deref(), file_path);
    let (verdict, has_hole, axioms) =
        classify_muro_def(&def.status, &def.kind, def.reason.as_deref(), &def.messages);
    let diags = def
        .messages
        .iter()
        .map(|msg| VerifyDiagnostic {
            message: msg.text.clone(),
            severity: if msg.severity == "info" {
                DiagnosticSeverityKind::Information
            } else if matches!(verdict, Verdict::Unknown { .. }) {
                DiagnosticSeverityKind::Warning
            } else {
                DiagnosticSeverityKind::Error
            },
            code: Some(format!("muro.{}", def.kind)),
            range: convert_muro_range(msg.range.as_ref().or(def.range.as_ref())),
            related: parties.clone(),
        })
        .collect();
    let obl = VerificationObligation {
        id: format!("muro:{file_path}:{name}:{idx}"),
        name,
        verifier_id: "muro".to_owned(),
        kind: if has_hole {
            ObligationKind::Hole
        } else {
            map_muro_kind(&def.kind)
        },
        verdict,
        freshness: Freshness::Current,
        file_path: file_path.to_owned(),
        range,
        detail: comment_above(source, start_line),
        reason: def.reason,
        doc: def.doc,
        axioms,
        duration_ms: None,
        fuel_used: None,
        has_hole,
        parties,
        bridge: None,
    };
    (obl, diags)
}

/// Convert `muro.check/v1` party records to [`SourceLocation`]s.
fn convert_parties(parties: Option<&[MuroPartyEntry]>, file_path: &str) -> Vec<SourceLocation> {
    parties
        .unwrap_or_default()
        .iter()
        .map(|party| {
            let label = match &party.side {
                Some(side) => format!("{} ({side})", party.name),
                None => party.name.clone(),
            };
            SourceLocation {
                file_path: file_path.to_owned(),
                range: convert_muro_range(party.range.as_ref()),
                label: Some(label),
            }
        })
        .collect()
}

/// Classify a Muro declaration strictly through the proved `classify_obligation` rules.
fn classify_muro_def(
    status: &str,
    kind: &str,
    reason: Option<&str>,
    messages: &[MuroMessageEntry],
) -> (Verdict, bool, Vec<String>) {
    let reason_lower = reason.unwrap_or_default().to_ascii_lowercase();
    let msg_has = |needle: &str| {
        reason_lower.contains(needle)
            || messages
                .iter()
                .any(|m| m.text.to_ascii_lowercase().contains(needle))
    };
    let is_axiom = kind == "axiom" || reason_lower == "axiom";
    let has_hole = msg_has("unsolved hole");
    let out_of_fuel = msg_has("out of fuel");
    let has_axiom_dep = msg_has("depends on ");
    let axioms: Vec<String> = messages
        .iter()
        .filter(|m| m.text.contains("depends on "))
        .map(|m| m.text.clone())
        .collect();
    if status == "unknown" && reason_lower == "not checked" {
        return (
            Verdict::Unknown {
                reason: UnknownReason::MissingEvidence,
            },
            has_hole,
            axioms,
        );
    }
    let accepted = status == "proved" || (status == "unknown" && (is_axiom || has_axiom_dep));
    let verdict = classify_obligation(ObligationFacts {
        accepted,
        has_hole,
        out_of_fuel,
        axiom_usage: AxiomUsage::from_flags(has_axiom_dep, is_axiom),
    });
    (verdict, has_hole, axioms)
}

/// Compute file-level verdict respecting both obligation verdicts and file diagnostics.
fn compute_muro_file_verdict(
    raw_status: &str,
    obligations: &[VerificationObligation],
    diagnostics: &[VerifyDiagnostic],
) -> Verdict {
    if obligations.is_empty() {
        return match raw_status {
            "failed" => Verdict::Failed,
            "unknown" => Verdict::Unknown {
                reason: UnknownReason::MissingEvidence,
            },
            _ if !diagnostics.is_empty() => Verdict::Failed,
            _ => Verdict::Unknown {
                reason: UnknownReason::MissingEvidence,
            },
        };
    }
    let verdicts: Vec<Verdict> = obligations.iter().map(|o| o.verdict.clone()).collect();
    let aggregated = aggregate_verdicts(&verdicts);
    if raw_status == "failed" {
        Verdict::Failed
    } else {
        aggregated
    }
}

/// Extract originating `.muro` file, 1-based line, and definition name from emitted
/// F# (`[<Fact(DisplayName = "<file>:<line> <def>")>]`) or C#
/// (`[Xunit.Fact(DisplayName = "<file>:<line> <def>")]`) xUnit test code.
#[must_use]
pub fn extract_generated_test_origins(source: &str) -> Vec<GeneratedTestOrigin> {
    let mut out = Vec::new();
    for line in source.lines() {
        let Some(after) = line.split_once("DisplayName = \"").map(|(_, rest)| rest) else {
            continue;
        };
        let Some((display_name, tail)) = after.split_once('"') else {
            continue;
        };
        let Some((file_and_line, definition)) = display_name.split_once(' ') else {
            continue;
        };
        let Some((file_part, line_part)) = file_and_line.rsplit_once(':') else {
            continue;
        };
        let Ok(line_num) = line_part.parse::<i64>() else {
            continue;
        };
        let skipped = tail.contains("Skip = \"");
        out.push(GeneratedTestOrigin {
            source_file: file_part.to_owned(),
            source_line: line_num,
            definition: definition.to_owned(),
            skipped,
        });
    }
    out
}
