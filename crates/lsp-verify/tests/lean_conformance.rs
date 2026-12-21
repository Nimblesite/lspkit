//! Exhaustive Rust ↔ Lean 4 conformance gate ([LSP-VERIFY-PROOFS]).
//!
//! Verifies that `lsp_verify::state` agrees 100% with the canonical JSON table
//! emitted directly by `proofs/VerificationStateTable.lean`:
//! - All 32 `classify_obligation` inputs (`Bool^5`).
//! - All 220 `aggregate_verdicts` unordered multisets up to size 3, AND every
//!   permutation of each multiset (checking commutativity & associativity).
//! - All 20 `aggregate_freshness` unordered multisets up to size 3, AND every
//!   permutation of each multiset.
//! - All 27 `(Verdict, Freshness)` pairs for `is_effective_proved`.
//! - When `lake` is installed on the host, also re-executes Lean live to verify
//!   that `docs/models/verification-state-conformance.json` has zero drift from
//!   `proofs/VerificationState.lean`.

use std::path::PathBuf;
use std::process::Command;

use lsp_verify::state::{
    AxiomUsage, ObligationFacts, aggregate_freshness, aggregate_verdicts, classify_obligation,
    is_effective_proved,
};
use lsp_verify::wire::{Freshness, Verdict};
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
        .ok_or("lsp-verify lives two directories below workspace root")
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

#[test]
fn committed_table_matches_live_lean_output_when_lake_is_installed() {
    let extra = lsp_verify::paths::default_tool_dirs();
    let Some(lake) = lsp_verify::paths::find_command("lake", &extra) else {
        return;
    };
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
