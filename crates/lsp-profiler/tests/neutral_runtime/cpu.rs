//! CPU profiling and process discovery through the neutral service.

use std::path::Path;

use lsp_profiler::ProfilerService;
use lsp_profiler::wire::{error_codes, methods};
use serde_json::{Value, json};

use crate::runtime::{HOT, HOT_FILE, HOT_LINE, SCAFFOLD, VERSION};
use crate::support::{Child, GUARD, at, call, refused, service};

/// Snapshot `session` until it has samples, bounded by [`GUARD`].
async fn sampled(service: &ProfilerService, session: &str) -> Value {
    let wait = async {
        loop {
            let report = call(
                service,
                methods::CPU_SNAPSHOT,
                json!({ "session_id": session }),
            )
            .await;
            if at(&report, "/total_samples")
                .as_i64()
                .is_some_and(|n| n > 0)
            {
                return report;
            }
            tokio::task::yield_now().await;
        }
    };
    tokio::time::timeout(GUARD, wait).await.unwrap_or_default()
}

/// The names of a report's hot functions.
fn hot_names(report: &Value) -> Vec<String> {
    at(report, "/hot_functions")
        .as_array()
        .map_or_default(|all| {
            all.iter()
                .filter_map(|f| at(f, "/name").as_str().map(str::to_owned))
                .collect()
        })
}

