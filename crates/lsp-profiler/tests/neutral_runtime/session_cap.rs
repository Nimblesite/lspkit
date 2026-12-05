//! E2E tests for concurrent session cap enforcement ([PROF-CPU-START]).

use std::path::Path;
use std::sync::Arc;

use lsp_profiler::wire::{error_codes, methods};
use lsp_profiler::{ProfilerConfig, ProfilerEvents, ProfilerService, Runtime};
use serde_json::json;

use crate::runtime::ScriptedRuntime;
use crate::support::{Child, Recorder, at, call, refused};

/// Build a service claiming `pids` with an explicit concurrent session cap.
fn capped_service(pids: &[u32], out: &Path, cap: usize) -> ProfilerService {
    let runtime: Arc<dyn Runtime> = Arc::new(ScriptedRuntime::new(pids.to_vec()));
    let events: Arc<dyn ProfilerEvents> = Arc::new(Recorder::default());
    let config = ProfilerConfig {
        output_dir: out.to_path_buf(),
        max_concurrent_sessions: Some(cap),
        ..ProfilerConfig::default()
    };
    ProfilerService::new(vec![runtime], config, events)
}

/// Start a CPU session on `pid` and return its session ID.
async fn start_cpu(svc: &ProfilerService, pid: u32) -> String {
    let started = call(
        svc,
        methods::CPU_START,
        json!({ "pid": pid, "runtime": "scripted" }),
    )
    .await;
    let id = at(&started, "/session_id")
        .as_str()
        .unwrap_or_default()
        .to_owned();
    assert!(!id.is_empty(), "{started}");
    id
}

/// Start a memory session on `pid` and return its session ID.
async fn start_memory(svc: &ProfilerService, pid: u32) -> String {
    let started = call(
        svc,
        methods::MEMORY_START,
        json!({ "pid": pid, "runtime": "scripted" }),
    )
    .await;
    let id = at(&started, "/memory_session_id")
        .as_str()
        .unwrap_or_default()
        .to_owned();
    assert!(!id.is_empty(), "{started}");
    id
}

#[tokio::test(flavor = "multi_thread")]
async fn session_cap_refuses_cpu_and_memory_starts_listing_active_sessions() {
    let c1 = Child::spawn().expect("spawn child 1");
    let c2 = Child::spawn().expect("spawn child 2");
    let c3 = Child::spawn().expect("spawn child 3");
    let out = tempfile::tempdir().expect("temp dir");
    let svc = capped_service(&[c1.pid(), c2.pid(), c3.pid()], out.path(), 2);
    let cpu_id = start_cpu(&svc, c1.pid()).await;
    let mem_id = start_memory(&svc, c2.pid()).await;

    let (dup_code, _) = refused(
        &svc,
        methods::CPU_START,
        json!({ "pid": c1.pid(), "runtime": "scripted" }),
    )
    .await;
    assert_eq!(dup_code, error_codes::ALREADY_PROFILING);

    let (cpu_code, cpu_msg) = refused(
        &svc,
        methods::CPU_START,
        json!({ "pid": c3.pid(), "runtime": "scripted" }),
    )
    .await;
    assert_eq!(cpu_code, error_codes::OTHER);
    assert!(
        cpu_msg.contains(&cpu_id) && cpu_msg.contains(&mem_id),
        "{cpu_msg}"
    );

    let (mem_code, mem_msg) = refused(
        &svc,
        methods::MEMORY_START,
        json!({ "pid": c3.pid(), "runtime": "scripted" }),
    )
    .await;
    assert_eq!(mem_code, error_codes::OTHER);
    assert!(
        mem_msg.contains(&cpu_id) && mem_msg.contains(&mem_id),
        "{mem_msg}"
    );

    drop(call(&svc, methods::CPU_STOP, json!({ "session_id": cpu_id })).await);
    let cpu3 = start_cpu(&svc, c3.pid()).await;
    drop(call(&svc, methods::CPU_STOP, json!({ "session_id": cpu3 })).await);
    drop(
        call(
            &svc,
            methods::MEMORY_STOP,
            json!({ "memory_session_id": mem_id }),
        )
        .await,
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn zero_session_cap_refuses_the_first_start_with_other() {
    let child = Child::spawn().expect("spawn child");
    let out = tempfile::tempdir().expect("temp dir");
    let svc = capped_service(&[child.pid()], out.path(), 0);
    let (code, msg) = refused(
        &svc,
        methods::CPU_START,
        json!({ "pid": child.pid(), "runtime": "scripted" }),
    )
    .await;
    assert_eq!(code, error_codes::OTHER);
    assert!(msg.contains("session cap of 0"), "{msg}");
}
