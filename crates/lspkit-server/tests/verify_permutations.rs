//! Input permutations of the verify engine's public surface: sparse and malformed
//! `muro.check/v1` documents, malformed generated-test origins, stale badges, generation
//! races, toolchain resolution and command dispatch errors ([LSP-VERIFY-TESTING],
//! [LSP-VERIFY-ADAPTER-MURO], [LSP-VERIFY-FRESHNESS], [LSP-VERIFY-WIRE-METHODS]).

use std::path::Path;
use std::sync::Arc;

use lspkit_server::verify::adapters::elan::resolve_lean_invocation;
use lspkit_server::verify::adapters::muro::{
    extract_generated_test_origins, parse_muro_check_json,
};
use lspkit_server::verify::lsp::obligation_badge;
use lspkit_server::verify::paths::find_command;
use lspkit_server::verify::process::run_command_bounded;
use lspkit_server::verify::state::{DocVerifyState, VerifyStore, apply_result};
use lspkit_server::verify::wire::{DetectToolsParams, VerifyFileParams, VerifyWorkspaceParams};
use lspkit_server::verify::wire::{
    Freshness, ObligationKind, UnknownReason, Verdict, VerificationFileReport,
};
use lspkit_server::verify::{NoopEvents, VerificationService, VerifyConfig, VerifyError};
use serde_json::{Value, json};

/// A one-file `muro.check/v1` document with `status`, `diagnostics` and `definitions`.
fn muro_doc(status: &str, diagnostics: &Value, definitions: &Value) -> String {
    json!({
        "schema": "muro.check/v1",
        "files": [{ "path": "p.muro", "status": status, "diagnostics": diagnostics, "definitions": definitions }]
    })
    .to_string()
}

/// Parse `doc` for `/ws/p.muro`.
fn parse(doc: &str) -> Result<VerificationFileReport, VerifyError> {
    parse_muro_check_json(doc, "/ws/p.muro", 3)
}

const MISSING: Verdict = Verdict::Unknown {
    reason: UnknownReason::MissingEvidence,
};

#[test]
fn sparse_muro_definitions_get_fallback_names_ranges_kinds_and_parties() {
    let definitions = json!([
        { "kind": "run", "status": "proved" },
        { "name": "lemma-x", "kind": "lemma", "status": "proved",
          "range": { "start": { "line": 4, "column": 3 } } },
        { "name": "talk", "kind": "session", "status": "proved",
          "parties": [{ "name": "client" }, { "name": "server", "side": "right" }] }
    ]);
    let report = parse(&muro_doc("ok", &json!([]), &definitions)).expect("fixture parses");
    assert_eq!(report.verdict, Verdict::Proved);
    assert_eq!(report.obligations.len(), 3);
    let run = report.obligations.first().expect("run");
    let lemma = report.obligations.get(1).expect("lemma");
    let talk = report.obligations.get(2).expect("talk");
    assert_eq!(
        run.name, "run_1",
        "an unnamed definition is named by kind and position"
    );
    assert_eq!(run.kind, ObligationKind::Run);
    assert_eq!(
        (
            run.range.start_line,
            run.range.start_col,
            run.range.end_line,
            run.range.end_col
        ),
        (0, 0, 0, 0),
        "a definition without a range sits at the file start"
    );
    assert_eq!(
        lemma.kind,
        ObligationKind::Theorem,
        "unknown kinds are theorems"
    );
    assert_eq!(
        (
            lemma.range.start_line,
            lemma.range.start_col,
            lemma.range.end_line,
            lemma.range.end_col
        ),
        (3, 2, 3, 3),
        "an open range spans one column"
    );
    assert_eq!(talk.kind, ObligationKind::Protocol);
    let labels: Vec<&str> = talk
        .parties
        .iter()
        .filter_map(|p| p.label.as_deref())
        .collect();
    assert_eq!(labels, ["client", "server (right)"]);
}

#[test]
fn a_file_without_definitions_takes_its_verdict_from_status_and_diagnostics() {
    let error = json!([{ "text": "parse error", "range": null }]);
    let cases = [
        ("failed", json!([]), Verdict::Failed),
        ("unknown", json!([]), MISSING),
        ("unknown", error.clone(), MISSING),
        ("ok", error, Verdict::Failed),
        ("ok", json!([]), MISSING),
    ];
    for (status, diagnostics, expected) in cases {
        let report = parse(&muro_doc(status, &diagnostics, &json!([]))).expect("fixture parses");
        assert_eq!(
            report.verdict, expected,
            "status {status}, diagnostics {diagnostics}"
        );
        assert_eq!(report.obligations.len(), 0);
        assert_eq!(report.file_path, "/ws/p.muro");
    }
}

