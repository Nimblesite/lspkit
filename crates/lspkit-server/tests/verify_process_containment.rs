//! Verifier subprocesses never outlive their run and never flood the host.
//! Tests [LSP-VERIFY-LIFETIMES].
#![cfg(unix)]
#![expect(
    clippy::expect_used,
    reason = "tests fail loudly on fixture setup errors"
)]

use std::path::Path;
use std::time::Duration;

use lspkit_server::verify::process::{CheckTarget, OUTPUT_LIMIT_BYTES, run_command_bounded};

/// Shell script that backgrounds a long `sleep` grandchild and records its pid.
fn spawn_grandchild_script(pid_file: &Path, then: &str) -> Vec<String> {
    vec![
        "-c".to_owned(),
        format!("sleep 30 & echo $! > '{}'; {then}", pid_file.display()),
    ]
}

fn is_alive(pid: &str) -> bool {
    std::process::Command::new("kill")
        .args(["-0", pid])
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// Poll until the recorded grandchild is gone; reaping by init can lag a few ms.
async fn grandchild_dies(pid_file: &Path) -> bool {
    let pid = std::fs::read_to_string(pid_file).expect("grandchild pid recorded");
    let pid = pid.trim();
    assert!(!pid.is_empty(), "grandchild pid file is empty");
    for _ in 0..50 {
        if !is_alive(pid) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    false
}

#[tokio::test]
async fn timeout_kills_the_whole_process_tree() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let pid_file = tmp.path().join("grandchild.pid");
    let args = spawn_grandchild_script(&pid_file, "wait");
    let err = run_command_bounded(Path::new("/bin/sh"), &args, None, &[], 1)
        .await
        .expect_err("a waiting shell must exceed the 1s timeout");
    assert_eq!(err.code(), -32014);
    assert!(err.to_string().contains("timed out after 1s"), "{err}");
    assert!(
        grandchild_dies(&pid_file).await,
        "timeout left the grandchild running"
    );
}

#[tokio::test]
async fn normal_exit_reaps_leftover_grandchildren() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let pid_file = tmp.path().join("grandchild.pid");
    let args = spawn_grandchild_script(&pid_file, "echo done");
    let out = run_command_bounded(Path::new("/bin/sh"), &args, None, &[], 10)
        .await
        .expect("the shell exits on its own");
    assert!(out.success);
    assert_eq!(out.exit_code, Some(0));
    assert_eq!(out.stdout.trim(), "done");
    assert!(
        grandchild_dies(&pid_file).await,
        "exit left the grandchild running"
    );
}

#[tokio::test]
async fn cancellation_kills_the_whole_process_tree() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let pid_file = tmp.path().join("grandchild.pid");
    let args = spawn_grandchild_script(&pid_file, "wait");
    let run = run_command_bounded(Path::new("/bin/sh"), &args, None, &[], 30);
    let cancelled = tokio::time::timeout(Duration::from_millis(500), run).await;
    assert!(
        cancelled.is_err(),
        "the run must still be pending when dropped"
    );
    assert!(
        pid_file.exists(),
        "the grandchild started before cancellation"
    );
    assert!(
        grandchild_dies(&pid_file).await,
        "cancellation left the grandchild running"
    );
}

#[tokio::test]
async fn flooding_stdout_or_stderr_is_killed_at_the_cap() {
    for script in ["yes", "yes >&2"] {
        let args = vec!["-c".to_owned(), script.to_owned()];
        let err = run_command_bounded(Path::new("/bin/sh"), &args, None, &[], 30)
            .await
            .expect_err("an endless writer must hit the output cap");
        let message = err.to_string();
        assert!(
            message.contains(&format!("more than {OUTPUT_LIMIT_BYTES} bytes")),
            "{message}"
        );
        assert!(message.contains("/bin/sh"), "{message}");
        assert_eq!(
            err.code(),
            lspkit_server::verify::VerifyError::Other(String::new()).code()
        );
    }
}

#[tokio::test]
async fn output_at_the_cap_is_kept_whole() {
    let args = vec![
        "-c".to_owned(),
        format!("head -c {OUTPUT_LIMIT_BYTES} /dev/zero | tr '\\0' a; printf err >&2"),
    ];
    let out = run_command_bounded(Path::new("/bin/sh"), &args, None, &[], 30)
        .await
        .expect("exactly the cap is allowed");
    assert!(out.success);
    assert_eq!(
        u64::try_from(out.stdout.len()).ok(),
        Some(OUTPUT_LIMIT_BYTES)
    );
    assert!(out.stdout.bytes().all(|byte| byte == b'a'));
    assert_eq!(out.stderr, "err");
}

#[test]
fn unsaved_buffers_go_to_private_sanitized_scratch_files() {
    use std::os::unix::fs::PermissionsExt;

    let original = Path::new("/ws/my book$(rm -rf).muro");
    let target = CheckTarget::prepare(original, Some("secret := 1\n"), "muro").expect("scratch");
    let path = match &target {
        CheckTarget::Scratch(path) => path.clone(),
        CheckTarget::Disk(path) => path.join("unsaved text must use a scratch file"),
    };
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .expect("utf-8 name");
    assert!(name.starts_with("lsp_verify_mybookrmrf_"), "{name}");
    assert_eq!(path.extension().and_then(|e| e.to_str()), Some("muro"));
    let mode = std::fs::metadata(&path)
        .expect("scratch exists")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600, "owner-only");
    assert_eq!(
        std::fs::read_to_string(&path).expect("read"),
        "secret := 1\n"
    );
    drop(target);
    assert!(!path.exists(), "scratch removed on drop");
    let disk = CheckTarget::prepare(original, None, "muro").expect("disk");
    assert!(matches!(disk, CheckTarget::Disk(ref p) if p == original));
}

#[test]
fn checks_that_start_together_never_share_or_lose_a_scratch_file() {
    let checks: Vec<_> = (0..64)
        .map(|check| {
            std::thread::spawn(move || {
                let text = format!("unsaved {check}");
                let target = CheckTarget::prepare(Path::new("Same.lean"), Some(&text), "lean")
                    .expect("a scratch file of its own");
                let read = std::fs::read_to_string(target.path_string()).expect("readable");
                (target.path_string(), read == text, target)
            })
        })
        .collect();
    let held: Vec<_> = checks
        .into_iter()
        .map(|check| check.join().expect("finished"))
        .collect();
    let names: std::collections::BTreeSet<_> = held.iter().map(|(name, ..)| name).collect();
    assert_eq!(names.len(), 64, "every check holds its own file");
    assert!(held.iter().all(|(_, intact, _)| *intact));
    let names: Vec<String> = held.iter().map(|(name, ..)| name.clone()).collect();
    drop(held);
    assert!(names.iter().all(|name| !Path::new(name).exists()));
}
