//! A workspace run pushes one workspace report, not one per file, and edits push only
//! when a report turns stale; single-file runs push ⟳ and their outcome. Tests [LSP-VERIFY-FRESHNESS], [LSP-VERIFY-LIFETIMES].
#![cfg(unix)]

#[path = "verify_common/mod.rs"]
mod common;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use common::{RecordingEvents, write_muro_cli_fixture};
use lspkit_server::verify::wire::{Freshness, VerifyFileParams, VerifyWorkspaceParams};
use lspkit_server::verify::{VerificationService, VerifyConfig, VerifyEvents};

const BOOKS: usize = 5;

fn pushes(events: &RecordingEvents) -> usize {
    events.reports.lock().map_or(0, |reports| reports.len())
}

#[tokio::test]
async fn workspace_runs_and_edits_push_only_real_changes() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let muro = write_muro_cli_fixture(tmp.path()).expect("fake muro");
    let books: Vec<_> = (0..BOOKS)
        .map(|i| tmp.path().join(format!("b{i}.muro")))
        .collect();
    for book in &books {
        std::fs::write(book, "evidence ok : { 1 ≡ 1 : Nat } := refl\n").expect("book");
    }
    let events = Arc::new(RecordingEvents::default());
    let cloned = Arc::clone(&events);
    let sink: Arc<dyn VerifyEvents> = cloned;
    let svc = VerificationService::with_default_backends(sink);
    svc.set_workspace_root(Some(tmp.path().to_path_buf()));
    let mut tool_paths = BTreeMap::new();
    drop(tool_paths.insert("muro".to_owned(), muro.to_string_lossy().into_owned()));
    svc.update_config(VerifyConfig {
        verifiers: vec!["muro".to_owned()],
        tool_paths,
        trusted_workspace: true,
        ..VerifyConfig::default()
    });

    let report = svc
        .verify_workspace(&VerifyWorkspaceParams {
            workspace_root: None,
            verifier_ids: None,
            generate_tests: None,
        })
        .await
        .expect("workspace run");
    assert_eq!(report.proved_count, i64::try_from(BOOKS).expect("count"));
    assert_eq!(pushes(&events), 1, "one push for the whole run");

    let first = books.first().expect("a book");
    let _ = svc.on_document_changed(first);
    assert_eq!(pushes(&events), 2, "the first edit turns the report stale");
    assert_eq!(svc.workspace_report().stale_count, 1);
    let _ = svc.on_document_changed(first);
    let _ = svc.on_document_changed(&tmp.path().join("untracked.muro"));
    assert_eq!(
        pushes(&events),
        2,
        "repeat keystrokes and untracked files push nothing"
    );

    let reverified = svc
        .verify_file(&single(first))
        .await
        .expect("single verify");
    assert_eq!(reverified.freshness, Freshness::Current);
    assert_eq!(
        pushes(&events),
        4,
        "a single-file verify pushes ⟳ then its result"
    );
    assert_eq!(nth_freshness(&events, 2, first), Some(Freshness::Running));
    assert_eq!(last_freshness(&events, first), Some(Freshness::Current));

    let mut broken = BTreeMap::new();
    drop(broken.insert("muro".to_owned(), "/nonexistent/muro".to_owned()));
    svc.update_config(VerifyConfig {
        tool_paths: broken,
        trusted_workspace: true,
        ..VerifyConfig::default()
    });
    assert!(
        svc.verify_file(&single(first)).await.is_err(),
        "missing tool"
    );
    assert_eq!(pushes(&events), 6, "a failed run pushes ⟳ then Stale");
    assert_eq!(last_freshness(&events, first), Some(Freshness::Stale));
    assert_eq!(
        svc.file_report(Path::new(first)).map(|r| r.freshness),
        Some(Freshness::Stale)
    );

    let before = pushes(&events);
    let edited = books.iter().map(std::path::PathBuf::as_path);
    let newest = svc.on_documents_changed(edited.clone());
    assert_eq!(
        pushes(&events) - before,
        1,
        "one push for a whole batch of edits"
    );
    assert_eq!(
        svc.workspace_report().stale_count,
        i64::try_from(BOOKS).expect("count")
    );
    assert_eq!(svc.workspace_report().proved_count, 0);
    assert!(newest > 1, "the most edited book's generation: {newest}");
    let _ = svc.on_documents_changed(edited);
    let _ = svc.on_documents_changed([]);
    assert_eq!(
        pushes(&events) - before,
        1,
        "a repeat and an empty batch push nothing"
    );
}

fn single(book: &Path) -> VerifyFileParams {
    VerifyFileParams {
        file_path: book.to_string_lossy().into_owned(),
        verifier_id: None,
        content: None,
        fuel: None,
        timeout_secs: Some(10),
        generate_tests: None,
    }
}

/// Freshness of `book` in the `nth` pushed workspace report.
fn nth_freshness(events: &RecordingEvents, nth: usize, book: &Path) -> Option<Freshness> {
    let key = lspkit_server::verify::paths::normalize_string(book);
    events.reports.lock().ok()?.get(nth).and_then(|report| {
        report
            .files
            .iter()
            .find(|f| f.file_path == key)
            .map(|f| f.freshness.clone())
    })
}

fn last_freshness(events: &RecordingEvents, book: &Path) -> Option<Freshness> {
    nth_freshness(events, pushes(events).checked_sub(1)?, book)
}