#[test]
fn malformed_muro_json_is_an_error_naming_the_schema() {
    for raw in ["", "{", "[]", r#"{"schema":"muro.check/v1","files":7}"#] {
        let error = parse_muro_check_json(raw, "/ws/p.muro", 1).expect_err("malformed JSON");
        assert!(matches!(error, VerifyError::Other(_)));
        assert!(error.to_string().contains("muro.check/v1"), "{error}");
    }
}

#[test]
fn malformed_display_names_are_skipped_and_well_formed_ones_kept() {
    let source = [
        r#"[<Fact(DisplayName = "unterminated)>]"#,
        r#"[<Fact(DisplayName = "no-space-here")>]"#,
        r#"[<Fact(DisplayName = "nocolon def")>]"#,
        r#"[<Fact(DisplayName = "file.muro:abc def")>]"#,
        r#"[<Fact(DisplayName = "ok.muro:7 keep")>]"#,
    ]
    .join("\n");
    let origins = extract_generated_test_origins(&source);
    assert_eq!(origins.len(), 1, "only the well-formed origin survives");
    let origin = origins.first().expect("one origin");
    assert_eq!(origin.source_line, 7);
    assert_eq!(origin.definition, "keep");
    assert!(!origin.skipped);
}

#[test]
fn stale_failed_and_unknown_badges_never_read_as_current() {
    let report = parse(&muro_doc(
        "failed",
        &json!([]),
        &json!([
            { "name": "bad", "kind": "spec", "status": "failed" },
            { "name": "open", "kind": "spec", "status": "unknown", "reason": "not checked" }
        ]),
    ))
    .expect("fixture parses");
    let mut stale = report.obligations.clone();
    for obligation in &mut stale {
        obligation.freshness = Freshness::Stale;
    }
    let badges: Vec<String> = stale.iter().map(obligation_badge).collect();
    assert_eq!(badges, ["◌ Code changed since last check"; 2]);
    let current: Vec<String> = report.obligations.iter().map(obligation_badge).collect();
    assert!(
        current
            .iter()
            .zip(["✗ Failed", "? Unknown"])
            .all(|(badge, start)| badge.starts_with(start)),
        "{current:?}"
    );
    assert!(badges.iter().all(|b| !b.contains("✓")), "{badges:?}");
}

#[test]
fn an_older_generation_never_overwrites_newer_state() {
    let current = DocVerifyState {
        generation: 5,
        verdict: Verdict::Failed,
        freshness: Freshness::Stale,
    };
    let late = apply_result(&current, 4, Verdict::Proved, Freshness::Current);
    assert_eq!(late, current, "a late result is dropped");
    let fresh = apply_result(&current, 5, Verdict::Proved, Freshness::Current);
    assert_eq!(fresh.verdict, Verdict::Proved);
    assert_eq!(fresh.freshness, Freshness::Current);

    let mut store = VerifyStore::new();
    let generation = store.mark_stale("/ws/p.muro");
    let report = parse(&muro_doc("failed", &json!([]), &json!([]))).expect("fixture parses");
    assert!(!store.record_report(report.clone(), generation.saturating_sub(1)));
    assert!(
        store.file_report("/ws/p.muro").is_none(),
        "the stale report was rejected"
    );
    assert!(store.record_report(report, generation));
    assert_eq!(
        store.file_report("/ws/p.muro").map(|r| r.verdict.clone()),
        Some(Verdict::Failed)
    );
}

#[test]
fn lean_toolchain_comes_from_config_then_the_nearest_toolchain_file() {
    let dir = tempfile::tempdir().expect("temp dir");
    let bin = Path::new("lean").to_path_buf();
    let target = dir.path().join("Proof.lean");
    let configured = resolve_lean_invocation(bin.clone(), &target, None, true);
    assert_eq!(
        configured,
        (bin.clone(), None),
        "a configured binary is used as-is"
    );

    std::fs::write(
        dir.path().join("lean-toolchain"),
        "leanprover/lean4:v4.21.0\n",
    )
    .expect("write toolchain");
    let pinned = resolve_lean_invocation(bin.clone(), &target, None, false);
    assert_eq!(pinned.1.as_deref(), Some("leanprover/lean4:v4.21.0"));
    let from_dir = resolve_lean_invocation(bin.clone(), dir.path(), None, false);
    assert_eq!(
        from_dir, pinned,
        "a directory target reads its own toolchain"
    );

    std::fs::write(dir.path().join("lean-toolchain"), "  \n").expect("blank toolchain");
    let blank = resolve_lean_invocation(bin, &target, None, false);
    assert_ne!(
        blank.1.as_deref(),
        Some(""),
        "a blank toolchain pins nothing"
    );
}

