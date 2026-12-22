//! A failed file always shows a failure, a promise two checks agree on is counted once,
//! and a Lean file may import its Lake project. Tests [LSP-VERIFY-GENERIC-FAILED],
//! [LSP-VERIFY-GENERIC-ONCE], [LSP-VERIFY-ADAPTER-LEAN-LAKE].

#[path = "verify_common/lean_tool.rs"]
mod lean_tool;

use std::path::Path;

use lspkit_server::verify::adapters::current_file_report;
use lspkit_server::verify::adapters::elan::lean_command;
use lspkit_server::verify::adapters::lean::LeanBackend;
use lspkit_server::verify::adapters::muro::parse_muro_check_json;
use lspkit_server::verify::backend::{VerifierBackend, VerifyConfig, VerifyContext};
use lspkit_server::verify::state::VerifyStore;
use lspkit_server::verify::wire::{
    DiagnosticSeverityKind, Freshness, ObligationKind, SourceRange, UnknownReason, Verdict,
    VerificationFileReport, VerificationObligation, VerificationWorkspaceReport, VerifyDiagnostic,
    VerifyFileParams,
};
use serde_json::json;

const HOLE: Verdict = Verdict::Unknown {
    reason: UnknownReason::Hole,
};

/// One line.
fn line(at: i64) -> SourceRange {
    SourceRange {
        start_line: at,
        start_col: 0,
        end_line: at,
        end_col: 4,
    }
}

