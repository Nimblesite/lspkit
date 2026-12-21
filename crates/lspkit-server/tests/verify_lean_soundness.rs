//! A Lean run that did not check a declaration never reports it `Proved`
//! ([LSP-VERIFY-INVARIANTS], [LSP-VERIFY-ADAPTER-LEAN], [LSP-VERIFY-TESTING]).

use lspkit_server::verify::adapters::lean::build_lean_report;
use lspkit_server::verify::wire::{UnknownReason, Verdict};

const SOURCE: &str =
    "import Mathlib.Logic\n\ntheorem a : 1 = 1 := rfl\n\ntheorem b : 2 = 2 := rfl\n";

fn error_at(line: i64, message: &str) -> String {
    format!(
        "{{\"severity\":\"error\",\"data\":\"{message}\",\"pos\":{{\"line\":{line},\"column\":0}}}}\n"
    )
}

/// What Lean prints for the `#print axioms` lines appended after `SOURCE`'s five lines.
fn clean_audit() -> String {
    ["a", "b"]
        .iter()
        .zip(6..)
        .map(|(name, line)| {
            format!(
                "{{\"severity\":\"information\",\"data\":\"'{name}' does not depend on any axioms\",\"pos\":{{\"line\":{line},\"column\":0}}}}\n"
            )
        })
        .collect::<Vec<_>>()
        .concat()
}

fn verdicts(
    report: &lspkit_server::verify::wire::VerificationFileReport,
) -> Vec<(String, Verdict)> {
    report
        .obligations
        .iter()
        .map(|o| (o.name.clone(), o.verdict.clone()))
        .collect()
}

/// `lean` killed (exit 137) with no output checked nothing: nothing is proved.
#[test]
fn silent_crash_proves_nothing() {
    let report = build_lean_report("/ws/a.lean", SOURCE, "", "", false, 5);
    assert_eq!(
        report.verdict,
        Verdict::Failed,
        "a dead checker fails the file"
    );
    assert_eq!(
        report.obligations.len(),
        2,
        "both theorems are still listed"
    );
    assert!(
        report
            .obligations
            .iter()
            .all(|o| o.verdict != Verdict::Proved),
        "a crash proves nothing: {:?}",
        verdicts(&report)
    );
}

/// A crash that only wrote to stderr is not localized to any declaration.
#[test]
fn stderr_crash_proves_nothing() {
    let report = build_lean_report("/ws/a.lean", SOURCE, "", "PANIC at elaborator", false, 5);
    assert_eq!(report.verdict, Verdict::Failed);
    assert_eq!(
        report.diagnostics.len(),
        1,
        "stderr surfaces as one diagnostic"
    );
    assert!(
        report
            .obligations
            .iter()
            .all(|o| o.verdict != Verdict::Proved),
        "{:?}",
        verdicts(&report)
    );
}

/// An import error sits outside every declaration: the theorems were never elaborated.
#[test]
fn header_error_proves_nothing() {
    let stdout = error_at(1, "unknown module prefix 'Mathlib'");
    let report = build_lean_report("/ws/a.lean", SOURCE, &stdout, "", false, 5);
    assert_eq!(report.verdict, Verdict::Failed);
    assert_eq!(report.diagnostics.len(), 1);
    assert!(
        report
            .obligations
            .iter()
            .all(|o| o.verdict != Verdict::Proved),
        "{:?}",
        verdicts(&report)
    );
}

/// An error inside one theorem still lets Lean check the others: the clean one stays proved.
#[test]
fn localized_error_fails_only_its_declaration() {
    let stdout = error_at(5, "type mismatch") + &clean_audit();
    let report = build_lean_report("/ws/a.lean", SOURCE, &stdout, "", false, 5);
    assert_eq!(report.verdict, Verdict::Failed, "the file has an error");
    assert_eq!(
        verdicts(&report),
        [
            ("a".to_owned(), Verdict::Proved),
            ("b".to_owned(), Verdict::Failed)
        ]
    );
}

/// Lean's heartbeat exhaustion is out of fuel, which is Unknown, never Failed or Proved.
#[test]
fn heartbeat_timeout_is_unknown_out_of_fuel() {
    let stdout = error_at(
        3,
        "(deterministic) timeout at `isDefEq`, maximum number of heartbeats (2) has been reached",
    ) + &clean_audit();
    let report = build_lean_report("/ws/a.lean", SOURCE, &stdout, "", false, 5);
    let by_name = verdicts(&report);
    assert_eq!(
        by_name.first(),
        Some(&(
            "a".to_owned(),
            Verdict::Unknown {
                reason: UnknownReason::OutOfFuel
            }
        ))
    );
    assert_eq!(by_name.get(1), Some(&("b".to_owned(), Verdict::Proved)));
    assert_ne!(report.verdict, Verdict::Proved);
}

/// A clean run with exit 0 proves every declaration.
#[test]
fn clean_run_proves_every_declaration() {
    let report = build_lean_report("/ws/a.lean", SOURCE, &clean_audit(), "", true, 5);
    assert_eq!(report.verdict, Verdict::Proved);
    assert_eq!(report.obligations.len(), 2);
    assert!(
        report
            .obligations
            .iter()
            .all(|o| o.verdict == Verdict::Proved)
    );
}

/// Without Lean's `#print axioms` answer a clean run proves nothing: the axioms are unknown.
#[test]
fn missing_axiom_audit_proves_nothing() {
    let report = build_lean_report("/ws/a.lean", SOURCE, "", "", true, 5);
    let unknown = Verdict::Unknown {
        reason: UnknownReason::AxiomDependency,
    };
    assert_eq!(report.verdict, unknown);
    assert_eq!(
        verdicts(&report),
        [("a".to_owned(), unknown.clone()), ("b".to_owned(), unknown)]
    );
    assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
}

/// A hidden `sorryAx` (a `sorry` in an imported lemma) is a hole even with no local warning.
#[test]
fn imported_sorry_is_a_hole() {
    let stdout = clean_audit().replacen(
        "does not depend on any axioms",
        "depends on axioms: [propext, sorryAx]",
        1,
    );
    let report = build_lean_report("/ws/a.lean", SOURCE, &stdout, "", true, 5);
    assert_eq!(
        verdicts(&report),
        [
            (
                "a".to_owned(),
                Verdict::Unknown {
                    reason: UnknownReason::Hole
                }
            ),
            ("b".to_owned(), Verdict::Proved)
        ]
    );
    assert!(report.obligations.iter().all(|o| o.axioms.is_empty()));
}