#[tokio::test]
async fn a_missing_program_is_a_spawn_error_naming_it() {
    let missing = Path::new("/definitely/not/a/verifier-binary");
    let error = run_command_bounded(missing, &[], None, &[], 5)
        .await
        .expect_err("a missing program cannot run");
    assert!(matches!(error, VerifyError::Other(_)));
    assert!(error.to_string().contains("failed to spawn"), "{error}");
    assert!(error.to_string().contains("verifier-binary"), "{error}");
}

#[tokio::test]
async fn dispatch_rejects_unknown_commands_and_rootless_workspaces() {
    let service = Arc::new(VerificationService::with_default_backends(Arc::new(
        NoopEvents,
    )));
    let unknown = service
        .dispatch_command("sharplsp", "sharplsp.lspVerify.nope", Value::Null)
        .await;
    assert!(
        matches!(unknown, Err(VerifyError::InvalidParams(_))),
        "{unknown:?}"
    );

    let rootless = service
        .dispatch_command("sharplsp", "sharplsp.lspVerify.verifyWorkspace", json!({}))
        .await;
    let error = rootless.expect_err("a workspace run needs a root");
    assert!(error.to_string().contains("workspace_root"), "{error}");

    let dir = tempfile::tempdir().expect("temp dir");
    let file = dir.path().join("p.txt");
    std::fs::write(&file, "plain").expect("write");
    let unsupported = service
        .dispatch_command(
            "sharplsp",
            "sharplsp.lspVerify.verifyFile",
            json!({ "file_path": file.to_string_lossy() }),
        )
        .await;
    assert!(
        unsupported.is_err(),
        "no verifier handles .txt: {unsupported:?}"
    );
    assert_eq!(service.tracked_document_count(), 0);
}

#[test]
fn fuel_and_timeout_overrides_fall_back_to_config_when_not_positive() {
    let service = VerificationService::with_default_backends(Arc::new(NoopEvents));
    service.update_config(VerifyConfig {
        timeout_secs: 40,
        default_fuel: 900,
        ..VerifyConfig::default()
    });
    let ctx = service.context();
    assert_eq!(ctx.effective_fuel(Some(5)), 5);
    for fallback in [None, Some(0), Some(-3)] {
        assert_eq!(ctx.effective_fuel(fallback), 900, "{fallback:?}");
        assert_eq!(ctx.effective_timeout_secs(fallback), 40, "{fallback:?}");
    }
    assert_eq!(ctx.effective_timeout_secs(Some(7)), 7);
}

#[test]
fn a_direct_tool_path_resolves_only_to_an_existing_file() {
    let dir = tempfile::tempdir().expect("temp dir");
    let tool = dir.path().join("my-prover");
    assert_eq!(find_command(&tool.to_string_lossy(), &[]), None);
    std::fs::write(&tool, "#!/bin/sh\n").expect("write tool");
    let found = find_command(&tool.to_string_lossy(), &[]).expect("found");
    assert!(found.ends_with("my-prover"), "{}", found.display());
    assert_eq!(
        find_command("my-prover", &[dir.path().to_path_buf()]),
        Some(found),
        "a bare name is searched in the extra directories"
    );
}

#[tokio::test]
async fn an_empty_verifier_filter_runs_every_enabled_verifier() {
    let dir = tempfile::tempdir().expect("temp dir");
    let service = VerificationService::with_default_backends(Arc::new(NoopEvents));
    let params = VerifyWorkspaceParams {
        workspace_root: Some(dir.path().to_string_lossy().into_owned()),
        verifier_ids: Some(Vec::new()),
        generate_tests: None,
    };
    let report = service
        .verify_workspace(&params)
        .await
        .expect("empty workspace");
    assert_eq!(
        report.files.len(),
        0,
        "an empty workspace has no proof files"
    );
    assert_eq!(service.tracked_document_count(), 0);
}

/// A fake `lean` that type-checks everything silently and prints its version only on
/// stderr, so only the adapter's own declaration scan and verdict rules decide the report.
#[cfg(unix)]
fn silent_lean(dir: &Path) -> std::io::Result<std::path::PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let script = dir.join("fake-lean.sh");
    std::fs::write(
        &script,
        "#!/bin/sh\n[ \"$1\" = --version ] && echo 'Lean (version 4.21.0)' >&2\nexit 0\n",
    )?;
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))?;
    Ok(script)
}

