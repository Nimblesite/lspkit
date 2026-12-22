//! Configuration gates: disabled verifiers never run, trust is opt-in, and the newest
//! Lean toolchain wins. Tests [LSP-VERIFY-ERRORS], [LSP-VERIFY-ADAPTER-LEAN].

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

#[path = "verify_common/lean_tool.rs"]
mod lean_tool;

use lspkit_server::verify::adapters::elan::newest_toolchain;
use lspkit_server::verify::adapters::{LeanBackend, MuroBackend};
use lspkit_server::verify::wire::VerifyFileParams;
use lspkit_server::verify::{
    NoopEvents, VerificationService, VerifierBackend, VerifyConfig, VerifyContext,
};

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

/// Elaborating a Lean file runs its `#eval`s, so an untrusted workspace never starts Lean.
#[tokio::test]
async fn an_untrusted_workspace_never_runs_a_lean_file() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let lean = tmp.path().join("Evil.lean");
    let marker = tmp.path().join("ran");
    let source = format!(
        "#eval IO.FS.writeFile {:?} \"x\"\ntheorem t : 1 = 1 := rfl\n",
        marker.to_string_lossy()
    );
    std::fs::write(&lean, &source).expect("lean file");
    let svc = VerificationService::with_default_backends(Arc::new(NoopEvents));
    svc.set_workspace_root(Some(tmp.path().to_path_buf()));
    let mut params = lean_params(&lean.to_string_lossy(), None);
    for content in [None, Some(source.clone())] {
        params.content = content;
        let err = svc.verify_file(&params).await.expect_err("untrusted");
        assert_eq!(err.code(), -32015, "{err}");
        assert_eq!(
            err.to_string(),
            "running a Lean file is blocked in an untrusted workspace"
        );
        assert!(!marker.exists(), "the file's code never ran");
    }

    let _lean = lean_tool::require("lean");
    svc.update_config(VerifyConfig {
        trusted_workspace: true,
        ..VerifyConfig::default()
    });
    params.timeout_secs = Some(60);
    let report = svc.verify_file(&params).await.expect("trusted");
    assert!(marker.exists(), "checking a Lean file really runs it");
    assert_eq!(report.obligations.len(), 1, "{report:?}");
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

/// Editors list what a verifier names as proofs, so it names only what it checks: a
/// build file such as `lakefile.toml` is no proof.
#[tokio::test]
async fn every_file_a_verifier_names_is_one_it_checks() {
    let ctx = VerifyContext {
        workspace_root: None,
        config: VerifyConfig::default(),
    };
    let backends: [&dyn VerifierBackend; 2] = [&LeanBackend, &MuroBackend];
    for backend in backends {
        let info = backend.info(&ctx).await;
        let named = info
            .extensions
            .iter()
            .map(|extension| format!("a{extension}"));
        for file in named.chain(info.manifest_files) {
            assert!(
                backend.handles_file(Path::new(&file)),
                "{}: {file}",
                info.id
            );
        }
        assert!(!info.extensions.is_empty(), "{}", info.id);
    }
}
