//! A listed process reports the physical memory the OS charges it, and its
//! resident set separately, so neither is mistaken for the other.
//! Tests [PROF-PROCESSES-MEMORY].

use std::path::Path;
use std::process::Command;

use serde_json::{Value, json};

use lsp_profiler::wire::methods;

use crate::support::{Child, at, call, service};

/// Slack for pages the idle child touches between the two readings.
const DRIFT_BYTES: i64 = 64 * 1024;

/// `ps` reports the resident set in KiB.
const KIB: i64 = 1024;

/// The process-list entry for `pid`, if it is listed.
async fn listed(pid: u32, output: &Path) -> Option<Value> {
    let (service, _) = service(&[pid], output);
    let list = call(
        &service,
        methods::PROCESSES,
        json!({ "workspace_roots": [] }),
    )
    .await;
    at(&list, "/processes")
        .as_array()
        .and_then(|all| all.iter().find(|p| at(p, "/pid") == pid).cloned())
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

/// The resident set `ps` reports for `pid`, in bytes.
fn os_resident(pid: u32) -> Option<i64> {
    let output = Command::new("ps")
        .args(["-o", "rss=", "-p"])
        .arg(pid.to_string())
        .output()
        .ok()?;
    let kib: i64 = String::from_utf8(output.stdout).ok()?.trim().parse().ok()?;
    Some(kib * KIB)
}

/// Asserts `listed` is within [`DRIFT_BYTES`] of what the OS reports.
fn assert_near(what: &str, listed: i64, os: i64) {
    assert!(
        (listed - os).abs() <= DRIFT_BYTES,
        "{what}: listed {listed} bytes, the OS reports {os}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_listed_process_reports_physical_memory_and_its_rss_separately() {
    let child = Child::spawn().expect("spawn an idle child");
    let dir = tempfile::tempdir().expect("scratch dir");
    let process = listed(child.pid(), dir.path())
        .await
        .expect("the claimed child is listed");
    let physical = at(&process, "/physical_memory_bytes")
        .as_i64()
        .expect("physical memory is reported");
    let resident = at(&process, "/resident_memory_bytes")
        .as_i64()
        .expect("the resident set is reported separately");
    assert!(physical > 0, "physical memory is positive: {physical}");
    assert!(resident > 0, "the resident set is positive: {resident}");
    assert!(
        process.get("memory_bytes").is_none(),
        "no ambiguous memory field remains: {process}"
    );
    if cfg!(unix) {
        let rss = os_resident(child.pid()).expect("ps reads the child");
        assert_near("resident set", resident, rss);
    }
    if cfg!(target_os = "macos") {
        let charged = os_footprint(child.pid(), dir.path()).expect("footprint reads the child");
        assert_near("physical footprint", physical, charged);
    }
}