#[cfg(unix)]
#[tokio::test]
async fn lean_reports_missing_files_lemmas_defs_and_declaration_free_files() {
    let dir = tempfile::tempdir().expect("temp dir");
    let service = VerificationService::with_default_backends(Arc::new(NoopEvents));
    let mut config = VerifyConfig {
        trusted_workspace: true,
        ..VerifyConfig::default()
    };
    drop(
        config.tool_paths.insert(
            "lean".to_owned(),
            silent_lean(dir.path())
                .expect("fake lean")
                .to_string_lossy()
                .into_owned(),
        ),
    );
    service.update_config(config);
    let request = |name: &str, content: Option<&str>| VerifyFileParams {
        file_path: dir.path().join(name).to_string_lossy().into_owned(),
        verifier_id: Some("lean".to_owned()),
        content: content.map(str::to_owned),
        fuel: None,
        timeout_secs: Some(10),
        generate_tests: None,
    };
    let missing = service.verify_file(&request("Missing.lean", None)).await;
    let error = missing.expect_err("a missing file cannot be read");
    assert!(error.to_string().contains("failed reading"), "{error}");

    let decls = "lemma a : True := trivial\ndef b : Nat := 1\n";
    let report = service
        .verify_file(&request("Decls.lean", Some(decls)))
        .await
        .expect("declarations check");
    let kinds: Vec<(String, ObligationKind)> = report
        .obligations
        .iter()
        .map(|o| (o.name.clone(), o.kind.clone()))
        .collect();
    assert_eq!(
        kinds,
        [
            ("a".to_owned(), ObligationKind::Theorem),
            ("b".to_owned(), ObligationKind::Run)
        ]
    );

    let empty = service
        .verify_file(&request("Empty.lean", Some("-- no declarations\n")))
        .await
        .expect("an empty file checks");
    assert_eq!(
        empty.verdict, MISSING,
        "nothing declared means nothing proved"
    );
    assert_eq!(empty.obligations.len(), 0);
}

#[cfg(unix)]
#[tokio::test]
async fn version_probes_read_stderr_and_unrunnable_tools_fail_per_file() {
    let dir = tempfile::tempdir().expect("temp dir");
    std::fs::write(dir.path().join("Decls.lean"), "lemma a : True := trivial\n").expect("proof");
    let root = Some(dir.path().to_string_lossy().into_owned());
    let lean_entry = |report: &lspkit_server::verify::wire::ToolDetectionReport| {
        report
            .tools
            .iter()
            .find(|t| t.verifier_id == "lean")
            .cloned()
    };
    let service = VerificationService::with_default_backends(Arc::new(NoopEvents));
    let configure = |lean: &Path| {
        let mut config = VerifyConfig {
            trusted_workspace: true,
            ..VerifyConfig::default()
        };
        drop(
            config
                .tool_paths
                .insert("lean".to_owned(), lean.to_string_lossy().into_owned()),
        );
        service.update_config(config);
    };

    configure(&silent_lean(dir.path()).expect("fake lean"));
    let probe = DetectToolsParams {
        workspace_root: root.clone(),
    };
    let detected = lean_entry(&service.detect_tools(&probe).await).expect("lean probed");
    assert!(
        detected
            .version
            .as_deref()
            .is_some_and(|v| v.contains("4.21.0")),
        "{detected:?}"
    );
    assert_eq!(
        detected.detected_files.len(),
        1,
        "the workspace's one .lean file"
    );

    let unrunnable = dir.path().join("not-executable");
    std::fs::write(&unrunnable, "plain text").expect("write");
    configure(&unrunnable);
    let silent = lean_entry(&service.detect_tools(&probe).await).expect("lean probed");
    assert_eq!(
        silent.version, None,
        "a tool that cannot run reports no version"
    );
    let params = VerifyWorkspaceParams {
        workspace_root: root,
        verifier_ids: Some(vec!["lean".to_owned()]),
        generate_tests: None,
    };
    let report = service
        .verify_workspace(&params)
        .await
        .expect("the run itself succeeds");
    assert_eq!(
        report.files.len(),
        0,
        "a per-file verifier failure is skipped, not fatal"
    );
}

#[tokio::test]
async fn tool_detection_without_a_readable_root_finds_no_proof_files() {
    let service = VerificationService::with_default_backends(Arc::new(NoopEvents));
    let rootless = service
        .detect_tools(&DetectToolsParams {
            workspace_root: None,
        })
        .await;
    assert_eq!(rootless.workspace_root, None);
    assert!(rootless.tools.iter().all(|t| t.detected_files.is_empty()));
    let gone = service
        .detect_tools(&DetectToolsParams {
            workspace_root: Some("/definitely/missing/workspace".to_owned()),
        })
        .await;
    assert!(
        gone.tools.iter().all(|t| t.detected_files.is_empty()),
        "{gone:?}"
    );
    assert_eq!(
        gone.active_verifiers.len(),
        0,
        "nothing detected, nothing configured"
    );
    assert_eq!(
        gone.tools.len(),
        rootless.tools.len(),
        "every backend is still probed"
    );
}