/// A theorem at `at` in `file`.
fn row(id: &str, file: &str, at: i64, verdict: Verdict) -> VerificationObligation {
    VerificationObligation {
        id: id.to_owned(),
        name: id.to_owned(),
        verifier_id: "unheard-of".to_owned(),
        kind: ObligationKind::Theorem,
        verdict,
        freshness: Freshness::Current,
        file_path: file.to_owned(),
        range: line(at),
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

/// A message about line `at`.
fn said(severity: DiagnosticSeverityKind, at: i64, message: &str) -> VerifyDiagnostic {
    VerifyDiagnostic {
        severity,
        range: line(at),
        message: message.to_owned(),
        code: None,
        related: Vec::new(),
    }
}

/// The only row of `report`.
#[expect(clippy::expect_used, reason = "a missing row must fail the test")]
fn sole(report: &VerificationFileReport) -> &VerificationObligation {
    assert_eq!(report.obligations.len(), 1, "one row: {report:?}");
    report.obligations.first().expect("one row")
}

/// The report of `file` with `rows`.
fn report(
    file: &str,
    verdict: Verdict,
    rows: Vec<VerificationObligation>,
) -> VerificationFileReport {
    current_file_report(file, "unheard-of", verdict, 1, rows, Vec::new())
}

#[test]
fn a_file_that_cannot_be_read_shows_its_first_error() {
    let messages = vec![
        said(DiagnosticSeverityKind::Warning, 1, "odd"),
        said(DiagnosticSeverityKind::Error, 4, "expected ')'"),
        said(DiagnosticSeverityKind::Error, 9, "later"),
    ];
    let broken = current_file_report(
        "/w/größe laws.x",
        "unheard-of",
        Verdict::Failed,
        1,
        Vec::new(),
        messages,
    );
    let only = sole(&broken);
    assert_eq!(only.name, "größe laws.x");
    assert_eq!(only.verdict, Verdict::Failed);
    assert_eq!(only.reason.as_deref(), Some("expected ')'"));
    assert_eq!(
        (only.range.start_line, only.file_path.as_str()),
        (4, "/w/größe laws.x")
    );
    assert_eq!(broken.diagnostics.len(), 3, "no message is dropped");

    let silent = report("/w/a.x", Verdict::Failed, Vec::new());
    let only = sole(&silent);
    assert_eq!((only.range.start_line, &only.reason), (0, &None));
}

#[test]
fn a_failure_is_added_only_where_none_shows() {
    let file = "/w/a.x";
    let named = report(
        file,
        Verdict::Failed,
        vec![row("a", file, 1, Verdict::Failed)],
    );
    assert_eq!(named.obligations.len(), 1, "the failed promise says it");
    let unnamed = report(file, Verdict::Failed, vec![row("a", file, 1, HOLE)]);
    let verdicts: Vec<_> = unnamed.obligations.iter().map(|row| &row.verdict).collect();
    assert_eq!(verdicts, [&HOLE, &Verdict::Failed]);
    for verdict in [Verdict::Proved, HOLE] {
        let quiet = report(file, verdict, Vec::new());
        assert!(
            quiet.obligations.is_empty(),
            "no failure is invented: {quiet:?}"
        );
    }
}

#[test]
fn a_muro_file_that_cannot_be_read_is_a_failure() {
    let message = json!({ "severity": "error", "text": "unexpected token",
                          "range": { "start": { "line": 3, "column": 2 } } });
    let file = json!({ "path": "a.muro", "status": "failed",
                       "diagnostics": [message], "definitions": [] });
    let doc = json!({ "schema": "muro.check/v1", "files": [file] }).to_string();
    let broken = parse_muro_check_json(&doc, "", "/w/a.muro", 1).expect("a report");
    let only = sole(&broken);
    assert_eq!(
        (only.name.as_str(), &only.verdict),
        ("a.muro", &Verdict::Failed)
    );
    assert_eq!(only.reason.as_deref(), Some("unexpected token"));
    assert_eq!(only.range.start_line, 2);
}

/// The workspace after `own`, the file's own check, and `project`, the project's.
fn both(
    own: Vec<VerificationObligation>,
    project: Vec<VerificationObligation>,
) -> VerificationWorkspaceReport {
    let mut store = VerifyStore::new();
    for (file, rows) in [("/w/Laws.lean", own), ("/w/App.fsproj", project)] {
        let run = store.begin_run(file);
        assert!(store.record_report(report(file, Verdict::Proved, rows), run));
    }
    let kept = store
        .file_report("/w/Laws.lean")
        .map(|own| own.obligations.len());
    assert_ne!(kept, Some(0), "the file's own report keeps its rows");
    store.workspace_report()
}

/// The ids listed.
fn ids(workspace: &VerificationWorkspaceReport) -> Vec<&str> {
    let rows = workspace.files.iter().flat_map(|file| &file.obligations);
    let mut ids: Vec<_> = rows.map(|row| row.id.as_str()).collect();
    ids.sort_unstable();
    ids
}

#[test]
fn a_promise_two_checks_agree_on_is_counted_once() {
    let laws = "/w/Laws.lean";
    let at = |id, line, verdict| row(id, laws, line, verdict);
    let proved = || Verdict::Proved;

    let agree = both(
        vec![at("own", 1, proved())],
        vec![at("project", 1, proved())],
    );
    assert_eq!((ids(&agree), agree.proved_count), (vec!["project"], 1));

    let disagree = both(vec![at("own", 1, HOLE)], vec![at("project", 1, proved())]);
    assert_eq!(
        ids(&disagree),
        ["own", "project"],
        "a different result is news"
    );
    assert_eq!((disagree.proved_count, disagree.unknown_count), (1, 1));

    let linked = both(
        vec![at("own", 1, proved())],
        vec![at("project", 1, Verdict::Failed)],
    );
    assert_eq!(ids(&linked), ["project"], "the code broke its link");
    assert_eq!((linked.proved_count, linked.failed_count), (0, 1));

    let more = both(
        vec![at("own", 1, proved()), at("extra", 2, proved())],
        vec![at("project", 1, proved())],
    );
    assert_eq!(
        ids(&more),
        ["extra", "project"],
        "another line, another promise"
    );

    let same_line = both(
        vec![at("own", 1, proved()), at("extra", 1, proved())],
        vec![at("project", 1, proved())],
    );
    assert_eq!(
        ids(&same_line),
        ["extra", "project"],
        "one row accounts for one"
    );
    assert_eq!(same_line.proved_count, 2);

    let elsewhere = both(
        vec![at("own", 1, proved())],
        vec![row("project", "/w/Other.lean", 1, proved())],
    );
    assert_eq!(ids(&elsewhere), ["own", "project"], "another file");
}

#[test]
fn a_stale_result_is_not_the_same_as_a_current_one() {
    let mut store = VerifyStore::new();
    for (file, id) in [("/w/Laws.lean", "own"), ("/w/App.fsproj", "project")] {
        let run = store.begin_run(file);
        let rows = vec![row(id, "/w/Laws.lean", 1, Verdict::Proved)];
        assert!(store.record_report(report(file, Verdict::Proved, rows), run));
    }
    assert_eq!(ids(&store.workspace_report()), ["project"]);
    assert!(store.mark_stale("/w/Laws.lean").is_some(), "a tracked file");
    let edited = store.workspace_report();
    assert_eq!(ids(&edited), ["own", "project"]);
    assert_eq!((edited.proved_count, edited.stale_count), (1, 1));

    let run = store.begin_run("/w/Laws.lean");
    let rows = vec![row("own", "/w/Laws.lean", 1, Verdict::Proved)];
    assert!(store.record_report(report("/w/Laws.lean", Verdict::Proved, rows), run));
    assert!(store.mark_stale("/w/App.fsproj").is_some(), "tracked");
    let code_changed = store.workspace_report();
    assert_eq!(ids(&code_changed), ["project"], "the linked result wins");
    assert_eq!(
        (code_changed.proved_count, code_changed.stale_count),
        (0, 1)
    );
}

#[test]
fn lake_runs_only_for_a_file_in_a_lake_project() {
    let dir = tempfile::tempdir().expect("temp dir");
    let lake_name = if cfg!(windows) { "lake.exe" } else { "lake" };
    let (lean, lake) = (
        dir.path().join("bin/lean"),
        dir.path().join("bin").join(lake_name),
    );
    let project = dir.path().join("proofs");
    let target = project.join("Deep/Laws.lean");
    for folder in [target.parent(), lean.parent()] {
        std::fs::create_dir_all(folder.expect("a folder")).expect("create");
    }
    let command = || lean_command(lean.clone(), &target, "/tmp/copy.lean");
    let plain = ["--json", "/tmp/copy.lean"];

    let no_project = command();
    assert_eq!(
        (&no_project.program, no_project.args.as_slice()),
        (&lean, &plain.map(str::to_owned)[..])
    );
    assert_eq!(no_project.cwd.as_deref(), target.parent());

    for lakefile in ["lakefile.lean", "lakefile.toml"] {
        let file = project.join(lakefile);
        std::fs::write(&file, "").expect("write lakefile");
        assert_eq!(command(), no_project, "no `lake` beside `lean`");
        std::fs::write(&lake, "").expect("write lake");
        let in_project = command();
        assert_eq!(in_project.program, lake, "{lakefile}");
        assert_eq!(
            in_project.args,
            ["--quiet", "lean", "/tmp/copy.lean", "--", "--json"]
        );
        assert_eq!(in_project.cwd.as_deref(), Some(project.as_path()));
        std::fs::remove_file(&file).expect("remove lakefile");
        assert_eq!(command(), no_project, "no project");
        std::fs::remove_file(&lake).expect("remove lake");
    }
}

/// Check `file` with the real Lean, trusted.
#[expect(
    clippy::expect_used,
    reason = "a run that cannot start must fail the test"
)]
async fn check(file: &Path) -> VerificationFileReport {
    let context = VerifyContext {
        config: VerifyConfig {
            trusted_workspace: true,
            ..VerifyConfig::default()
        },
        workspace_root: None,
    };
    let params = VerifyFileParams {
        file_path: file.to_string_lossy().into_owned(),
        content: None,
        timeout_secs: Some(120),
        fuel: None,
        generate_tests: None,
        verifier_id: None,
    };
    let checked = LeanBackend.verify_file(&context, &params).await;
    checked.expect("Lean ran")
}

