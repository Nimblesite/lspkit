//! Exhaustive Rust ↔ Lean 4 conformance gate ([LSP-VERIFY-PROOFS]).
//!
//! Verifies that `lspkit_server::verify::state` agrees 100% with the canonical JSON table
//! emitted directly by `proofs/VerificationStateTable.lean`:
//! - All 32 `classify_obligation` inputs (`Bool^5`).
//! - All 220 `aggregate_verdicts` unordered multisets up to size 3, AND every
//!   permutation of each multiset (checking commutativity & associativity).
//! - All 20 `aggregate_freshness` unordered multisets up to size 3, AND every
//!   permutation of each multiset.
//! - All 27 `(Verdict, Freshness)` pairs for `is_effective_proved`.
//! - All 341 sequences of up to 4 document events after a run begins, replayed on the
//!   shipped `VerifyStore`: is the run's late result accepted?
//! - Re-executes Lean live (Lean is required, as in CI) to verify
//!   that `docs/models/verification-state-conformance.json` has zero drift from
//!   `proofs/VerificationState.lean`.

use std::path::PathBuf;
use std::process::Command;

#[path = "verify_common/lean_tool.rs"]
mod lean_tool;

use lspkit_server::verify::state::{
    AxiomUsage, ObligationFacts, VerifyStore, aggregate_freshness, aggregate_verdicts,
    classify_obligation, is_effective_proved,
};
use lspkit_server::verify::wire::{Freshness, Verdict, VerificationFileReport};
use serde::Deserialize;

/// Root structure of `docs/models/verification-state-conformance.json`.
#[derive(Debug, Deserialize)]
struct ConformanceTable {
    /// All 32 `classifyObligation` rows.
    classify_obligation: Vec<ClassifyRow>,
    /// All 220 `aggregateVerdicts` rows (multisets up to size 3).
    aggregate_verdicts: Vec<VerdictAggRow>,
    /// All 20 `aggregateFreshness` rows (multisets up to size 3).
    aggregate_freshness: Vec<FreshnessAggRow>,
    /// All 27 `isEffectiveProved` rows.
    effective_proved: Vec<EffectiveRow>,
    /// All 341 `DocClock` event sequences up to length 4.
    late_results: Vec<LateResultRow>,
}

/// What happened to a document while a run of it was in flight. Mirrors Lean's `DocEvent`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum DocEvent {
    /// Another run of the same document started.
    Begin,
    /// The document was edited.
    Edit,
    /// The document was forgotten.
    Forget,
    /// Another document changed.
    Other,
}

/// Whether a run's result still counts after `events`.
#[derive(Debug, Deserialize)]
struct LateResultRow {
    /// Events between the run's start and its result.
    events: Vec<DocEvent>,
    /// Expected answer from Lean.
    accepted: bool,
}

/// One row of the 32-case `classifyObligation` truth table.
#[derive(Debug, Deserialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "deserializes exact 5-bool Lean classifyObligation conformance row"
)]
struct ClassifyRow {
    /// Checker accepted flag.
    accepted: bool,
    /// Unsolved hole flag.
    has_hole: bool,
    /// Out-of-fuel flag.
    out_of_fuel: bool,
    /// Depends-on-axiom flag.
    has_axiom_dep: bool,
    /// Axiom-declaration flag.
    is_axiom: bool,
    /// Expected verdict from Lean.
    verdict: Verdict,
}

/// One row of the `aggregateVerdicts` multiset table.
#[derive(Debug, Deserialize)]
struct VerdictAggRow {
    /// Input verdicts (length 0..=3).
    inputs: Vec<Verdict>,
    /// Expected aggregated verdict from Lean.
    verdict: Verdict,
}

/// One row of the `aggregateFreshness` multiset table.
#[derive(Debug, Deserialize)]
struct FreshnessAggRow {
    /// Input freshness values (length 0..=3).
    inputs: Vec<Freshness>,
    /// Expected aggregated freshness from Lean.
    freshness: Freshness,
}

/// One row of the `isEffectiveProved` truth table.
#[derive(Debug, Deserialize)]
struct EffectiveRow {
    /// Verdict input.
    verdict: Verdict,
    /// Freshness input.
    freshness: Freshness,
    /// Expected boolean from Lean.
    effective_proved: bool,
}

