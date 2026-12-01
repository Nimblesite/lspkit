//! Memory profiling through the neutral service, in both modes.

use std::path::Path;

use lsp_profiler::wire::{error_codes, methods};
use lsp_profiler::ProfilerService;
use serde_json::{json, Value};

use crate::runtime::{FREED, GROWTH, HOT_FILE, LEAKY, MARKER, STABLE};
use crate::support::{at, call, refused, service, Child};

/// A memory step's outcome, from a completed step or a direct result.
fn outcome(answer: &Value) -> &Value {
    let completed = if at(answer, "/step").is_object() {
        at(answer, "/step")
    } else {
        answer
    };
    if at(completed, "/result").is_object() {
        at(completed, "/result/outcome")
    } else {
        at(completed, "/outcome")
    }
}

/// Run `method` on `session` and return the outcome's own JSON.
async fn step(service: &ProfilerService, method: &str, session: &str) -> Value {
    let answer = call(service, method, json!({ "memory_session_id": session })).await;
    assert_eq!(
        at(&answer, "/result/memory_session_id"),
        session,
        "{answer}"
    );
    outcome(&answer).clone()
}

/// The suspected leak of `type_name` in a diff outcome.
fn leak<'a>(diff: &'a Value, type_name: &str) -> Option<&'a Value> {
    at(diff, "/leaks")
        .as_array()?
        .iter()
        .find(|l| at(l, "/type_name") == type_name)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_direct_session_scores_a_growing_type_from_low_to_high_and_explains_it() {
    let child = Child::spawn().expect("spawn an idle child");
    let out = tempfile::tempdir().expect("output dir");
    let (service, _) = service(&[child.pid()], out.path());
    let started = call(
        &service,
        methods::MEMORY_START,
        json!({ "pid": child.pid(), "runtime": "scripted", "traceback_depth": 8 }),
    )
    .await;
    let session = at(&started, "/memory_session_id")
        .as_str()
        .unwrap_or_default()
        .to_owned();
    assert_eq!(at(&started, "/runtime"), "scripted", "{started}");
    assert_eq!(at(&started, "/mode/kind"), "Direct", "{started}");
    assert_eq!(at(&started, "/step/kind"), "Completed", "{started}");
    assert_eq!(at(outcome(&started), "/kind"), "Snapshot", "{started}");
    assert_eq!(
        at(outcome(&started), "/snapshot/current_bytes"),
        GROWTH + 1000,
        "{started}"
    );
    let snapshot = step(&service, methods::MEMORY_SNAPSHOT, &session).await;
    assert_eq!(at(&snapshot, "/kind"), "Snapshot", "{snapshot}");
    assert_eq!(
        at(&snapshot, "/snapshot/current_bytes"),
        2 * GROWTH + 1000,
        "{snapshot}"
    );
    assert_eq!(
        at(&snapshot, "/timeline").as_array().map(Vec::len),
        Some(2),
        "{snapshot}"
    );
    let profile = at(&snapshot, "/heapprofile_path")
        .as_str()
        .unwrap_or_default();
    assert!(
        Path::new(profile).is_file(),
        "the heap profile is written: {snapshot}"
    );
    assert_confidence_rises(&service, &session).await;
    assert_explanations(&service, &session).await;
    assert_eq!(
        at(
            &step(&service, methods::MEMORY_STOP, &session).await,
            "/kind"
        ),
        "Ack"
    );
    for method in [
        methods::MEMORY_SNAPSHOT,
        methods::MEMORY_DIFF,
        methods::MEMORY_STOP,
    ] {
        let (code, _) = refused(&service, method, json!({ "memory_session_id": session })).await;
        assert_eq!(
            code,
            error_codes::OTHER,
            "{method} after stop names an unknown session"
        );
    }
}

