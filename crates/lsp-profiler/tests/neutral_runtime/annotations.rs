//! E2E tests for `ProfilerService::{inlay_hints, code_lenses, code_actions}`
//! ([PROF-LSP-HINTS], [PROF-LSP-LENSES], [PROF-LSP-ACTIONS], memory-lifetime).

use lsp_profiler::ProfilerService;
use lsp_profiler::wire::methods;
use serde_json::{Value, json};

use crate::support::{Child, GUARD, at, call, service};

/// Poll `cpu.snapshot` until at least one sample has been collected.
async fn wait_for_cpu_samples(svc: &ProfilerService, sid: &str) -> Value {
    let waited = tokio::time::timeout(GUARD, async {
        loop {
            let snap = call(svc, methods::CPU_SNAPSHOT, json!({ "session_id": sid })).await;
            if at(&snap, "/total_samples").as_i64().is_some_and(|n| n > 0) {
                return snap;
            }
            tokio::task::yield_now().await;
        }
    })
    .await;
    assert!(waited.is_ok(), "CPU session must collect a sample");
    waited.unwrap_or_default()
}

#[tokio::test(flavor = "multi_thread")]
async fn cpu_report_produces_inlay_hints_code_lenses_and_actions_and_clears_them() {
    let child = Child::spawn().expect("spawn child");
    let out = tempfile::tempdir().expect("temp dir");
    let (svc, _) = service(&[child.pid()], out.path());

    let started = call(
        &svc,
        methods::CPU_START,
        json!({ "pid": child.pid(), "runtime": "scripted" }),
    )
    .await;
    let sid = at(&started, "/session_id")
        .as_str()
        .unwrap_or_default()
        .to_owned();
    drop(wait_for_cpu_samples(&svc, &sid).await);
    drop(call(&svc, methods::CPU_STOP, json!({ "session_id": sid })).await);

    let uri = svc
        .all_diagnostics()
        .first()
        .expect("CPU diagnostics must exist")
        .uri
        .clone();
    let hints = svc.inlay_hints(&uri);
    assert!(!hints.is_empty(), "hot lines must produce inlay hints");
    assert!(hints.iter().any(|h| h.label.contains("% CPU")), "{hints:?}");
    let lenses = svc.code_lenses(&uri);
    assert!(!lenses.is_empty(), "hot functions must produce code lenses");
    assert!(
        lenses.iter().any(|l| l.command == methods::OPEN_ARTIFACT),
        "{lenses:?}"
    );
    let actions = svc.code_actions(&uri);
    assert!(
        actions
            .iter()
            .any(|a| a.title == "Open flame graph" && a.command == methods::OPEN_ARTIFACT),
        "{actions:?}"
    );

    svc.clear_diagnostics(&sid).await;
    assert!(svc.inlay_hints(&uri).is_empty(), "clear must evict hints");
    assert!(svc.code_lenses(&uri).is_empty(), "clear must evict lenses");
    assert!(
        svc.code_actions(&uri).is_empty(),
        "clear must evict actions"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn memory_snapshot_and_diff_produce_hints_lenses_and_actions_until_stop() {
    let child = Child::spawn().expect("spawn child");
    let out = tempfile::tempdir().expect("temp dir");
    let (svc, _) = service(&[child.pid()], out.path());

    let started = call(
        &svc,
        methods::MEMORY_START,
        json!({ "pid": child.pid(), "runtime": "scripted" }),
    )
    .await;
    let mem_id = at(&started, "/memory_session_id")
        .as_str()
        .unwrap_or_default()
        .to_owned();
    drop(
        call(
            &svc,
            methods::MEMORY_SNAPSHOT,
            json!({ "memory_session_id": mem_id }),
        )
        .await,
    );
    let uri = svc
        .all_diagnostics()
        .first()
        .expect("snapshot diagnostics must exist")
        .uri
        .clone();
    assert!(
        !svc.inlay_hints(&uri).is_empty(),
        "located allocation sites must produce inlay hints"
    );

    drop(
        call(
            &svc,
            methods::MEMORY_DIFF,
            json!({ "memory_session_id": mem_id }),
        )
        .await,
    );
    assert!(
        !svc.code_lenses(&uri).is_empty(),
        "suspected leaks must produce code lenses"
    );

    drop(
        call(
            &svc,
            methods::MEMORY_STOP,
            json!({ "memory_session_id": mem_id }),
        )
        .await,
    );
    assert!(svc.inlay_hints(&uri).is_empty(), "stop must evict hints");
    assert!(svc.code_lenses(&uri).is_empty(), "stop must evict lenses");
    assert!(svc.code_actions(&uri).is_empty(), "stop must evict actions");
}