/// Resolve workspace root two levels above `CARGO_MANIFEST_DIR`.
fn workspace_root() -> Result<PathBuf, &'static str> {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .map(PathBuf::from)
        .ok_or("lspkit-server lives two directories below workspace root")
}

/// Load the Lean-emitted conformance table from `docs/models/verification-state-conformance.json`.
fn load_table() -> Result<(String, ConformanceTable), String> {
    let root = workspace_root()?;
    let path = root.join("docs/models/verification-state-conformance.json");
    let raw = std::fs::read_to_string(&path)
        .map_err(|err| format!("failed reading {}: {err}", path.display()))?;
    let parsed: ConformanceTable = serde_json::from_str(&raw)
        .map_err(|err| format!("conformance JSON must deserialize cleanly: {err}"))?;
    Ok((raw, parsed))
}

/// Generate every permutation of a slice of length <= 3 without indexing.
fn permutations_up_to_3<T: Clone>(items: &[T]) -> Vec<Vec<T>> {
    match items {
        [] => vec![Vec::new()],
        [a] => vec![vec![a.clone()]],
        [a, b] => vec![vec![a.clone(), b.clone()], vec![b.clone(), a.clone()]],
        [a, b, c] => vec![
            vec![a.clone(), b.clone(), c.clone()],
            vec![a.clone(), c.clone(), b.clone()],
            vec![b.clone(), a.clone(), c.clone()],
            vec![b.clone(), c.clone(), a.clone()],
            vec![c.clone(), a.clone(), b.clone()],
            vec![c.clone(), b.clone(), a.clone()],
        ],
        _ => vec![items.to_vec()],
    }
}

/// Assert every permutation of every multiset row matches `aggregate`.
fn assert_multiset_conformance<T, F>(
    rows: &[(&[T], &T)],
    expected_len: usize,
    label: &str,
    aggregate: F,
) where
    T: Clone + PartialEq + std::fmt::Debug,
    F: Fn(&[T]) -> T,
{
    assert_eq!(rows.len(), expected_len, "unexpected {label} row count");
    for (inputs, expected) in rows {
        for perm in permutations_up_to_3(inputs) {
            let got = aggregate(&perm);
            assert_eq!(&got, *expected, "drift on {label} permutation {perm:?}");
        }
    }
}

#[test]
fn rust_state_machine_matches_lean_emitted_conformance_table() {
    let (_raw, table) = load_table().expect("load conformance table");

    assert_eq!(
        table.classify_obligation.len(),
        32,
        "must cover all 2^5 = 32 classifyObligation inputs"
    );
    for row in &table.classify_obligation {
        let got = classify_obligation(ObligationFacts {
            accepted: row.accepted,
            has_hole: row.has_hole,
            out_of_fuel: row.out_of_fuel,
            axiom_usage: AxiomUsage::from_flags(row.has_axiom_dep, row.is_axiom),
        });
        assert_eq!(got, row.verdict, "drift on classify_obligation row {row:?}");
    }

    let verdict_rows: Vec<(&[Verdict], &Verdict)> = table
        .aggregate_verdicts
        .iter()
        .map(|row| (row.inputs.as_slice(), &row.verdict))
        .collect();
    assert_multiset_conformance(&verdict_rows, 220, "aggregate_verdicts", aggregate_verdicts);

    let freshness_rows: Vec<(&[Freshness], &Freshness)> = table
        .aggregate_freshness
        .iter()
        .map(|row| (row.inputs.as_slice(), &row.freshness))
        .collect();
    assert_multiset_conformance(
        &freshness_rows,
        20,
        "aggregate_freshness",
        aggregate_freshness,
    );

    assert_eq!(
        table.effective_proved.len(),
        27,
        "must cover all 9x3 = 27 (Verdict, Freshness) pairs"
    );
    for row in &table.effective_proved {
        let got = is_effective_proved(&row.verdict, &row.freshness);
        assert_eq!(
            got, row.effective_proved,
            "drift on is_effective_proved row {row:?}"
        );
    }
}

