//! What a declaration promises, in the words of its author ([LSP-VERIFY-GENERIC-WORDS]).

use std::path::Path;

use crate::verify::wire::{
    DiagnosticSeverityKind, Freshness, ObligationKind, SourceRange, Verdict,
    VerificationObligation, VerifyDiagnostic,
};

/// The comment written directly above the zero-based `line` of `source`, as one line of
/// text: a run of `--` lines or one `/- … -/` block. A blank line in between, or no
/// comment, is no promise. Attribute lines (`@[…]`) between the two are skipped.
#[must_use]
pub fn comment_above(source: &str, line: i64) -> Option<String> {
    let above = source.lines().take(usize::try_from(line).ok()?);
    let above: Vec<&str> = above.map(str::trim).collect();
    let mut above = above.iter().rev().copied().peekable();
    let attribute = |text: &&str| text.starts_with("@[") && text.ends_with(']');
    while above.next_if(attribute).is_some() {}
    let mut lines: Vec<&str> = if above.peek()?.ends_with("-/") {
        block(above)
    } else {
        above
            .map_while(|text| text.strip_prefix("--"))
            .map(|text| {
                text.trim_start_matches('-')
                    .trim_start()
                    .trim_start_matches('|')
            })
            .collect()
    };
    lines.reverse();
    // Rows are plain text, where a code mark is only noise.
    let text = lines.join(" ").replace('`', "");
    let words: Vec<&str> = text.split_whitespace().collect();
    (!words.is_empty()).then(|| words.join(" "))
}

/// The text of the block comment whose lines come last first; empty if it never opens or
/// is a module's own `/-! … -/`.
fn block<'a>(last_first: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
    let mut lines = Vec::new();
    for text in last_first {
        let text = text.trim_end_matches("-/");
        if let Some(opening) = text.strip_prefix("/-") {
            if opening.starts_with('!') {
                break;
            }
            lines.push(opening.trim_start_matches('-'));
            return lines;
        }
        lines.push(text);
    }
    Vec::new()
}

/// Whether `row` is something to show the user: every promise is, and so is a definition
/// that fails, has a hole or rests on an axiom. A definition that merely checks promises
/// nothing, so listing it as proved would claim a guarantee nobody wrote.
#[must_use]
pub(super) fn is_guarantee(row: &VerificationObligation) -> bool {
    let definition = matches!(row.kind, ObligationKind::Run | ObligationKind::Spec);
    !(definition && row.verdict == Verdict::Proved)
}

/// Make a failed file show a failure and why: a failed row without a reason takes the
/// first error's, and a file with no failed row gains one ([LSP-VERIFY-GENERIC-FAILED]).
pub(super) fn show_failure(
    rows: &mut Vec<VerificationObligation>,
    file_path: &str,
    verifier_id: &str,
    diagnostics: &[VerifyDiagnostic],
) {
    let error = diagnostics
        .iter()
        .find(|found| found.severity == DiagnosticSeverityKind::Error);
    let mut shown = false;
    for row in rows.iter_mut().filter(|row| row.verdict == Verdict::Failed) {
        shown = true;
        if row.reason.is_none() {
            row.reason = error.map(|error| error.message.clone());
        }
    }
    if !shown {
        rows.push(failed_file(file_path, verifier_id, error));
    }
}

/// The row of a file that failed without saying which promise did: one whose text cannot
/// be read has no declarations left to show. It stands where `error` is.
fn failed_file(
    file_path: &str,
    verifier_id: &str,
    error: Option<&VerifyDiagnostic>,
) -> VerificationObligation {
    let name = Path::new(file_path).file_name();
    VerificationObligation {
        id: format!("{verifier_id}:{file_path}"),
        name: name.map_or_else(
            || file_path.to_owned(),
            |name| name.to_string_lossy().into_owned(),
        ),
        verifier_id: verifier_id.to_owned(),
        kind: ObligationKind::Theorem,
        verdict: Verdict::Failed,
        freshness: Freshness::Current,
        file_path: file_path.to_owned(),
        range: error.map_or(
            SourceRange {
                start_line: 0,
                start_col: 0,
                end_line: 0,
                end_col: 0,
            },
            |error| error.range.clone(),
        ),
        detail: None,
        reason: error.map(|error| error.message.clone()),
        doc: None,
        axioms: Vec::new(),
        duration_ms: None,
        fuel_used: None,
        has_hole: false,
        parties: Vec::new(),
        bridge: None,
    }
}
