//! Lean 4 batch verification and soundness-audit adapter (`lean --json`).
//! Implements [LSP-VERIFY-ADAPTER-LEAN].

use std::path::Path;

use async_trait::async_trait;
use serde::Deserialize;

use crate::adapters::lean_audit::{
    AxiomAudit, audited_source, namespaces_by_line, qualified_name, split_audit,
};
use crate::adapters::{ToolVerifierSpec, current_file_report, probe_tool_verifier_info};
use crate::backend::{VerifierBackend, VerifyContext};
use crate::error::VerifyError;
use crate::paths;
use crate::process::{CheckTarget, run_command_bounded};
use crate::state::{AxiomUsage, ObligationFacts, aggregate_verdicts, classify_obligation};
use crate::wire::{
    DiagnosticSeverityKind, Freshness, ObligationKind, SourceRange, UnknownReason, Verdict,
    VerificationFileReport, VerificationObligation, VerifierCapabilities, VerifierInfo,
    VerifyDiagnostic, VerifyFileParams,
};

/// Canonical installation hint for Lean 4 via `elan`.
pub const LEAN_INSTALL_HINT: &str =
    "curl https://raw.githubusercontent.com/leanprover/elan/master/elan-init.sh -sSf | sh";

/// Built-in Lean 4 batch verifier backend (no home-grown infoview in v1).
#[derive(Debug, Default)]
pub struct LeanBackend;

impl LeanBackend {
    /// Create a new Lean 4 batch backend.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

/// Static specification of the Lean 4 batch backend.
const LEAN_SPEC: ToolVerifierSpec = ToolVerifierSpec {
    id: "lean",
    display_name: "Lean 4",
    summary: "Dependently typed theorem prover (batch kernel check and sorry/axiom soundness audit).",
    extensions: &[".lean"],
    manifest_files: &["lakefile.toml", "lakefile.lean"],
    binary: "lean",
    install_hint: LEAN_INSTALL_HINT,
    homepage: "https://lean-lang.org",
    version_args: &["--version"],
    env: &[],
};

#[async_trait]
impl VerifierBackend for LeanBackend {
    fn id(&self) -> &'static str {
        "lean"
    }

    async fn info(&self, ctx: &VerifyContext) -> VerifierInfo {
        probe_tool_verifier_info(
            ctx,
            &LEAN_SPEC,
            VerifierCapabilities {
                batch_check: true,
                counterexamples: false,
                code_generation: false,
                code_bridge: false,
                axiom_audit: true,
            },
        )
        .await
    }

    fn handles_file(&self, file_path: &Path) -> bool {
        paths::dotted_extension_lower(file_path).as_deref() == Some(".lean")
    }

    async fn verify_file(
        &self,
        ctx: &VerifyContext,
        params: &VerifyFileParams,
    ) -> Result<VerificationFileReport, VerifyError> {
        let resolved_bin = ctx.resolve_tool("lean", "lean", "lean", LEAN_INSTALL_HINT)?;
        let target =
            paths::resolve_normalized(Path::new(&params.file_path), ctx.workspace_root.as_deref());
        let source = match &params.content {
            Some(text) => text.clone(),
            None => std::fs::read_to_string(&target).map_err(|err| {
                VerifyError::Other(format!("failed reading {}: {err}", target.display()))
            })?,
        };
        let check_file = CheckTarget::prepare(&target, Some(&lean_audit_source(&source)), "lean")?;
        let timeout = ctx.effective_timeout_secs(params.timeout_secs);
        let args = vec!["--json".to_owned(), check_file.path_string()];
        let cwd = target.parent().or(ctx.workspace_root.as_deref());
        let (bin, toolchain) =
            resolve_lean_invocation(resolved_bin, &target, ctx.workspace_root.as_deref());
        let env: Vec<(&str, &str)> = toolchain
            .as_deref()
            .map_or_default(|tc| vec![("ELAN_TOOLCHAIN", tc)]);
        let output = run_command_bounded(&bin, &args, cwd, &env, timeout).await?;
        Ok(build_lean_report(
            &paths::normalize_string(&target),
            &source,
            &output.stdout,
            &output.stderr,
            output.success,
            output.duration_ms,
        ))
    }
}

