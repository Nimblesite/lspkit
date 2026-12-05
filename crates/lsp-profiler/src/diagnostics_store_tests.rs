//! Unit tests for [`super::DiagnosticsStore`] ([PROF-DIAGNOSTICS], memory-lifetime).

use super::DiagnosticsStore;
use crate::wire::{DiagnosticLevel, FileDiagnostics, ProfilerDiagnostic};

fn diag(code: &str, line: i64) -> ProfilerDiagnostic {
    ProfilerDiagnostic {
        line,
        message: format!("msg-{code}"),
        code: code.to_owned(),
        severity: DiagnosticLevel::Hint,
        source: "profiler".to_owned(),
    }
}

fn file(uri: &str, diagnostics: Vec<ProfilerDiagnostic>) -> FileDiagnostics {
    FileDiagnostics {
        uri: uri.to_owned(),
        diagnostics,
    }
}

#[test]
fn replace_merges_sessions_notifies_removed_uris_and_skips_unchanged() {
    let store = DiagnosticsStore::default();
    let changed = store.replace(
        "s1",
        &[
            file("file:///a.rs", vec![diag("A", 1)]),
            file("file:///empty.rs", vec![]),
        ],
    );
    assert_eq!(changed, vec!["file:///a.rs"]);
    assert_eq!(
        store.replace("s1", &[file("file:///a.rs", vec![diag("A", 1)])]),
        Vec::<String>::new()
    );

    assert_eq!(
        store.replace("s2", &[file("file:///a.rs", vec![diag("B", 2)])]),
        vec!["file:///a.rs"]
    );
    assert_eq!(store.for_uri("file:///a.rs").len(), 2);

    let moved = store.replace("s1", &[file("file:///b.rs", vec![diag("C", 3)])]);
    assert_eq!(moved, vec!["file:///a.rs", "file:///b.rs"]);
    assert_eq!(store.for_uri("file:///a.rs"), vec![diag("B", 2)]);
    assert_eq!(
        store.all().into_iter().map(|f| f.uri).collect::<Vec<_>>(),
        vec!["file:///a.rs", "file:///b.rs"]
    );
}

#[test]
fn clear_session_and_clear_all_evict_stored_entries() {
    let store = DiagnosticsStore::default();
    drop(store.replace("s1", &[file("file:///a.rs", vec![diag("A", 1)])]));
    drop(store.replace("s2", &[file("file:///b.rs", vec![diag("B", 2)])]));

    assert_eq!(store.clear_session("unknown"), Vec::<String>::new());
    assert_eq!(store.clear_session("s1"), vec!["file:///a.rs"]);
    assert_eq!(
        store.for_uri("file:///a.rs"),
        Vec::<ProfilerDiagnostic>::new()
    );
    assert_eq!(store.clear_all(), vec!["file:///b.rs"]);
    assert_eq!(store.all(), Vec::<FileDiagnostics>::new());
}
