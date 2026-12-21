//! Configuration gates: disabled verifiers never run, trust is opt-in, and the newest
//! Lean toolchain wins. Tests [LSP-VERIFY-ERRORS], [LSP-VERIFY-ADAPTER-LEAN].

use std::collections::BTreeMap;
use std::sync::Arc;

use lspkit_server::verify::adapters::elan::newest_toolchain;
use lspkit_server::verify::wire::VerifyFileParams;
use lspkit_server::verify::{NoopEvents, VerificationService, VerifyConfig, VerifyContext};

fn lean_params(path: &str, verifier_id: Option<&str>) -> VerifyFileParams {
    VerifyFileParams {
        file_path: path.to_owned(),
        verifier_id: verifier_id.map(str::to_owned),
        content: Some("theorem t : 1 = 1 := rfl\n".to_owned()),
        fuel: None,
        timeout_secs: Some(5),
        generate_tests: None,
    }
}

#[tokio::test]
async fn disabled_verifiers_never_run() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let lean = tmp.path().join("A.lean");
    std::fs::write(&lean, "theorem t : 1 = 1 := rfl\n").expect("lean file");
    let svc = VerificationService::with_default_backends(Arc::new(NoopEvents));
    svc.set_workspace_root(Some(tmp.path().to_path_buf()));
    svc.update_config(VerifyConfig {
        verifiers: vec!["muro".to_owned()],
        ..VerifyConfig::default()
    });
    let path = lean.to_string_lossy();
    for id in [None, Some("lean")] {
        let err = svc
            .verify_file(&lean_params(&path, id))
            .await
            .expect_err("lean is disabled");
        assert_eq!(err.code(), -32011, "{id:?}: {err}");
    }
    assert_eq!(svc.tracked_document_count(), 0, "nothing ran");
    let caps = svc.capabilities().await;
    assert!(
        caps.verifiers.iter().any(|v| v.id == "lean"),
        "capabilities still list every registered verifier"
    );
}

#[test]
fn custom_tool_paths_need_explicit_trust() {
    assert!(!VerifyConfig::default().trusted_workspace);
    let mut tool_paths = BTreeMap::new();
    drop(tool_paths.insert("lean".to_owned(), "/opt/lean/bin/lean".to_owned()));
    let ctx = VerifyContext {
        workspace_root: None,
        config: VerifyConfig {
            tool_paths,
            ..VerifyConfig::default()
        },
    };
    let err = ctx
        .resolve_tool("lean", "lean", "lean", "install lean")
        .expect_err("untrusted by default");
    assert_eq!(err.code(), -32015);
    assert_eq!(
        err.to_string(),
        "custom verifier path for 'lean' is blocked in an untrusted workspace"
    );
}

#[test]
fn newest_lean_toolchain_compares_versions_numerically() {
    let installed = [
        "leanprover--lean4---v4.9.0",
        "leanprover--lean4---v4.19.0",
        "leanprover--lean4-nightly---nightly-2025-12-01",
        "leanprover--lean4---v4.19.0-rc1",
    ];
    assert_eq!(
        newest_toolchain(installed.iter().copied()),
        Some("leanprover--lean4---v4.19.0-rc1")
    );
    assert_eq!(
        newest_toolchain(installed.iter().copied().take(2)),
        Some("leanprover--lean4---v4.19.0")
    );
    assert_eq!(
        newest_toolchain(["leanprover--lean4-nightly---nightly-2025-12-01"].into_iter()),
        Some("leanprover--lean4-nightly---nightly-2025-12-01"),
        "a nightly is used when nothing stable is installed"
    );
    assert_eq!(newest_toolchain(std::iter::empty()), None);
}
