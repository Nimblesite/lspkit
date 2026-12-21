//! End-to-end and contract tests for `lsp-verify` ([LSP-VERIFY-TESTING], [LSP-VERIFY-LIFETIMES]).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};

use lsp_verify::adapters::lean::build_lean_report;
use lsp_verify::adapters::muro::{
    MURO_INSTALL_HINT, MURO_PINNED_VERSION, extract_generated_test_origins, parse_muro_check_json,
};
use lsp_verify::lsp::{file_code_actions, file_code_lenses, obligation_badge, unknown_badge};
use lsp_verify::paths;
use lsp_verify::process::run_command_bounded;
use lsp_verify::state::{DocVerifyState, apply_result, mark_stale_on_edit};
use lsp_verify::wire::{
    CodeBridgeLink, DetectToolsParams, Freshness, GenerateTestsParams, ObligationKind, SourceRange,
    TargetLanguage, UnknownReason, Verdict, VerificationObligation, VerificationWorkspaceReport,
    VerifyFileParams, VerifyWorkspaceParams,
};
use lsp_verify::{NoopEvents, VerificationService, VerifyConfig, VerifyError, VerifyEvents};
use serde_json::{Value, json};

/// Recording event sink used to assert live state pushes.
#[derive(Debug, Default)]
struct RecordingEvents {
    /// Captured workspace reports in emission order.
    reports: Mutex<Vec<VerificationWorkspaceReport>>,
}

impl VerifyEvents for RecordingEvents {
    fn on_state_changed(&self, report: &VerificationWorkspaceReport) {
        if let Ok(mut guard) = self.reports.lock() {
            guard.push(report.clone());
        }
    }
}

/// Build one `muro.check/v1` definition JSON object concisely.
fn muro_def(
    name: &str,
    kind: &str,
    status: &str,
    line: i64,
    reason: Option<&str>,
    messages: &Value,
    parties: &Value,
) -> Value {
    json!({
        "name": name,
        "kind": kind,
        "status": status,
        "range": {"start": {"line": line, "column": 1}, "end": {"line": line + 1, "column": 1}},
        "messages": messages,
        "reason": reason,
        "parties": parties
    })
}

/// Construct a [`VerifyFileParams`] for a path and optional verifier/content.
fn file_req(path: &Path, verifier_id: Option<&str>, content: Option<&str>) -> VerifyFileParams {
    VerifyFileParams {
        file_path: path.to_string_lossy().into_owned(),
        verifier_id: verifier_id.map(str::to_owned),
        content: content.map(str::to_owned),
        fuel: None,
        timeout_secs: Some(30),
        generate_tests: None,
    }
}

/// Build a service configured with a custom Muro binary path and trust flag.
fn service_with_muro_path(muro_path: &str, trusted: bool) -> Arc<VerificationService> {
    let svc = Arc::new(VerificationService::with_default_backends(Arc::new(
        NoopEvents,
    )));
    let mut tool_paths = BTreeMap::new();
    drop(tool_paths.insert("muro".to_owned(), muro_path.to_owned()));
    svc.update_config(VerifyConfig {
        tool_paths,
        trusted_workspace: trusted,
        ..VerifyConfig::default()
    });
    svc
}

/// Write a tiny executable shell script mimicking `muro` v0.28.23 CLI on POSIX.
#[cfg(unix)]
fn write_muro_cli_fixture(dir: &Path) -> Result<PathBuf, std::io::Error> {
    use std::os::unix::fs::PermissionsExt;

    let script_path = dir.join("fake-muro.sh");
    let script = r#"#!/bin/sh
if [ "$1" = "--version" ]; then
  echo "Muro v0.28.23"
  exit 0
fi
if [ "$1" = "check" ]; then
  printf '%s\n' '{"schema":"muro.check/v1","version":"0.28.23","files":[{"path":"spec.muro","version":"0.28.23","status":"proved","diagnostics":[],"definitions":[{"name":"ok","kind":"evidence","status":"proved","range":{"start":{"line":1,"column":1},"end":{"line":2,"column":1}},"messages":[],"reason":null,"parties":null}]}]}'
  exit 0
fi
if [ "$1" = "emit" ]; then
  case "$*" in
    *"fsharp-test"*)
      printf 'module specTests\n[<Fact(DisplayName = "spec.muro:1 ok")>]\nlet ok () = ()\n'
      exit 0
      ;;
    *"csharp-test"*)
      printf '[Xunit.Fact(DisplayName = "spec.muro:1 ok")]\npublic void ok() {}\n'
      exit 0
      ;;
    *"lean"*)
      printf 'theorem ok : True := trivial\n'
      exit 0
      ;;
  esac