/// Repeated diffs blame the growing type with rising confidence.
async fn assert_confidence_rises(service: &ProfilerService, session: &str) {
    let mut confidences = Vec::new();
    for round in 3..=6 {
        let diff = step(service, methods::MEMORY_DIFF, session).await;
        assert_eq!(at(&diff, "/kind"), "Diff", "{diff}");
        assert_eq!(
            at(&diff, "/diff/net_growth"),
            GROWTH,
            "round {round}: {diff}"
        );
        let grown = at(&diff, "/diff/grown")
            .as_array()
            .cloned()
            .unwrap_or_default();
        assert!(
            grown
                .iter()
                .any(|g| at(g, "/type_name") == LEAKY && at(g, "/size_diff") == GROWTH),
            "{diff}"
        );
        assert!(
            grown.iter().all(|g| at(g, "/type_name") != STABLE),
            "a stable type never grows: {diff}"
        );
        let suspect = leak(&diff, LEAKY).cloned().unwrap_or_default();
        assert_eq!(at(&suspect, "/file"), HOT_FILE, "{diff}");
        assert!(leak(&diff, STABLE).is_none(), "{diff}");
        confidences.push(
            at(&suspect, "/confidence/kind")
                .as_str()
                .unwrap_or_default()
                .to_owned(),
        );
    }
    assert_eq!(
        confidences.first().map(String::as_str),
        Some("Low"),
        "{confidences:?}"
    );
    assert!(
        confidences.iter().any(|c| c == "High"),
        "a steady leak reaches High: {confidences:?}"
    );
}

/// References, objects by type and a forced collection on a live session.
async fn assert_explanations(service: &ProfilerService, session: &str) {
    let query =
        json!({ "memory_session_id": session, "type_name": LEAKY, "limit": 10, "max_depth": 3 });
    let refs = outcome(&call(service, methods::MEMORY_REFERENCES, query.clone()).await).clone();
    assert_eq!(at(&refs, "/kind"), "Refs", "{refs}");
    let nodes = at(&refs, "/graph/nodes")
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert!(
        nodes
            .iter()
            .any(|n| at(n, "/is_root") == true && at(n, "/root_kind") == "static"),
        "{refs}"
    );
    assert!(
        nodes
            .iter()
            .any(|n| at(n, "/is_target") == true && at(n, "/type_name") == LEAKY),
        "{refs}"
    );
    assert_eq!(at(&refs, "/graph/truncated"), false, "{refs}");
    let tight = json!({ "memory_session_id": session, "type_name": LEAKY, "limit": 1 });
    let cut = outcome(&call(service, methods::MEMORY_REFERENCES, tight).await).clone();
    assert_eq!(
        at(&cut, "/graph/truncated"),
        true,
        "a budget of one cuts the walk: {cut}"
    );
    let objects = outcome(&call(service, methods::MEMORY_OBJECTS_BY_TYPE, query).await).clone();
    assert_eq!(at(&objects, "/kind"), "Objects", "{objects}");
    assert_eq!(at(&objects, "/objects/type_name"), LEAKY, "{objects}");
    assert_eq!(
        at(&objects, "/objects/objects").as_array().map(Vec::len),
        Some(1),
        "{objects}"
    );
    let gc = step(service, methods::MEMORY_GC_COLLECT, session).await;
    assert_eq!(at(&gc, "/kind"), "Gc", "{gc}");
    assert_eq!(at(&gc, "/gc/freed_bytes"), FREED, "{gc}");
}

/// Ingest `output` into `session` and return the outcome.
async fn ingest(service: &ProfilerService, session: &str, output: &str) -> Value {
    let answer = call(
        service,
        methods::MEMORY_INGEST,
        json!({ "memory_session_id": session, "output": output }),
    )
    .await;
    outcome(&answer).clone()
}

/// Ask for `method` on a courier session: the answer is a script to evaluate.
async fn script_for(service: &ProfilerService, method: &str, session: &str) -> Value {
    let answer = call(service, method, json!({ "memory_session_id": session })).await;
    assert_eq!(at(&answer, "/kind"), "Evaluate", "{method}: {answer}");
    assert_eq!(at(&answer, "/output_marker"), MARKER, "{answer}");
    answer
}