#[tokio::test]
async fn a_lean_file_may_import_its_project() {
    let _lake = lean_tool::require("lake");
    let dir = tempfile::tempdir().expect("temp dir");
    let write = |name: &str, text: &str| std::fs::write(dir.path().join(name), text).expect(name);
    write(
        "lakefile.toml",
        "name = \"proofs\"\n[[lean_lib]]\nname = \"Model\"\n",
    );
    write("Model.lean", "def keep (n : Nat) := n\n");
    write(
        "Laws.lean",
        "import Model\n/-- Changes nothing. -/\ntheorem same : keep 1 = 1 := rfl\n",
    );
    let laws = dir.path().join("Laws.lean");

    let proved = check(&laws).await;
    assert_eq!(proved.verdict, Verdict::Proved, "{proved:?}");
    let only = sole(&proved);
    assert_eq!(only.detail.as_deref(), Some("Changes nothing."));
    assert_eq!(only.verdict, Verdict::Proved);

    write("Model.lean", "def keep (n : Nat) := n + 1\n");
    let changed = check(&laws).await;
    assert_eq!(
        changed.verdict,
        Verdict::Failed,
        "a changed model is rebuilt"
    );

    write("Model.lean", "def keep (n : Nat) : String := n\n");
    let broken = check(&laws).await;
    assert_eq!(broken.verdict, Verdict::Failed, "{broken:?}");
    let failed = broken
        .obligations
        .iter()
        .find(|row| row.verdict == Verdict::Failed);
    let reason = failed
        .and_then(|row| row.reason.as_deref())
        .unwrap_or_default();
    assert!(
        reason.starts_with("error:") && reason.contains("Model.lean"),
        "{reason}"
    );
}
