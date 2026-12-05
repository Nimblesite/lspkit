//! Host-boundary E2E tests for work-done progress begin/end and cancel
//! ([PROF-CPU-PROGRESS], [PROF-TESTING]).

use lsp_profiler::wire::methods;
use serde_json::{Value, json};

use crate::support::{Child, at, call, service};

#[tokio::test(flavor = "multi_thread")]
async fn cpu_session_emits_progress_begin_and_end_on_stop_and_cancel() {
    let child = Child::spawn().expect("spawn child");
    let out = tempfile::tempdir().expect("temp dir");
    let (svc, recorder) = service(&[child.pid()], out.path());

    let started = call(
        &svc,
        methods::CPU_START,
        json!({ "pid": child.pid(), "runtime": "scripted" }),
    )
    .await;
    let sid1 = at(&started, "/session_id")
        .as_str()
        .unwrap_or_default()
        .to_owned();
    assert!(
        recorder
            .progress_lifecycle()
            .contains(&("begin".to_owned(), sid1.clone())),
        "cpu.start must emit progress_begin"
    );

    drop(call(&svc, methods::CPU_STOP, json!({ "session_id": sid1 })).await);
    let ends_for_1 = recorder
        .progress_lifecycle()
        .into_iter()
        .filter(|(k, t)| k == "end" && t == &sid1)
        .count();
    assert_eq!(ends_for_1, 1, "cpu.stop must emit progress_end once");

    let started2 = call(
        &svc,
        methods::CPU_START,
        json!({ "pid": child.pid(), "runtime": "scripted" }),
    )
    .await;
    let sid2 = at(&started2, "/session_id")
        .as_str()
        .unwrap_or_default()
        .to_owned();
    assert!(
        svc.cancel_progress(&sid2).await,
        "cancel_progress must stop active session"
    );
    assert!(
        !svc.cancel_progress(&sid2).await,
        "second cancel_progress returns false"
    );
    let listed = call(&svc, methods::CPU_LIST, Value::Null).await;
    assert_eq!(at(&listed, "/sessions"), &json!([]), "{listed}");
    let ends_for_2 = recorder
        .progress_lifecycle()
        .into_iter()
        .filter(|(k, t)| k == "end" && t == &sid2)
        .count();
    assert_eq!(ends_for_2, 1, "cancel_progress must emit progress_end once");

    let started3 = call(
        &svc,
        methods::CPU_START,
        json!({ "pid": child.pid(), "runtime": "scripted" }),
    )
    .await;
    let sid3 = at(&started3, "/session_id")
        .as_str()
        .unwrap_or_default()
        .to_owned();
    svc.shutdown().await;
    let ends_for_3 = recorder
        .progress_lifecycle()
        .into_iter()
        .filter(|(k, t)| k == "end" && t == &sid3)
        .count();
    assert_eq!(ends_for_3, 1, "shutdown must emit progress_end once");
}
