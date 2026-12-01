//! A listed process's memory is what the OS charges it, not its resident set.
//! Tests [PROF-PROCESSES-MEMORY].

use std::path::Path;
use std::process::Command;

use serde_json::{json, Value};

use lsp_profiler::wire::methods;

use crate::support::{at, call, service, Child};

/// Slack for pages the idle child touches between the two readings.
const DRIFT_BYTES: i64 = 64 * 1024;

/// The `memory_bytes` the process list reports for `pid`, if it is listed.
async fn listed_memory(pid: u32, output: &Path) -> Option<i64> {
    let (service, _) = service(&[pid], output);
    let list = call(
        &service,
        methods::PROCESSES,
        json!({ "workspace_roots": [] }),
    )
    .await;
    at(&list, "/processes")
        .as_array()
        .and_then(|all| all.iter().find(|p| at(p, "/pid") == pid))
        .and_then(|p| at(p, "/memory_bytes").as_i64())
}

/// macOS's own accounting for `pid`: the `footprint` tool's JSON, which is the
/// figure Activity Monitor shows.
fn os_footprint(pid: u32, dir: &Path) -> Option<i64> {
    let file = dir.join("footprint.json");
    let output = Command::new("footprint")
        .args(["-f", "bytes", "-j"])
        .arg(&file)
        .arg(pid.to_string())
        .output()
        .ok()?;
    assert!(output.status.success(), "footprint failed: {output:?}");
    let text = std::fs::read_to_string(&file).ok()?;
    let report: Value = serde_json::from_str(&text).ok()?;
    at(&report, "/processes/0/footprint").as_i64()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_listed_process_reports_its_physical_footprint_not_its_rss() {
    let child = Child::spawn().expect("spawn an idle child");
    let dir = tempfile::tempdir().expect("scratch dir");
    let listed = listed_memory(child.pid(), dir.path())
        .await
        .expect("the claimed child is listed with its memory");
    assert!(listed > 0, "memory is reported: {listed}");
    if cfg!(target_os = "macos") {
        let charged = os_footprint(child.pid(), dir.path()).expect("footprint reads the child");
        assert!(
            (listed - charged).abs() <= DRIFT_BYTES,
            "listed {listed} bytes, macOS charges {charged}"
        );
    }
}
