//! One bounded proof-file walk, off the async runtime, skipping build and environment
//! folders. Tests [LSP-VERIFY-LIFETIMES], [LSP-VERIFY-PATHS].
#![expect(
    clippy::expect_used,
    reason = "tests fail loudly on fixture setup errors"
)]

use std::path::Path;
use std::sync::Arc;

use lspkit_server::verify::paths::{SKIP_DIRS, scan_workspace_files};
use lspkit_server::verify::wire::DetectToolsParams;
use lspkit_server::verify::{NoopEvents, VerificationService};

fn write(root: &Path, rel: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    std::fs::write(path, "-- proof\n").expect("write");
}

fn names(files: &[String]) -> Vec<String> {
    let mut names: Vec<String> = files
        .iter()
        .filter_map(|f| Path::new(f).file_name()?.to_str().map(str::to_owned))
        .collect();
    names.sort();
    names
}

#[test]
fn build_dependency_and_environment_folders_are_skipped() {
    let tmp = tempfile::tempdir().expect("tempdir");
    write(tmp.path(), "src/Kept.muro");
    write(tmp.path(), "src/deep/Nested.muro");
    for dir in SKIP_DIRS {
        write(tmp.path(), &format!("{dir}/Skipped.muro"));
        write(
            tmp.path(),
            &format!("src/{}/Skipped.muro", dir.to_uppercase()),
        );
    }
    let found = scan_workspace_files(tmp.path(), |p| p.extension().is_some_and(|e| e == "muro"));
    assert_eq!(names(&found), ["Kept.muro", "Nested.muro"]);
    assert!(SKIP_DIRS.contains(&"vendor") && SKIP_DIRS.contains(&".venv"));
    assert!(SKIP_DIRS.contains(&"build"));
}

#[tokio::test(flavor = "current_thread")]
async fn detect_tools_splits_one_scan_between_backends() {
    let tmp = tempfile::tempdir().expect("tempdir");
    write(tmp.path(), "proofs/A.lean");
    write(tmp.path(), "proofs/B.lean");
    write(tmp.path(), "books/Ledger.muro");
    write(tmp.path(), "vendor/Ignored.lean");
    let svc = VerificationService::with_default_backends(Arc::new(NoopEvents));
    let report = svc
        .detect_tools(&DetectToolsParams {
            workspace_root: Some(tmp.path().to_string_lossy().into_owned()),
        })
        .await;
    let files_of = |id: &str| {
        report
            .tools
            .iter()
            .find(|t| t.verifier_id == id)
            .map(|t| names(&t.detected_files))
    };
    assert_eq!(
        files_of("lean"),
        Some(vec!["A.lean".to_owned(), "B.lean".to_owned()])
    );
    assert_eq!(files_of("muro"), Some(vec!["Ledger.muro".to_owned()]));
    assert!(report.active_verifiers.contains(&"lean".to_owned()));
    assert!(report.active_verifiers.contains(&"muro".to_owned()));
}
