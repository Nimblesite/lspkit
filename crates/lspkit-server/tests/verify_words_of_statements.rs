//! Rows speak the author's words, and a definition is never called a guarantee, whichever
//! system checked it. Tests [LSP-VERIFY-GENERIC-WORDS].

use lspkit_server::verify::adapters::lean::build_lean_report;
use lspkit_server::verify::adapters::muro::parse_muro_check_json;
use lspkit_server::verify::adapters::statement::comment_above;
use lspkit_server::verify::wire::{ObligationKind, Verdict, VerificationFileReport};
use serde_json::json;

/// What each row reads as: its promise, or its name without one.
fn labels(report: &VerificationFileReport) -> Vec<&str> {
    let rows = report.obligations.iter();
    rows.map(|row| row.detail.as_deref().unwrap_or(&row.name))
        .collect()
}

/// `count` audit lines saying that nothing after `source` rests on an axiom.
fn audits(source: &str, count: usize) -> String {
    let first = source.lines().count() + 1;
    let line = |n: usize| {
        let pos = json!({ "line": n, "column": 0 });
        let data = "'x' does not depend on any axioms";
        json!({ "severity": "information", "data": data, "pos": pos }).to_string() + "\n"
    };
    (first..first + count).map(line).collect()
}

#[test]
fn a_comment_is_a_promise_only_directly_above_its_declaration() {
    let cases = [
        ("-- Never negative.\nX", 1, Some("Never negative.")),
        ("--- | Never\n--   negative.\nX", 2, Some("Never negative.")),
        ("/-- Never negative. -/\nX", 1, Some("Never negative.")),
        (
            "/-- Never\n  negative. -/\n@[simp]\nX",
            3,
            Some("Never negative."),
        ),
        ("/-- Never\nnegative.\n-/\r\nX", 3, Some("Never negative.")),
        ("  -- Größe ≥ 0\n  X", 1, Some("Größe ≥ 0")),
        ("-- `X` is\n-- `Y`.\nX", 2, Some("X is Y.")),
        ("-- ``\nX", 1, None),
        ("-- Other.\n\nX", 2, None),
        ("-- Other.\nY\nX", 2, None),
        ("/-! The module. -/\nX", 1, None),
        ("never opened -/\nX", 1, None),
        ("--\nX", 1, None),
        ("/-- -/\nX", 1, None),
        ("X", 0, None),
        ("", 7, None),
        ("X", -1, None),
    ];
    for (source, line, expected) in cases {
        let promise = comment_above(source, line);
        assert_eq!(promise.as_deref(), expected, "{source:?}");
    }
}

#[test]
fn lean_theorems_read_as_their_comments_and_definitions_are_no_guarantees() {
    let source = "/-- Returns it. -/\ndef keep (n : Nat) := n\n\n\
                  /-- `keep` changes nothing. -/\n@[simp] theorem same : keep 1 = 1 := rfl\n\
                  @[simp] private theorem bare : True := trivial\n";
    let proved = build_lean_report("/w/a.lean", source, &audits(source, 3), "", true, 1);
    assert_eq!(proved.verdict, Verdict::Proved);
    assert_eq!(labels(&proved), ["keep changes nothing.", "bare"]);
    let kinds: Vec<_> = proved.obligations.iter().map(|row| &row.kind).collect();
    assert_eq!(kinds, [&ObligationKind::Theorem; 2]);

    // A definition that is wrong is never hidden.
    let error = json!({ "severity": "error", "data": "type mismatch",
                        "pos": { "line": 2, "column": 0 } });
    let stdout = format!("{error}\n{}", audits(source, 3));
    let failed = build_lean_report("/w/a.lean", source, &stdout, "", false, 1);
    assert_eq!(failed.verdict, Verdict::Failed);
    let first = failed.obligations.first().expect("the definition");
    assert_eq!(
        (labels(&failed).first(), &first.verdict),
        (Some(&"Returns it."), &Verdict::Failed)
    );

    let only = "def keep := 1\n";
    let model = build_lean_report("/w/a.lean", only, &audits(only, 1), "", true, 1);
    assert_eq!((labels(&model).len(), model.verdict), (0, Verdict::Proved));
}

#[test]
fn muro_evidence_reads_as_its_comment_and_definitions_are_no_guarantees() {
    let source = "-- Returns it.\ndef keep : run A := a\n\n-- `keep` changes nothing.\n\
                  def same : evidence B := refl\ndef bare : evidence C := refl\n";
    let check = |status: &str| {
        let row = |name: &str, kind: &str, line: u32, status: &str| {
            let at = json!({ "start": { "line": line, "column": 1 }, "end": null });
            json!({ "name": name, "kind": kind, "status": status, "range": at })
        };
        let rows = [
            row("keep", "run", 2, status),
            row("same", "evidence", 5, "proved"),
            row("bare", "evidence", 6, "proved"),
        ];
        let file = json!({ "path": "a.muro", "status": status, "definitions": rows });
        let doc = json!({ "schema": "muro.check/v1", "files": [file] }).to_string();
        parse_muro_check_json(&doc, source, "/w/a.muro", 1).expect("a report")
    };
    let proved = check("proved");
    assert_eq!(proved.verdict, Verdict::Proved);
    assert_eq!(labels(&proved), ["keep changes nothing.", "bare"]);
    let failed = check("failed");
    assert_eq!(failed.verdict, Verdict::Failed);
    assert_eq!(
        labels(&failed),
        ["Returns it.", "keep changes nothing.", "bare"]
    );
}