fi
echo "unknown muro command" >&2
exit 1
"#;
    std::fs::write(&script_path, script)?;
    let mut perms = std::fs::metadata(&script_path)?.permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(&script_path, perms)?;
    Ok(script_path)
}

#[test]
fn muro_check_json_parses_all_outcomes_and_parties() {
    let doc = json!({
        "schema": "muro.check/v1",
        "version": MURO_PINNED_VERSION,
        "files": [{
            "path": "protocol.muro",
            "version": MURO_PINNED_VERSION,
            "status": "failed",
            "diagnostics": [{"text": "prelude check note", "range": {"start": {"line": 1, "column": 1}, "end": null}, "path": "prelude"}],
            "definitions": [
                muro_def("ok_proof", "evidence", "proved", 2, None, &json!([]), &Value::Null),
                muro_def("hole_proof", "evidence", "unknown", 6, Some("unsolved hole"), &json!([{"severity": "error", "text": "unsolved hole", "range": {"start": {"line": 7, "column": 5}, "end": {"line": 7, "column": 6}}}]), &Value::Null),
                muro_def("fuel_proof", "evidence", "unknown", 9, Some("out of fuel"), &json!([{"severity": "error", "text": "out of fuel after 2000", "range": null}]), &Value::Null),
                muro_def("assumed_ax", "axiom", "unknown", 12, Some("axiom"), &json!([{"severity": "info", "text": "dep: depends on A.ax", "range": null}]), &Value::Null),
                muro_def("skipped_def", "spec", "unknown", 14, Some("not checked"), &json!([]), &Value::Null),
                muro_def("wire_meet", "meet", "failed", 16, None, &json!([{"severity": "error", "text": "meeting diverged", "range": {"start": {"line": 16, "column": 1}, "end": null}}]), &json!([
                    {"name": "client", "side": "left", "range": {"start": {"line": 20, "column": 1}, "end": {"line": 23, "column": 1}}},
                    {"name": "server", "side": "right", "range": {"start": {"line": 25, "column": 1}, "end": {"line": 28, "column": 1}}}
                ]))
            ]
        }]
    });
    let report = parse_muro_check_json(&doc.to_string(), "/ws/protocol.muro", 42)
        .expect("valid muro.check/v1 fixture must parse");
    assert_eq!(report.verdict, Verdict::Failed);
    assert_eq!(report.obligations.len(), 6);
    assert_eq!(
        report.obligations.first().expect("ok").verdict,
        Verdict::Proved
    );
    assert_eq!(
        report.obligations.get(1).expect("hole").verdict,
        Verdict::Unknown {
            reason: UnknownReason::Hole
        }
    );
    assert_eq!(
        report.obligations.get(2).expect("fuel").verdict,
        Verdict::Unknown {
            reason: UnknownReason::OutOfFuel
        }
    );
    assert_eq!(
        report.obligations.get(3).expect("ax").verdict,
        Verdict::Unknown {
            reason: UnknownReason::AxiomDependency
        }
    );
    assert_eq!(
        report.obligations.get(4).expect("not checked").verdict,
        Verdict::Unknown {
            reason: UnknownReason::MissingEvidence
        }
    );
    assert_eq!(report.obligations.get(5).expect("meet").parties.len(), 2);
    assert_eq!(file_code_lenses("sharplsp", &report).len(), 6);
    assert_eq!(file_code_actions("sharplsp", &report, true).len(), 2);
    assert_eq!(file_code_actions("sharplsp", &report, false).len(), 1);

    // Reject unknown schema and handle empty files list cleanly
    assert!(parse_muro_check_json(r#"{"schema":"bad/v9","files":[]}"#, "/ws/x.muro", 1).is_err());
    let empty = parse_muro_check_json(r#"{"schema":"muro.check/v1","files":[]}"#, "/ws/x.muro", 1)
        .expect("empty files list");
    assert_eq!(
        empty.verdict,
        Verdict::Unknown {
            reason: UnknownReason::MissingEvidence
        }
    );
}

#[test]
fn muro_generated_fsharp_and_csharp_test_origins_parse_cleanly() {
    let fsharp_src = "// rounding.muro:9 round-ok\n[<Fact(DisplayName = \"rounding.muro:9 round-ok\")>]\nlet round_ok () = ()\n[<Fact(DisplayName = \"rounding.muro:42 keep-eq\", Skip = \"stream\")>]\nlet keep_eq () = ()\n";
    let fs_origins = extract_generated_test_origins(fsharp_src);
    assert_eq!(fs_origins.len(), 2);
    assert_eq!(fs_origins.first().expect("first").source_line, 9);
    assert!(fs_origins.get(1).expect("second").skipped);

    let csharp_src =
        "[Xunit.Fact(DisplayName = \"clamp.muro:14 clamp-upper\")]\npublic void clamp_upper() {}\n";
    let cs_origins = extract_generated_test_origins(csharp_src);
    assert_eq!(cs_origins.len(), 1);
    assert_eq!(cs_origins.first().expect("first").definition, "clamp-upper");
}

#[test]
fn badges_error_codes_lean_report_and_path_scanner_cover_all_variants() {
    let codes = [
        (VerifyError::Other("x".to_owned()), -32010),
        (VerifyError::VerifierNotFound("x".to_owned()), -32011),
        (
            VerifyError::ToolMissing {
                verifier: "muro".to_owned(),
                binary: "muro".to_owned(),
                install_hint: MURO_INSTALL_HINT.to_owned(),
            },
            -32012,
        ),
        (
            VerifyError::CapabilityUnsupported {
                verifier: "lean".to_owned(),
                capability: "code_generation".to_owned(),
            },
            -32013,
        ),
        (VerifyError::Timeout { timeout_secs: 5 }, -32014),
        (VerifyError::UntrustedWorkspace("muro".to_owned()), -32015),
        (VerifyError::InvalidParams("bad".to_owned()), -32602),
        (VerifyError::Cancelled, -32800),
    ];
    for (err, expected) in codes {
        assert_eq!(err.code(), expected);
    }

    for reason in [
        UnknownReason::OutOfFuel,
        UnknownReason::Timeout,
        UnknownReason::Hole,
        UnknownReason::AxiomDependency,
        UnknownReason::MissingEvidence,
        UnknownReason::Unsupported,
        UnknownReason::ToolError,
    ] {
        assert!(unknown_badge(&reason).contains("Unknown"));
    }
}

#[test]
fn obligation_badges_lean_fallback_and_path_scanner_behave_cleanly() {
    let base_obl = VerificationObligation {
        id: "id".to_owned(),
        name: "thm".to_owned(),
        verifier_id: "lean".to_owned(),
        kind: ObligationKind::Theorem,
        verdict: Verdict::Proved,
        freshness: Freshness::Running,
        file_path: "/ws/a.lean".to_owned(),
        range: SourceRange {
            start_line: 0,
            start_col: 0,
            end_line: 0,
            end_col: 1,
        },
        detail: None,
        reason: None,
        doc: None,
        axioms: Vec::new(),
        duration_ms: None,
        fuel_used: None,
        has_hole: false,
        parties: Vec::new(),
        bridge: Some(CodeBridgeLink {
            source_file: "/ws/A.fs".to_owned(),
            source_range: SourceRange {
                start_line: 0,
                start_col: 0,
                end_line: 1,
                end_col: 0,
            },
            symbol_name: "A.f".to_owned(),
            source_language: TargetLanguage::FSharp,
            proof_file: "/ws/a.lean".to_owned(),
            proof_range: SourceRange {
                start_line: 0,
                start_col: 0,
                end_line: 1,
                end_col: 0,
            },
            theorem_name: "thm".to_owned(),
            drifted: true,
            drift_reason: Some("shifted".to_owned()),
            revision_matches: true,
        }),
    };
    assert!(obligation_badge(&base_obl).contains("Checking"));
    let mut stale_obl = base_obl.clone();
    stale_obl.freshness = Freshness::Stale;
    assert!(obligation_badge(&stale_obl).contains("Stale"));
    let mut drifted_obl = base_obl;
    drifted_obl.freshness = Freshness::Current;
    assert!(obligation_badge(&drifted_obl).contains("bridge drifted"));

    // Lean stderr fallback when exit fails without JSON lines
    let err_report = build_lean_report("/ws/err.lean", "", "", "fatal lean crash", false, 5);
    assert_eq!(err_report.verdict, Verdict::Failed);
    assert_eq!(err_report.diagnostics.len(), 1);

    // Workspace scanner skips ignored directories
    let tmp = tempfile::tempdir().expect("tempdir");
    std::fs::create_dir_all(tmp.path().join("src")).expect("mkdir src");
    std::fs::create_dir_all(tmp.path().join("target")).expect("mkdir target");
    std::fs::write(tmp.path().join("src/A.muro"), "spec a : Nat := 1\n").expect("write muro");
    std::fs::write(
        tmp.path().join("target/Ignored.muro"),
        "spec b : Nat := 2\n",
    )
    .expect("write ignored");
    let scanned = paths::scan_workspace_files(tmp.path(), |p| {
        paths::dotted_extension_lower(p).as_deref() == Some(".muro")
    });
    assert_eq!(scanned.len(), 1);
    assert_eq!(
        paths::file_name_lower(Path::new("/a/Test.MURO")).as_deref(),
        Some("test.muro")
    );
}

#[tokio::test]
async fn real_lean4_e2e_verifies_proved_sorry_axiom_failed_and_stale_retirement() {
    let extra = paths::default_tool_dirs();
    if paths::find_command("lean", &extra).is_none() {
        return;
    }

    let tmp = tempfile::tempdir().expect("tempdir");
    let lean_file = tmp.path().join("VerifyDemo.lean");
    let events = Arc::new(RecordingEvents::default());
    let cloned = Arc::clone(&events);
    let sink: Arc<dyn VerifyEvents> = cloned;
    let svc = VerificationService::with_default_backends(sink);
    svc.set_workspace_root(Some(tmp.path().to_path_buf()));

    let cases = [
        ("theorem ok_add : 1 + 1 = 2 := rfl\n", Verdict::Proved),
        (
            "theorem unfinished : 1 + 1 = 2 := by sorry\n",
            Verdict::Unknown {
                reason: UnknownReason::Hole,
            },
        ),
        (
            "axiom magic : False\n",
            Verdict::Unknown {
                reason: UnknownReason::AxiomDependency,
            },
        ),
        ("theorem bad : 1 + 1 = 3 := rfl\n", Verdict::Failed),
    ];

    for (idx, (source, expected)) in cases.iter().enumerate() {
        std::fs::write(&lean_file, source).expect("write lean fixture");
        let report = svc
            .verify_file(&file_req(&lean_file, Some("lean"), None))
            .await
            .expect("real lean verify");
        assert_eq!(
            &report.verdict, expected,
            "case {idx} diagnostics: {:?}",
            report.diagnostics
        );
        assert_eq!(report.freshness, Freshness::Current);
        if idx == 0 {
            assert_eq!(svc.workspace_report().proved_count, 1);
            let next_gen = svc.on_document_changed(&lean_file);
            assert!(next_gen >= 1);
            assert_eq!(svc.workspace_report().proved_count, 0);
            assert_eq!(svc.workspace_report().stale_count, 1);
        }
    }

    // Unsaved buffer content check via CheckTarget::Scratch
    let scratch_report = svc
        .verify_file(&file_req(
            &lean_file,
            Some("lean"),
            Some("theorem unsaved_ok : 2 + 2 = 4 := rfl\n"),
        ))
        .await
        .expect("unsaved lean verify");
    assert_eq!(scratch_report.verdict, Verdict::Proved);

    // Lean does not support code_generation (-32013)
    let unsupported = svc
        .generate_tests(&GenerateTestsParams {
            file_path: lean_file.to_string_lossy().into_owned(),
            target_language: TargetLanguage::FSharp,
            impl_module: None,
            output_path: None,
            verifier_id: Some("lean".to_owned()),
        })
        .await
        .expect_err("lean generate_tests must report CAPABILITY_UNSUPPORTED");
    assert_eq!(unsupported.code(), -32013);

    svc.forget_document(&lean_file);
    assert_eq!(svc.tracked_document_count(), 0);
}

#[cfg(unix)]
#[tokio::test]
async fn muro_cli_verify_workspace_generate_tests_and_timeout_containment() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let muro_bin = write_muro_cli_fixture(tmp.path()).expect("write fake muro");
    let spec_file = tmp.path().join("spec.muro");
    std::fs::write(&spec_file, "evidence ok : { 1 ≡ 1 : Nat } := refl\n").expect("write spec");

    let svc = service_with_muro_path(&muro_bin.to_string_lossy(), true);
    svc.set_workspace_root(Some(tmp.path().to_path_buf()));

    let detected = svc
        .dispatch_command("sharplsp", "sharplsp.lspVerify.detectTools", Value::Null)
        .await
        .expect("detectTools dispatch");
    assert!(detected.get("active_verifiers").is_some());

    let ws = svc
        .dispatch_command(
            "sharplsp",
            "sharplsp.lspVerify.verifyWorkspace",
            serde_json::to_value(VerifyWorkspaceParams {
                workspace_root: Some(tmp.path().to_string_lossy().into_owned()),
                verifier_ids: Some(vec!["muro".to_owned()]),
                generate_tests: None,
            })
            .expect("serialize"),
        )
        .await
        .expect("verifyWorkspace dispatch");
    let parsed_ws: VerificationWorkspaceReport =
        serde_json::from_value(ws).expect("deserialize workspace report");
    assert_eq!(parsed_ws.verdict, Verdict::Proved);
    assert_eq!(parsed_ws.proved_count, 1);

    for lang in [
        TargetLanguage::FSharp,
        TargetLanguage::CSharp,
        TargetLanguage::Proof,
    ] {
        let emitted = svc
            .dispatch_command(
                "sharplsp",
                "sharplsp.lspVerify.generateTests",
                serde_json::to_value(GenerateTestsParams {
                    file_path: spec_file.to_string_lossy().into_owned(),
                    target_language: lang,
                    impl_module: Some("Ledger.Clamp".to_owned()),
                    output_path: None,
                    verifier_id: Some("muro".to_owned()),
                })
                .expect("serialize"),
            )
            .await
            .expect("generateTests dispatch");
        assert!(emitted.get("artifacts").is_some());
    }

    // Bounded timeout kills long-running child process and returns -32014
    let timeout_err = run_command_bounded(
        Path::new("/bin/sh"),
        &["-c".to_owned(), "sleep 5".to_owned()],
        None,
        &[],
        1,
    )
    .await
    .expect_err("sleep 5 must exceed 1s timeout");
    assert_eq!(timeout_err.code(), -32014);
}

#[tokio::test]
async fn dispatch_untrusted_workspace_tool_missing_and_lifecycle_eviction() {
    let svc = service_with_muro_path("/tmp/fake-muro", false);
    let weak: Weak<VerificationService> = Arc::downgrade(&svc);

    let caps = svc
        .dispatch_command("sharplsp", "sharplsp.lspVerify.capabilities", json!({}))
        .await
        .expect("capabilities dispatch");
    assert_eq!(
        caps.get("verifiers")
            .and_then(Value::as_array)
            .map(Vec::len),
        Some(2)
    );

    let untrusted = svc
        .verify_file(&file_req(Path::new("/ws/spec.muro"), Some("muro"), None))
        .await
        .expect_err("untrusted custom path blocked");
    assert_eq!(untrusted.code(), -32015);

    let missing_svc = service_with_muro_path("/nonexistent/muro-bin", true);
    let missing = missing_svc
        .verify_file(&file_req(Path::new("/ws/spec.muro"), Some("muro"), None))
        .await
        .expect_err("missing binary returns TOOL_MISSING");
    assert_eq!(missing.code(), -32012);
    assert!(missing.to_string().contains(MURO_INSTALL_HINT));

    let bad_cmd = svc
        .dispatch_command("sharplsp", "sharplsp.lspVerify.nope", json!({}))
        .await
        .expect_err("unknown command");
    assert_eq!(bad_cmd.code(), -32602);

    let empty_dir = tempfile::tempdir().expect("empty dir");
    let detected = svc
        .detect_tools(&DetectToolsParams {
            workspace_root: Some(empty_dir.path().to_string_lossy().into_owned()),
        })
        .await;
    assert_eq!(detected.active_verifiers.len(), 0);

    let cur = DocVerifyState {
        generation: 5,
        verdict: Verdict::Proved,
        freshness: Freshness::Current,
    };
    assert_eq!(
        apply_result(&cur, 4, Verdict::Failed, Freshness::Current),
        cur
    );
    assert_eq!(mark_stale_on_edit(&cur, 6).freshness, Freshness::Stale);

    let _ = svc.on_document_changed(Path::new("/ws/a.lean"));
    assert_eq!(svc.tracked_document_count(), 1);
    svc.clear();
    assert_eq!(svc.tracked_document_count(), 0);
    drop(svc);
    assert_eq!(weak.strong_count(), 0);
}