#[tokio::test(flavor = "multi_thread")]
async fn capabilities_and_processes_describe_each_runtime_and_its_targets() {
    let child = Child::spawn().expect("spawn an idle child");
    let out = tempfile::tempdir().expect("output dir");
    let (service, _) = service(&[child.pid()], out.path());
    let caps = call(&service, methods::CAPABILITIES, Value::Null).await;
    let runtimes = at(&caps, "/runtimes")
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert_eq!(runtimes.len(), 2, "{caps}");
    assert_eq!(at(&caps, "/runtimes/0/id"), "scripted", "{caps}");
    assert_eq!(at(&caps, "/runtimes/0/source_entries"), true, "{caps}");
    assert_eq!(at(&caps, "/runtimes/0/cpu/cooperative"), true, "{caps}");
    assert_eq!(
        at(&caps, "/runtimes/0/memory/mode/kind"),
        "Direct",
        "{caps}"
    );
    assert_eq!(at(&caps, "/runtimes/1/id"), "courier", "{caps}");
    assert!(
        at(&caps, "/runtimes/1/cpu").is_null(),
        "the courier runtime has no CPU backend: {caps}"
    );
    assert_eq!(
        at(&caps, "/runtimes/1/memory/mode/kind"),
        "Courier",
        "{caps}"
    );
    let list = call(
        &service,
        methods::PROCESSES,
        json!({ "workspace_roots": [] }),
    )
    .await;
    let processes = at(&list, "/processes")
        .as_array()
        .cloned()
        .unwrap_or_default();
    let ours: Vec<&Value> = processes
        .iter()
        .filter(|p| at(p, "/pid") == child.pid())
        .collect();
    assert!(!ours.is_empty(), "the claimed child is listed: {list}");
    assert!(
        ours.iter()
            .all(|p| at(p, "/runtime_version") == VERSION && at(p, "/attachable") == true),
        "{list}"
    );
    assert!(
        ours.iter()
            .all(|p| at(p, "/entry") == "busy.rs" && at(p, "/executable") == "busy"),
        "{list}"
    );
    assert!(
        processes
            .iter()
            .all(|p| at(p, "/pid") != std::process::id()),
        "the server never lists itself: {list}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cpu_session_snapshots_lists_reports_and_exports_the_hot_function() {
    let child = Child::spawn().expect("spawn an idle child");
    let out = tempfile::tempdir().expect("output dir");
    let (service, recorder) = service(&[child.pid()], out.path());
    let start = json!({ "pid": child.pid(), "runtime": "scripted", "sample_rate": 200 });
    let started = call(&service, methods::CPU_START, start.clone()).await;
    let session = at(&started, "/session_id")
        .as_str()
        .unwrap_or_default()
        .to_owned();
    assert!(!session.is_empty(), "{started}");
    assert_eq!(at(&started, "/runtime"), "scripted", "{started}");
    assert_eq!(at(&started, "/runtime_version"), VERSION, "{started}");
    assert_eq!(at(&started, "/pid"), child.pid(), "{started}");
    let (code, _) = refused(&service, methods::CPU_START, start).await;
    assert_eq!(
        code,
        error_codes::ALREADY_PROFILING,
        "one session per process"
    );
    let snapshot = sampled(&service, &session).await;
    assert_eq!(
        hot_names(&snapshot).first().map(String::as_str),
        Some(HOT),
        "{snapshot}"
    );
    assert!(
        !hot_names(&snapshot).iter().any(|name| name == SCAFFOLD),
        "scaffolding is hidden: {snapshot}"
    );
    let listed = call(&service, methods::CPU_LIST, Value::Null).await;
    let sessions = at(&listed, "/sessions")
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert_eq!(sessions.len(), 1, "{listed}");
    assert_eq!(
        at(&listed, "/sessions/0/session_id"),
        session.as_str(),
        "{listed}"
    );
    assert!(
        at(&listed, "/sessions/0/sample_count")
            .as_i64()
            .is_some_and(|n| n > 0),
        "{listed}"
    );
    let progress = tokio::time::timeout(GUARD, async {
        while recorder.sent(methods::CPU_PROGRESS).is_empty() {
            tokio::task::yield_now().await;
        }
    });
    assert!(progress.await.is_ok(), "live progress is published");
    let report = call(
        &service,
        methods::CPU_STOP,
        json!({ "session_id": session }),
    )
    .await;
    assert_report(&report, &session);
    assert_eq!(
        at(
            &call(&service, methods::CPU_LIST, Value::Null).await,
            "/sessions"
        ),
        &json!([])
    );
    let (code, _) = refused(
        &service,
        methods::CPU_STOP,
        json!({ "session_id": session }),
    )
    .await;
    assert_eq!(code, error_codes::OTHER, "a stopped session is unknown");
    let (code, _) = refused(
        &service,
        methods::CPU_SNAPSHOT,
        json!({ "session_id": session }),
    )
    .await;
    assert_eq!(
        code,
        error_codes::OTHER,
        "a stopped session takes no snapshot"
    );
}

/// The final report: the hot function and line, idle filtered out, every export on disk.
fn assert_report(report: &Value, session: &str) {
    assert_eq!(at(report, "/session_id"), session, "{report}");
    assert_eq!(at(report, "/runtime"), "scripted", "{report}");
    assert!(
        at(report, "/total_samples").as_i64().is_some_and(|n| n > 0),
        "{report}"
    );
    assert!(
        at(report, "/user_samples").as_i64() <= at(report, "/total_samples").as_i64(),
        "{report}"
    );
    let functions = at(report, "/hot_functions")
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert_eq!(
        functions.first().map(|f| at(f, "/name").clone()),
        Some(json!(HOT)),
        "{report}"
    );
    assert!(
        functions.iter().all(|f| at(f, "/name") != "busy::wait"),
        "idle threads are excluded: {report}"
    );
    let lines = at(report, "/hot_lines")
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert!(
        lines
            .iter()
            .any(|l| at(l, "/file") == HOT_FILE && at(l, "/line") == HOT_LINE),
        "{report}"
    );
    let artifacts = at(report, "/artifacts");
    assert!(at(artifacts, "/export_error").is_null(), "{report}");
    for key in ["speedscope_path", "flamegraph_path", "cpuprofile_path"] {
        let path = artifacts[key].as_str().unwrap_or_default();
        assert!(Path::new(path).is_file(), "{key} is written: {report}");
    }
}

/// Poll `cpu.list` until `session` is no longer active.
async fn wait_until_ended(service: &ProfilerService, session: &str) {
    let waited = tokio::time::timeout(GUARD, async {
        loop {
            let listed = call(service, methods::CPU_LIST, Value::Null).await;
            let active = at(&listed, "/sessions")
                .as_array()
                .is_some_and(|rows| rows.iter().any(|row| at(row, "/session_id") == session));
            if !active {
                return;
            }
            tokio::task::yield_now().await;
        }
    })
    .await;
    assert!(
        waited.is_ok(),
        "session {session} must end after its duration"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_duration_ends_sampling_and_the_report_still_answers() {
    let child = Child::spawn().expect("spawn an idle child");
    let out = tempfile::tempdir().expect("output dir");
    let (service, _) = service(&[child.pid()], out.path());
    let start = json!({ "pid": child.pid(), "runtime": "scripted", "duration_secs": 0.05 });
    let started = call(&service, methods::CPU_START, start).await;
    let session = at(&started, "/session_id")
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let first = sampled(&service, &session).await;
    assert!(at(&first, "/duration_secs").as_f64().is_some(), "{first}");
    wait_until_ended(&service, &session).await;
    let report = call(
        &service,
        methods::CPU_STOP,
        json!({ "session_id": session }),
    )
    .await;
    assert!(
        at(&report, "/total_samples")
            .as_i64()
            .is_some_and(|n| n > 0),
        "{report}"
    );
    assert_eq!(at(&report, "/duration_secs"), 0.05, "{report}");
    assert_eq!(at(&report, "/pid"), child.pid(), "{report}");
}

#[tokio::test(flavor = "multi_thread")]
async fn unknown_targets_runtimes_and_params_are_refused_with_their_codes() {
    let child = Child::spawn().expect("spawn an idle child");
    let other = Child::spawn().expect("spawn an idle child");
    let out = tempfile::tempdir().expect("output dir");
    let (service, _) = service(&[child.pid()], out.path());
    let cases = [
        (json!({ "pid": 0 }), error_codes::INVALID_PARAMS),
        (json!({ "pid": -4 }), error_codes::INVALID_PARAMS),
        (json!({ "nonsense": true }), error_codes::INVALID_PARAMS),
        (
            json!({ "pid": other.pid() }),
            error_codes::PROCESS_NOT_FOUND,
        ),
        (
            json!({ "pid": child.pid(), "runtime": "nope" }),
            error_codes::UNSUPPORTED_RUNTIME,
        ),
        (
            json!({ "pid": child.pid(), "runtime": "courier" }),
            error_codes::UNSUPPORTED_RUNTIME,
        ),
    ];
    for (params, expected) in cases {
        let (code, message) = refused(&service, methods::CPU_START, params.clone()).await;
        assert_eq!(code, expected, "{params}: {message}");
    }
    assert_eq!(
        at(
            &call(&service, methods::CPU_LIST, Value::Null).await,
            "/sessions"
        ),
        &json!([])
    );
    let (code, _) = refused(&service, "lspProfiler/unknown", Value::Null).await;
    assert_eq!(
        code,
        error_codes::INVALID_PARAMS,
        "an unknown method is refused"
    );
    assert!(
        !ProfilerService::handles("textDocument/hover"),
        "only the profiler namespace is claimed"
    );
    assert!(ProfilerService::handles(methods::CPU_START));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cooperative_session_tails_the_ticks_its_script_writes() {
    let child = Child::spawn().expect("spawn an idle child");
    let out = tempfile::tempdir().expect("output dir");
    let (service, _) = service(&[child.pid()], out.path());
    let script = call(
        &service,
        methods::CPU_COOPERATIVE_SCRIPT,
        json!({ "runtime": "scripted", "sample_rate": 50 }),
    )
    .await;
    let file = at(&script, "/sample_file")
        .as_str()
        .unwrap_or_default()
        .to_owned();
    assert!(
        at(&script, "/script")
            .as_str()
            .is_some_and(|s| s.contains(&file) && s.contains("50")),
        "{script}"
    );
    let (code, _) = refused(
        &service,
        methods::CPU_COOPERATIVE_SCRIPT,
        json!({ "runtime": "courier" }),
    )
    .await;
    assert_eq!(
        code,
        error_codes::UNSUPPORTED_RUNTIME,
        "the courier runtime has no sampler"
    );
    let tick = json!({ "ticks": [[7, true, [["/src/co.rs", 5, "co::hot"], ["/src/co.rs", 1, "co::main"]]]] });
    let header = json!({ "header": { "runtime_version": "7.0", "pid": child.pid() } });
    std::fs::write(&file, format!("{header}\n{tick}\n{tick}\n")).expect("write ticks");
    let attach = json!({ "runtime": "scripted", "sample_file": file, "sample_rate": 50 });
    let started = call(&service, methods::CPU_COOPERATIVE_ATTACH, attach).await;
    let session = at(&started, "/session_id")
        .as_str()
        .unwrap_or_default()
        .to_owned();
    assert!(!session.is_empty(), "{started}");
    let snapshot = sampled(&service, &session).await;
    assert_eq!(
        hot_names(&snapshot).first().map(String::as_str),
        Some("co::hot"),
        "{snapshot}"
    );
    let report = call(
        &service,
        methods::CPU_STOP,
        json!({ "session_id": session }),
    )
    .await;
    assert!(
        at(&report, "/total_samples")
            .as_i64()
            .is_some_and(|n| n >= 2),
        "{report}"
    );
    let lines = at(&report, "/hot_lines")
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert!(
        lines
            .iter()
            .any(|l| at(l, "/file") == "/src/co.rs" && at(l, "/line") == 5),
        "{report}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn kill_ends_a_claimed_process_and_refuses_any_other() {
    let mut child = Child::spawn().expect("spawn an idle child");
    let stranger = Child::spawn().expect("spawn an idle child");
    let out = tempfile::tempdir().expect("output dir");
    let (service, _) = service(&[child.pid()], out.path());
    let (code, _) = refused(&service, methods::KILL, json!({ "pid": stranger.pid() })).await;
    assert_eq!(
        code,
        error_codes::UNSUPPORTED_RUNTIME,
        "only a recognised process may be killed"
    );
    let killed = call(&service, methods::KILL, json!({ "pid": child.pid() })).await;
    assert_eq!(killed, json!({ "pid": child.pid(), "killed": true }));
    let gone = tokio::time::timeout(GUARD, async {
        while !child.exited() {
            tokio::task::yield_now().await;
        }
    });
    assert!(gone.await.is_ok(), "the child exits");
    let (code, _) = refused(&service, methods::KILL, json!({ "pid": 0 })).await;
    assert_eq!(code, error_codes::INVALID_PARAMS);
}