/// One JSON message emitted per line by `lean --json`.
#[derive(Debug, Deserialize)]
struct LeanJsonMessage {
    /// `"error"`, `"warning"`, or `"information"`.
    severity: String,
    /// Diagnostic body text.
    data: String,
    /// Start position (1-based line, 0-based column).
    pos: LeanJsonPos,
    /// End position, when present.
    #[serde(rename = "endPos")]
    end_pos: Option<LeanJsonPos>,
}

/// Position inside `lean --json`.
#[derive(Debug, Deserialize)]
struct LeanJsonPos {
    /// 1-based line number.
    line: i64,
    /// 0-based column offset.
    column: i64,
}

/// Extracted top-level Lean declaration header.
#[derive(Debug)]
struct LeanDecl {
    /// Declaration name as written, without any `_root_.` prefix.
    name: String,
    /// Fully qualified name `#print axioms` resolves.
    qualified: String,
    /// Obligation category.
    kind: ObligationKind,
    /// Zero-based start line.
    start_line: i64,
    /// Zero-based end line (inclusive).
    end_line: i64,
    /// True for `axiom` declarations.
    is_axiom: bool,
}

/// Parse `lean --json` output and source declarations into a classified report.
#[must_use]
pub fn build_lean_report(
    file_path: &str,
    source: &str,
    stdout: &str,
    stderr: &str,
    exit_ok: bool,
    duration_ms: i64,
) -> VerificationFileReport {
    let decls = scan_lean_declarations(source);
    let first_audit_line = i64::try_from(source.lines().count()).unwrap_or(i64::MAX);
    let all = parse_lean_json_lines(stdout);
    let audit_failed = all.iter().any(|d| {
        d.range.start_line >= first_audit_line && d.severity == DiagnosticSeverityKind::Error
    });
    let (mut diagnostics, audits) = split_audit(all, first_audit_line, decls.len());
    // An unresolvable audit name fails the run after the source checked cleanly.
    let exit_ok = exit_ok || (audit_failed && stderr.trim().is_empty() && !has_error(&diagnostics));
    // Decided before the stderr fallback, which no declaration owns.
    let checked = exit_ok || failure_is_localized(&decls, &diagnostics);
    if diagnostics.is_empty() && !exit_ok && !stderr.trim().is_empty() {
        diagnostics.push(VerifyDiagnostic {
            message: stderr.trim().to_owned(),
            severity: DiagnosticSeverityKind::Error,
            code: Some("lean".to_owned()),
            range: single_line_range(0),
            related: Vec::new(),
        });
    }
    let obligations = classify_lean_declarations(file_path, &decls, &audits, &diagnostics, checked);
    let verdict = compute_lean_file_verdict(&obligations, &diagnostics, exit_ok);
    current_file_report(
        file_path,
        "lean",
        verdict,
        duration_ms,
        obligations,
        diagnostics,
    )
}

/// The source with a `#print axioms` command appended for every declaration, so each
/// verdict rests on Lean's own axiom audit ([LSP-VERIFY-ADAPTER-LEAN-AXIOMS]).
#[must_use]
pub fn lean_audit_source(source: &str) -> String {
    let names: Vec<String> = scan_lean_declarations(source)
        .into_iter()
        .map(|decl| decl.qualified)
        .collect();
    audited_source(source, &names)
}

/// True when any diagnostic is an error.
fn has_error(diagnostics: &[VerifyDiagnostic]) -> bool {
    diagnostics
        .iter()
        .any(|d| d.severity == DiagnosticSeverityKind::Error)
}

/// Whether a failed run still checked its error-free declarations: only when it
/// reported at least one error and every error lies inside a declaration. A
/// crash (no error) or a header/import error (outside every declaration) means
/// nothing was elaborated, so nothing may be accepted ([LSP-VERIFY-INVARIANTS]).
fn failure_is_localized(decls: &[LeanDecl], diagnostics: &[VerifyDiagnostic]) -> bool {
    let mut errors = diagnostics
        .iter()
        .filter(|d| d.severity == DiagnosticSeverityKind::Error)
        .peekable();
    errors.peek().is_some()
        && errors.all(|d| {
            decls.iter().any(|decl| {
                decl.start_line <= d.range.start_line && d.range.start_line <= decl.end_line
            })
        })
}