/// A minimal proved report for `file`.
fn proved_report(file: &str) -> Result<VerificationFileReport, serde_json::Error> {
    serde_json::from_value(serde_json::json!({
        "file_path": file, "verifier_id": "any", "obligations": [], "diagnostics": [],
        "verdict": { "kind": "Proved" }, "freshness": { "kind": "Current" },
        "artifacts": [], "witnesses": [], "generation": 0, "duration_ms": 0
    }))
}

#[test]
fn a_superseded_run_never_overwrites_newer_state() {
    const FILE: &str = "/ws/doc";
    let report = proved_report(FILE).expect("report deserializes");
    let mut store = VerifyStore::new();
    assert_eq!(
        store.mark_stale(FILE),
        None,
        "never verified: nothing to retire"
    );
    assert_eq!(store.tracked_count(), 0, "and nothing stored for it");

    let first = store.begin_run(FILE);
    let edited = store
        .mark_stale(FILE)
        .expect("a running document is tracked");
    assert!(edited > first);
    assert!(!store.record_report(report.clone(), first));
    assert!(
        store.file_report(FILE).is_none(),
        "the late report was rejected"
    );

    let second = store.begin_run(FILE);
    assert_eq!(second, edited, "a run belongs to the newest text");
    store.fail_run(FILE);
    assert!(
        store.record_report(report.clone(), second),
        "another run's failure does not discard this one"
    );
    assert_eq!(
        store.file_report(FILE).map(|r| r.verdict.clone()),
        Some(Verdict::Proved)
    );

    store.forget_document(FILE);
    assert!(!store.record_report(report.clone(), second), "forgotten");
    let third = store.begin_run(FILE);
    assert!(third > second, "a generation is never handed out twice");
    assert!(!store.record_report(report.clone(), second));
    assert!(store.record_report(report, third));
}

#[test]
fn a_late_result_counts_exactly_when_lean_says_so() {
    const FILE: &str = "/ws/doc";
    let (_raw, table) = load_table().expect("load conformance table");
    assert_eq!(table.late_results.len(), 341, "4^0 + 4^1 + 4^2 + 4^3 + 4^4");
    let report = proved_report(FILE).expect("report deserializes");
    for row in &table.late_results {
        let mut store = VerifyStore::new();
        let run = store.begin_run(FILE);
        for event in &row.events {
            match event {
                DocEvent::Begin => drop(store.begin_run(FILE)),
                DocEvent::Edit => drop(store.mark_stale(FILE)),
                DocEvent::Forget => store.forget_document(FILE),
                DocEvent::Other => store.fail_run("/ws/other"),
            }
        }
        let accepted = store.record_report(report.clone(), run);
        assert_eq!(accepted, row.accepted, "drift on {row:?}");
        assert_eq!(store.file_report(FILE).is_some(), accepted, "{row:?}");
        let proved = store.workspace_report().proved_count;
        assert_eq!(proved, 0, "no obligations, nothing proved: {row:?}");
        assert!(store.tracked_count() <= 1, "one document at most: {row:?}");
    }
}

#[test]
fn committed_table_matches_live_lean_output() {
    let lake = lean_tool::require("lake");
    let proofs_dir = workspace_root().expect("workspace root").join("proofs");
    let build = Command::new(&lake)
        .args(["build", "VerificationState"])
        .current_dir(&proofs_dir)
        .output()
        .expect("lake build VerificationState must execute");
    assert!(
        build.status.success(),
        "lake build VerificationState failed: {}",
        String::from_utf8_lossy(&build.stderr)
    );
    let emit = Command::new(&lake)
        .args(["env", "lean", "--run", "VerificationStateTable.lean"])
        .current_dir(&proofs_dir)
        .output()
        .expect("lake env lean --run VerificationStateTable.lean must execute");
    assert!(
        emit.status.success(),
        "VerificationStateTable.lean failed: {}",
        String::from_utf8_lossy(&emit.stderr)
    );
    let emitted = String::from_utf8(emit.stdout).expect("Lean output must be UTF-8");
    let (committed, _table) = load_table().expect("load conformance table");
    assert_eq!(
        emitted, committed,
        "docs/models/verification-state-conformance.json drifted from proofs/VerificationState.lean — regenerate with `lake env lean --run VerificationStateTable.lean > ../docs/models/verification-state-conformance.json`"
    );
}
