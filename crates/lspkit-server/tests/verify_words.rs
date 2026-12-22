//! What the shared `CodeLens` says for every verdict and freshness, and where it says it.
//! Tests [LSP-VERIFY-LSP], [LSP-VERIFY-GENERIC].

use lspkit_server::verify::adapters::current_file_report;
use lspkit_server::verify::lsp::{file_code_lenses, obligation_badge};
use lspkit_server::verify::wire::{
    CodeBridgeLink, Freshness, ObligationKind, SourceRange, TargetLanguage, UnknownReason, Verdict,
    VerificationObligation,
};

/// The first line of a file.
const TOP: SourceRange = SourceRange {
    start_line: 0,
    start_col: 0,
    end_line: 0,
    end_col: 1,
};

/// A guarantee stated in `file`, about no code.
fn obligation(file: &str, verdict: Verdict, freshness: Freshness) -> VerificationObligation {
    VerificationObligation {
        id: format!("unheard-of:{file}"),
        name: "keep".to_owned(),
        verifier_id: "unheard-of".to_owned(),
        kind: ObligationKind::Theorem,
        verdict,
        freshness,
        file_path: file.to_owned(),
        range: TOP,
        detail: None,
        reason: None,
        doc: None,
        axioms: Vec::new(),
        duration_ms: None,
        fuel_used: None,
        has_hole: false,
        parties: Vec::new(),
        bridge: None,
    }
}

/// A link to a method, drifted or not.
fn link(drifted: bool) -> CodeBridgeLink {
    CodeBridgeLink {
        source_file: "/ws/A.fs".to_owned(),
        source_range: TOP,
        symbol_name: "A.keep".to_owned(),
        source_language: TargetLanguage::FSharp,
        proof_file: "/ws/a.proof".to_owned(),
        proof_range: TOP,
        theorem_name: "keep".to_owned(),
        drifted,
        drift_reason: None,
        revision_matches: !drifted,
    }
}

#[test]
fn every_state_reads_as_plain_words() {
    let unknown = |reason| Verdict::Unknown { reason };
    let current = [
        (Verdict::Proved, "✓ Proved"),
        (Verdict::Failed, "✗ Failed"),
        (
            unknown(UnknownReason::OutOfFuel),
            "⏱ Unknown (reached the check limit)",
        ),
        (unknown(UnknownReason::Timeout), "⏱ Unknown (timed out)"),
        (unknown(UnknownReason::Hole), "? Unknown (unfinished proof)"),
        (
            unknown(UnknownReason::AxiomDependency),
            "? Unknown (rests on an assumption)",
        ),
        (
            unknown(UnknownReason::MissingEvidence),
            "? Unknown (not proved yet)",
        ),
        (
            unknown(UnknownReason::Unsupported),
            "? Unknown (not checked)",
        ),
        (
            unknown(UnknownReason::ToolError),
            "? Unknown (the tool failed)",
        ),
    ];
    for (verdict, words) in current {
        for (freshness, expected) in [
            (Freshness::Current, words),
            (Freshness::Running, "⟳ Checking…"),
            (Freshness::Stale, "◌ Code changed since last check"),
        ] {
            let mut row = obligation("/ws/a.proof", verdict.clone(), freshness);
            let badge = obligation_badge(&row);
            let model_only = expected == "✓ Proved";
            assert!(badge.starts_with(expected), "{badge} is not {expected}");
            assert_eq!(badge.contains("not linked to code"), model_only, "{badge}");
            assert_eq!(
                badge.contains('✓'),
                model_only,
                "only a current proof: {badge}"
            );

            row.bridge = Some(link(false));
            assert_eq!(obligation_badge(&row), expected);
            row.bridge = Some(link(true));
            let badge = obligation_badge(&row);
            let checked = expected == words;
            assert!(badge.starts_with(expected), "{badge} is not {expected}");
            assert_eq!(badge.contains("since this proof was reviewed"), checked);
            assert_eq!(
                badge == expected,
                !checked,
                "a change is told once: {badge}"
            );
        }
    }
}

#[test]
fn a_lens_stands_only_in_the_file_that_states_the_guarantee() {
    let rows = ["/ws/project.json", "/ws/a.proof"]
        .map(|file| obligation(file, Verdict::Proved, Freshness::Current));
    let report = |file: &str| {
        let rows = rows.to_vec();
        current_file_report(file, "unheard-of", Verdict::Proved, 1, rows, Vec::new())
    };
    for checked in ["/ws/project.json", "/ws/a.proof", "/ws/other"] {
        for shown in ["/ws/project.json", "/ws/a.proof"] {
            let lenses = file_code_lenses("host", &report(checked), shown);
            assert_eq!(lenses.len(), 1, "{lenses:?}");
            let clicked = lenses.iter().all(|lens| lens.file_path == checked);
            assert!(clicked, "a click checks what was checked: {lenses:?}");
        }
        assert_eq!(
            file_code_lenses("host", &report(checked), "/ws/other"),
            Vec::new()
        );
    }
}