/// Parse NDJSON lines produced by `lean --json`.
fn parse_lean_json_lines(stdout: &str) -> Vec<VerifyDiagnostic> {
    stdout
        .lines()
        .filter_map(|line| serde_json::from_str::<LeanJsonMessage>(line.trim()).ok())
        .map(|msg| {
            let start_line = msg.pos.line.saturating_sub(1).max(0);
            let start_col = msg.pos.column.max(0);
            let (end_line, end_col) = match msg.end_pos {
                Some(end) => (
                    end.line.saturating_sub(1).max(start_line),
                    end.column.max(0),
                ),
                None => (start_line, start_col.saturating_add(1)),
            };
            let severity = match msg.severity.as_str() {
                "error" => DiagnosticSeverityKind::Error,
                "warning" => DiagnosticSeverityKind::Warning,
                _ => DiagnosticSeverityKind::Information,
            };
            VerifyDiagnostic {
                message: msg.data,
                severity,
                code: Some("lean".to_owned()),
                range: SourceRange {
                    start_line,
                    start_col,
                    end_line,
                    end_col,
                },
                related: Vec::new(),
            }
        })
        .collect()
}

/// Scan top-level `theorem`, `lemma`, `def`, and `axiom` spans in a Lean source file.
fn scan_lean_declarations(source: &str) -> Vec<LeanDecl> {
    let namespaces = namespaces_by_line(source);
    let mut decls: Vec<LeanDecl> = source
        .lines()
        .zip(&namespaces)
        .enumerate()
        .filter_map(|(idx, (line, namespace))| decl_header(idx, line, namespace))
        .collect();
    let total = i64::try_from(namespaces.len()).unwrap_or(0);
    let starts: Vec<i64> = decls.iter().skip(1).map(|d| d.start_line).collect();
    for (decl, next_start) in decls.iter_mut().zip(starts.into_iter().chain([total])) {
        decl.end_line = next_start.saturating_sub(1).max(decl.start_line);
    }
    decls
}

/// The declaration a line opens, if any; its end line is filled in by the caller.
fn decl_header(idx: usize, line: &str, namespace: &str) -> Option<LeanDecl> {
    let (kind, is_axiom, rest) = match_decl_keyword(strip_visibility_prefix(line.trim_start()))?;
    let written = rest
        .split_whitespace()
        .next()?
        .trim_end_matches([':', '(', '{', '[']);
    let name = written.strip_prefix("_root_.").unwrap_or(written);
    let start_line = i64::try_from(idx).unwrap_or(0);
    (!name.is_empty()).then(|| LeanDecl {
        name: name.to_owned(),
        qualified: qualified_name(namespace, written),
        kind,
        start_line,
        end_line: start_line,
        is_axiom,
    })
}

/// Strip optional `private ` / `protected ` / `noncomputable ` modifiers.
fn strip_visibility_prefix(line: &str) -> &str {
    for prefix in ["private ", "protected ", "noncomputable "] {
        if let Some(rest) = line.strip_prefix(prefix) {
            return rest.trim_start();
        }
    }
    line
}

/// Match a Lean top-level declaration keyword.
fn match_decl_keyword(line: &str) -> Option<(ObligationKind, bool, &str)> {
    if let Some(rest) = line.strip_prefix("theorem ") {
        Some((ObligationKind::Theorem, false, rest))
    } else if let Some(rest) = line.strip_prefix("lemma ") {
        Some((ObligationKind::Theorem, false, rest))
    } else if let Some(rest) = line.strip_prefix("axiom ") {
        Some((ObligationKind::Axiom, true, rest))
    } else if let Some(rest) = line.strip_prefix("def ") {
        Some((ObligationKind::Run, false, rest))
    } else {
        None
    }
}