#[tokio::test(flavor = "multi_thread")]
async fn a_courier_session_evaluates_scripts_and_ingests_what_they_print() {
    let child = Child::spawn().expect("spawn an idle child");
    let out = tempfile::tempdir().expect("output dir");
    let (service, _) = service(&[child.pid()], out.path());
    let started = call(
        &service,
        methods::MEMORY_START,
        json!({ "pid": child.pid(), "runtime": "courier" }),
    )
    .await;
    let session = at(&started, "/memory_session_id")
        .as_str()
        .unwrap_or_default()
        .to_owned();
    assert_eq!(at(&started, "/mode/kind"), "Courier", "{started}");
    assert_eq!(at(&started, "/step/kind"), "Evaluate", "{started}");
    assert_eq!(at(&started, "/step/script"), "courier.start()", "{started}");
    assert_eq!(
        at(
            &ingest(&service, &session, &format!("ack{MARKER}")).await,
            "/kind"
        ),
        "Ack"
    );
    let script = script_for(&service, methods::MEMORY_SNAPSHOT, &session).await;
    assert_eq!(at(&script, "/script"), "courier.snapshot()", "{script}");
    let first = ingest(&service, &session, &format!("snapshot:1{MARKER}")).await;
    assert_eq!(at(&first, "/kind"), "Snapshot", "{first}");
    assert_eq!(
        at(&first, "/snapshot/current_bytes"),
        GROWTH + 1000,
        "{first}"
    );
    let _ = script_for(&service, methods::MEMORY_DIFF, &session).await;
    let diff = ingest(&service, &session, &format!("compare:3{MARKER}")).await;
    assert_eq!(at(&diff, "/kind"), "Diff", "{diff}");
    assert_eq!(at(&diff, "/diff/net_growth"), 2 * GROWTH, "{diff}");
    assert!(leak(&diff, LEAKY).is_some(), "{diff}");
    for garbage in ["no marker at all", "snapshot:x__DONE__", "mystery__DONE__"] {
        let (code, message) = refused(
            &service,
            methods::MEMORY_INGEST,
            json!({ "memory_session_id": session, "output": garbage }),
        )
        .await;
        assert_eq!(code, error_codes::OTHER, "{garbage}: {message}");
    }
    let query = json!({ "memory_session_id": session, "type_name": LEAKY });
    for method in [
        methods::MEMORY_REFERENCES,
        methods::MEMORY_OBJECTS_BY_TYPE,
        methods::MEMORY_GC_COLLECT,
    ] {
        let (code, message) = refused(&service, method, query.clone()).await;
        assert_eq!(code, error_codes::OTHER, "{method}: {message}");
        assert!(message.contains("not supported"), "{method}: {message}");
    }
    assert_eq!(
        at(
            &step(&service, methods::MEMORY_STOP, &session).await,
            "/kind"
        ),
        "Ack"
    );
    let (code, _) = refused(
        &service,
        methods::MEMORY_INGEST,
        json!({ "memory_session_id": session, "output": format!("ack{MARKER}") }),
    )
    .await;
    assert_eq!(
        code,
        error_codes::OTHER,
        "a stopped session ingests nothing"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn memory_requests_for_unknown_targets_sessions_and_params_are_refused() {
    let child = Child::spawn().expect("spawn an idle child");
    let other = Child::spawn().expect("spawn an idle child");
    let out = tempfile::tempdir().expect("output dir");
    let (service, _) = service(&[child.pid()], out.path());
    let cases = [
        (
            methods::MEMORY_START,
            json!({ "pid": 0 }),
            error_codes::INVALID_PARAMS,
        ),
        (
            methods::MEMORY_START,
            json!({}),
            error_codes::INVALID_PARAMS,
        ),
        (
            methods::MEMORY_START,
            json!({ "pid": other.pid() }),
            error_codes::UNSUPPORTED_RUNTIME,
        ),
        (
            methods::MEMORY_START,
            json!({ "pid": child.pid(), "runtime": "nope" }),
            error_codes::UNSUPPORTED_RUNTIME,
        ),
        (
            methods::MEMORY_SNAPSHOT,
            json!({ "memory_session_id": "missing" }),
            error_codes::OTHER,
        ),
        (
            methods::MEMORY_DIFF,
            json!({ "memory_session_id": "missing" }),
            error_codes::OTHER,
        ),
        (
            methods::MEMORY_REFERENCES,
            json!({ "memory_session_id": "missing", "type_name": LEAKY }),
            error_codes::OTHER,
        ),
        (
            methods::MEMORY_STOP,
            json!({ "memory_session_id": "missing" }),
            error_codes::OTHER,
        ),
        (
            methods::MEMORY_INGEST,
            json!({ "memory_session_id": "missing", "output": "" }),
            error_codes::OTHER,
        ),
        (
            methods::MEMORY_SNAPSHOT,
            json!({}),
            error_codes::INVALID_PARAMS,
        ),
    ];
    for (method, params, expected) in cases {
        let (code, message) = refused(&service, method, params.clone()).await;
        assert_eq!(code, expected, "{method} {params}: {message}");
    }
    let detected = call(
        &service,
        methods::MEMORY_START,
        json!({ "pid": child.pid() }),
    )
    .await;
    assert_eq!(
        at(&detected, "/runtime"),
        "scripted",
        "the first runtime that claims the process wins: {detected}"
    );
    service.shutdown().await;
}
