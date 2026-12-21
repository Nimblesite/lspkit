//! `generateTests` writes only inside a trusted workspace and never over a hand-written
//! file. Tests [LSP-VERIFY-EMIT-CONFINEMENT].
#![expect(
    clippy::expect_used,
    reason = "tests fail loudly on fixture setup errors"
)]

use std::path::{Path, PathBuf};

use lspkit_server::verify::adapters::emit_destination::emit_destination;
use lspkit_server::verify::{VerifyConfig, VerifyContext};

const MARKER: &str = "MURO_BOOK";

struct Workspace {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    book: PathBuf,
}

fn workspace() -> Workspace {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = std::fs::canonicalize(tmp.path())
        .expect("canonical root")
        .join("ws");
    std::fs::create_dir_all(root.join("specs")).expect("specs folder");
    let book = root.join("specs").join("Ledger.muro");
    std::fs::write(&book, "evidence ok : { 1 ≡ 1 : Nat } := refl\n").expect("book");
    Workspace {
        _tmp: tmp,
        root,
        book,
    }
}

fn ctx(root: Option<&Path>, trusted: bool) -> VerifyContext {
    VerifyContext {
        workspace_root: root.map(Path::to_path_buf),
        config: VerifyConfig {
            trusted_workspace: trusted,
            ..VerifyConfig::default()
        },
    }
}

fn dest(ws: &Workspace, out: Option<&str>, root: Option<&Path>) -> Result<PathBuf, i64> {
    emit_destination(&ws.book, out, "Tests.fs", MARKER, &ctx(root, true)).map_err(|e| e.code())
}

#[test]
fn default_and_in_workspace_destinations_are_allowed() {
    let ws = workspace();
    let root = Some(ws.root.as_path());
    assert_eq!(
        dest(&ws, None, root),
        Ok(ws.root.join("specs").join("LedgerTests.fs"))
    );
    assert_eq!(
        dest(&ws, Some("  "), root),
        Ok(ws.root.join("specs").join("LedgerTests.fs"))
    );
    assert_eq!(dest(&ws, Some("Gen.fs"), root), Ok(ws.root.join("Gen.fs")));
    assert_eq!(
        dest(&ws, Some("specs/../specs/Gen.fs"), root),
        Ok(ws.root.join("specs").join("Gen.fs"))
    );
}

#[test]
fn destinations_outside_the_workspace_are_rejected() {
    let ws = workspace();
    let root = Some(ws.root.as_path());
    let outside = ws.root.parent().expect("parent").join("Escaped.fs");
    for out in [
        "../Escaped.fs",
        "specs/../../Escaped.fs",
        &outside.to_string_lossy(),
    ] {
        assert_eq!(dest(&ws, Some(out), root), Err(-32602), "{out}");
    }
    assert!(!outside.exists(), "nothing was written outside");
    assert_eq!(
        dest(&ws, Some("missing/Gen.fs"), root),
        Err(-32602),
        "missing folder"
    );
}

#[test]
fn without_a_workspace_root_writes_stay_beside_the_book() {
    let ws = workspace();
    assert_eq!(
        dest(&ws, None, None),
        Ok(ws.root.join("specs").join("LedgerTests.fs"))
    );
    let elsewhere = ws.root.join("Gen.fs");
    assert_eq!(
        dest(&ws, Some(&elsewhere.to_string_lossy()), None),
        Err(-32602)
    );
    let bare = emit_destination(
        Path::new("Ledger.muro"),
        None,
        "Tests.fs",
        MARKER,
        &ctx(None, true),
    );
    assert_eq!(
        bare.map_err(|e| e.code()),
        Err(-32602),
        "an empty root contains nothing"
    );
}

#[test]
fn only_generated_files_are_overwritten() {
    let ws = workspace();
    let root = Some(ws.root.as_path());
    let target = ws.root.join("specs").join("LedgerTests.fs");
    std::fs::write(&target, "module Mine\nlet handWritten = 1\n").expect("hand-written");
    let err = emit_destination(&ws.book, None, "Tests.fs", MARKER, &ctx(root, true))
        .expect_err("hand-written file must survive");
    assert_eq!(err.code(), -32602);
    assert!(err.to_string().contains("not generated"), "{err}");
    std::fs::write(&target, "module Gen\nlet MURO_BOOK = \"abc\"\n").expect("generated");
    assert_eq!(dest(&ws, None, root), Ok(target));
}

#[test]
fn untrusted_workspaces_never_write() {
    let ws = workspace();
    let err = emit_destination(
        &ws.book,
        None,
        "Tests.fs",
        MARKER,
        &ctx(Some(&ws.root), false),
    )
    .expect_err("untrusted");
    assert_eq!(err.code(), -32015);
    assert_eq!(
        err.to_string(),
        "writing generated tests is blocked in an untrusted workspace"
    );
}
