//! Regression tests for lazy output directory creation (#78, [PROF-SERVICE], [PROF-EXPORT]).

use std::path::Path;

use lsp_profiler::wire::methods;
use serde_json::{Value, json};

use crate::support::{Child, GUARD, at, call, service};

/// Poll `cpu.snapshot` until at least one sample has been collected.
async fn wait_for_samples(service: &lsp_profiler::ProfilerService, session: &str) -> Value {
    let waited = tokio::time::timeout(GUARD, async {
        loop {
            let snap = call(
                service,
                methods::CPU_SNAPSHOT,
                json!({ "session_id": session }),
            )
            .await;
            if at(&snap, "/total_samples").as_i64().is_some_and(|n| n > 0) {
                return snap;
            }
            tokio::task::yield_now().await;
        }
    })
    .await;
    assert!(
        waited.is_ok(),
        "CPU session must collect a sample before the guard elapses"
    );
    waited.unwrap_or_default()
}

/// Assert that every named artifact pointer in `report` exists under `dir`.
fn assert_cpu_artifacts(report: &Value, dir: &Path) {
    assert_eq!(
        at(report, "/artifacts/export_error"),
        &Value::Null,
        "{report}"
    );
    for pointer in [
        "/artifacts/speedscope_path",
        "/artifacts/flamegraph_path",
        "/artifacts/cpuprofile_path",
    ] {
        let path = at(report, pointer).as_str().unwrap_or_default();
        assert!(!path.is_empty(), "{pointer} must be present: {report}");
        assert!(
            Path::new(path).starts_with(dir),
            "{path} must be under {}",
            dir.display()
        );
        assert!(Path::new(path).exists(), "{path} must exist on disk");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn output_dir_is_created_only_when_cpu_artifacts_are_written() {
    let child = Child::spawn().expect("spawn an idle child");
    let root = tempfile::tempdir().expect("temp root");
    let out = root.path().join(".sharplsp").join("profiles");
    let (svc, _) = service(&[child.pid()], &out);
    assert!(
        !out.exists(),
        "ProfilerService::new must not create {} eagerly",
        out.display()
    );
    drop(call(&svc, methods::CAPABILITIES, Value::Null).await);
    drop(call(&svc, methods::CPU_LIST, Value::Null).await);
    assert!(
        !out.exists(),
        "read-only requests must not create {}",
        out.display()
    );
    let started = call(
        &svc,
        methods::CPU_START,
        json!({ "pid": child.pid(), "runtime": "scripted" }),
    )
    .await;
    let sid = at(&started, "/session_id")
        .as_str()
        .expect("session_id")
        .to_owned();
    drop(wait_for_samples(&svc, &sid).await);
    let report = call(&svc, methods::CPU_STOP, json!({ "session_id": sid })).await;
    assert!(
        out.exists(),
        "stopping a CPU session must create {}",
        out.display()
    );
    assert_cpu_artifacts(&report, &out);
}

#[tokio::test(flavor = "multi_thread")]
async fn output_dir_is_created_only_when_memory_artifacts_are_written() {
    let child = Child::spawn().expect("spawn an idle child");
    let root = tempfile::tempdir().expect("temp root");
    let out = root.path().join("nested").join("memory-profiles");
    let (svc, _) = service(&[child.pid()], &out);
    assert!(
        !out.exists(),
        "ProfilerService::new must not create {} eagerly",
        out.display()
    );
    let started = call(
        &svc,
        methods::MEMORY_START,
        json!({ "pid": child.pid(), "runtime": "scripted" }),
    )
    .await;
    let sid = at(&started, "/memory_session_id")
        .as_str()
        .expect("memory_session_id")
        .to_owned();
    assert!(
        out.exists(),
        "memory.start initial snapshot must create {}",
        out.display()
    );
    let snap = call(
        &svc,
        methods::MEMORY_SNAPSHOT,
        json!({ "memory_session_id": sid }),
    )
    .await;
    let path = at(&snap, "/result/outcome/heapprofile_path")
        .as_str()
        .expect("heapprofile_path must be present");
    assert!(
        Path::new(path).starts_with(&out),
        "{path} must be under {}",
        out.display()
    );
    assert!(Path::new(path).exists(), "{path} must exist on disk");
    drop(
        call(
            &svc,
            methods::MEMORY_STOP,
            json!({ "memory_session_id": sid }),
        )
        .await,
    );
}
