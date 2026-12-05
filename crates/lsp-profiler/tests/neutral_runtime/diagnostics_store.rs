//! E2E tests for the service-side diagnostics store ([PROF-DIAGNOSTICS],
//! [PROF-HOST-DIAGNOSTICS], memory-lifetime).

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
async fn cpu_report_populates_diagnostics_store_and_clear_evicts_it() {
    let child = Child::spawn().expect("spawn child");
    let out = tempfile::tempdir().expect("temp dir");
    let (svc, recorder) = service(&[child.pid()], out.path());
    assert!(svc.all_diagnostics().is_empty(), "store starts empty");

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
    let report = call(&svc, methods::CPU_STOP, json!({ "session_id": sid })).await;
    assert!(
        !at(&report, "/diagnostics")
            .as_array()
            .unwrap_or(&vec![])
            .is_empty(),
        "{report}"
    );

    let all = svc.all_diagnostics();
    let first = all
        .first()
        .expect("diagnostics store must hold CPU hotspot diagnostics");
    let uri = first.uri.clone();
    assert_eq!(svc.diagnostics_for(&uri), first.diagnostics);
    assert!(
        recorder
            .diagnostics_changes()
            .iter()
            .any(|batch| batch.contains(&uri)),
        "diagnostics_changed must fire for {uri}"
    );

    let before_clear = recorder.diagnostics_changes().len();
    svc.clear_diagnostics(&sid).await;
    assert!(
        svc.diagnostics_for(&uri).is_empty(),
        "clear_diagnostics must empty diagnostics_for"
    );
    assert!(
        svc.all_diagnostics().is_empty(),
        "clear_diagnostics must empty all_diagnostics"
    );
    let changes = recorder.diagnostics_changes();
    assert_eq!(changes.len(), before_clear + 1);
    assert_eq!(changes.get(before_clear), Some(&vec![uri]));
}

#[tokio::test(flavor = "multi_thread")]
async fn memory_stop_and_shutdown_evict_stored_diagnostics() {
    let child = Child::spawn().expect("spawn child");
    let out = tempfile::tempdir().expect("temp dir");
    let (svc, recorder) = service(&[child.pid()], out.path());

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
    drop(
        call(
            &svc,
            methods::MEMORY_DIFF,
            json!({ "memory_session_id": mem_id }),
        )
        .await,
    );

    let mem_uris: Vec<String> = svc.all_diagnostics().into_iter().map(|f| f.uri).collect();
    assert!(
        !mem_uris.is_empty(),
        "memory diff must populate stored diagnostics"
    );
    let before_stop = recorder.diagnostics_changes().len();
    drop(
        call(
            &svc,
            methods::MEMORY_STOP,
            json!({ "memory_session_id": mem_id }),
        )
        .await,
    );
    assert!(
        svc.all_diagnostics().is_empty(),
        "memory.stop must evict session diagnostics"
    );
    assert!(recorder.diagnostics_changes().len() > before_stop);

    let cpu_started = call(
        &svc,
        methods::CPU_START,
        json!({ "pid": child.pid(), "runtime": "scripted" }),
    )
    .await;
    let cpu_id = at(&cpu_started, "/session_id")
        .as_str()
        .unwrap_or_default()
        .to_owned();
    drop(wait_for_cpu_samples(&svc, &cpu_id).await);
    assert!(
        !svc.all_diagnostics().is_empty(),
        "CPU snapshot must repopulate stored diagnostics"
    );
    svc.shutdown().await;
    assert!(
        svc.all_diagnostics().is_empty(),
        "shutdown must evict all diagnostics"
    );
}