/// Classify each Lean declaration strictly through `classify_obligation`.
fn classify_lean_declarations(
    file_path: &str,
    decls: &[LeanDecl],
    audits: &[AxiomAudit],
    diagnostics: &[VerifyDiagnostic],
    checked: bool,
) -> Vec<VerificationObligation> {
    let mut obligations = Vec::with_capacity(decls.len());
    for (idx, decl) in decls.iter().enumerate() {
        let local_diags: Vec<&VerifyDiagnostic> = diagnostics
            .iter()
            .filter(|d| {
                d.range.start_line >= decl.start_line && d.range.start_line <= decl.end_line
            })
            .collect();
        let has_error = local_diags
            .iter()
            .any(|d| d.severity == DiagnosticSeverityKind::Error);
        let audit = audits.get(idx).cloned().unwrap_or_default();
        // Lean elaborates a failed declaration to `sorryAx`: that is the error, not a hole.
        let has_hole = (audit.uses_sorry && !has_error)
            || local_diags
                .iter()
                .any(|d| d.message.contains("uses 'sorry'") || d.message.contains("admit"));
        let out_of_fuel = local_diags.iter().any(|d| {
            d.message.contains("deterministic timeout")
                || d.message.contains("(deterministic) timeout")
                || d.message.contains("maximum number of heartbeats")
                || d.message.contains("maximum recursion depth")
        });
        let accepted = checked && !has_error;
        let verdict = classify_obligation(ObligationFacts {
            accepted,
            has_hole,
            out_of_fuel,
            axiom_usage: AxiomUsage::from_flags(audit.depends_on_axiom(), decl.is_axiom),
        });
        let reason = local_diags.first().map(|d| d.message.clone());
        let axioms = if decl.is_axiom {
            vec![decl.name.clone()]
        } else {
            audit.custom
        };
        obligations.push(VerificationObligation {
            id: format!("lean:{file_path}:{}:{idx}", decl.name),
            name: decl.name.clone(),
            verifier_id: "lean".to_owned(),
            kind: if has_hole {
                ObligationKind::Hole
            } else {
                decl.kind.clone()
            },
            verdict,
            freshness: Freshness::Current,
            file_path: file_path.to_owned(),
            range: SourceRange {
                start_line: decl.start_line,
                start_col: 0,
                end_line: decl.end_line,
                end_col: 0,
            },
            detail: None,
            reason,
            doc: None,
            axioms,
            duration_ms: None,
            fuel_used: None,
            has_hole,
            parties: Vec::new(),
            bridge: None,
        });
    }
    obligations
}

/// Compute file-level Lean verdict from classified obligations and diagnostics.
fn compute_lean_file_verdict(
    obligations: &[VerificationObligation],
    diagnostics: &[VerifyDiagnostic],
    exit_ok: bool,
) -> Verdict {
    if has_error(diagnostics) || (!exit_ok && obligations.is_empty()) {
        return Verdict::Failed;
    }
    if obligations.is_empty() {
        return Verdict::Unknown {
            reason: UnknownReason::MissingEvidence,
        };
    }
    let verdicts: Vec<Verdict> = obligations.iter().map(|o| o.verdict.clone()).collect();
    aggregate_verdicts(&verdicts)
}

/// Single-line fallback range.
const fn single_line_range(line: i64) -> SourceRange {
    SourceRange {
        start_line: line,
        start_col: 0,
        end_line: line,
        end_col: 1,
    }
}

/// Resolve `(binary_path, optional ELAN_TOOLCHAIN)` so invoking `lean` outside
/// a `lean-toolchain` directory works even when no global `elan default` is set.
fn resolve_lean_invocation(
    bin: std::path::PathBuf,
    target: &Path,
    workspace_root: Option<&Path>,
) -> (std::path::PathBuf, Option<String>) {
    if std::env::var_os("ELAN_TOOLCHAIN").is_some() {
        return (bin, None);
    }
    if let Some(tc) =
        read_toolchain_ancestor(target).or_else(|| workspace_root.and_then(read_toolchain_ancestor))
    {
        return (bin, Some(tc));
    }
    match latest_installed_elan_lean_binary() {
        Some(direct) => (direct, None),
        None => (bin, None),
    }
}

/// Read a `lean-toolchain` file in `start` or any ancestor directory.
fn read_toolchain_ancestor(start: &Path) -> Option<String> {
    let dir = if start.is_dir() {
        start
    } else {
        start.parent()?
    };
    let tc_file = lspkit::path::find_ancestor(dir, "lean-toolchain")?;
    let raw = std::fs::read_to_string(tc_file).ok()?;
    let trimmed = raw.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

/// Locate the direct `lean` executable inside the latest installed `~/.elan/toolchains/*`.
fn latest_installed_elan_lean_binary() -> Option<std::path::PathBuf> {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?;
    let dir = std::path::PathBuf::from(home)
        .join(".elan")
        .join("toolchains");
    let exe_name = if cfg!(windows) { "lean.exe" } else { "lean" };
    let mut bins: Vec<std::path::PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|entry| entry.path().join("bin").join(exe_name))
        .filter(|candidate| candidate.is_file())
        .collect();
    bins.sort();
    bins.pop()
}
