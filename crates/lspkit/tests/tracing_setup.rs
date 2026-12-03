//! Integration tests for the optional `tracing-setup` feature.

#![cfg(feature = "tracing-setup")]

use std::error::Error;

use lspkit::tracing_setup::{TracingBuilder, TracingError};

#[test]
fn builder_new_equals_default() {
    let from_new = format!("{:?}", TracingBuilder::new());
    let from_default = format!("{:?}", TracingBuilder::default());
    assert_eq!(from_new, from_default);
}

#[test]
fn install_with_invalid_filter_returns_filter_error() {
    let outcome = TracingBuilder::new()
        .with_filter("???not a directive???")
        .install();
    let filter_message = match &outcome {
        Err(TracingError::Filter(message)) => Some(message.clone()),
        _ => None,
    };
    assert!(
        filter_message.as_ref().is_some_and(|m| !m.is_empty()),
        "expected non-empty Filter error, got {outcome:?}"
    );
}

#[test]
fn install_with_unwritable_json_path_returns_open_file_error() {
    let outcome = TracingBuilder::new()
        .with_filter("info")
        .with_json_file("/this/path/does/not/exist/log.json")
        .install();
    let is_open_file = matches!(outcome, Err(TracingError::OpenFile(_)));
    assert!(is_open_file, "expected OpenFile error, got {outcome:?}");
    let display = outcome.err().map_or_else(String::new, |e| e.to_string());
    assert!(display.contains("could not open"), "got display: {display}");
}

#[test]
fn tracing_error_display_includes_filter_message() {
    let error = TracingError::Filter("bad directive".to_string());
    let display = error.to_string();
    assert!(display.contains("invalid filter"));
    assert!(display.contains("bad directive"));
}

#[test]
fn tracing_error_display_for_init_variant() {
    let error = TracingError::Init("already installed".to_string());
    let display = error.to_string();
    assert!(display.contains("could not install"));
    assert!(display.contains("already installed"));
}

#[test]
fn tracing_error_open_file_exposes_source() {
    let io_err = std::io::Error::new(std::io::ErrorKind::NotFound, "missing");
    let error = TracingError::OpenFile(io_err);
    assert!(error.source().is_some());
}

#[test]
fn install_then_install_returns_init_error() {
    let temp = std::env::temp_dir().join(format!("lspkit-tracing-{}.json", std::process::id()));
    let first = TracingBuilder::new()
        .with_filter("info")
        .with_json_file(&temp)
        .install();
    let second = TracingBuilder::new().with_filter("info").install();
    drop(std::fs::remove_file(&temp));
    // Exactly one install can succeed in-process. The other must be an Init error.
    let init_seen =
        matches!(first, Err(TracingError::Init(_))) || matches!(second, Err(TracingError::Init(_)));
    assert!(
        init_seen,
        "expected one of the installs to fail with Init: first={first:?} second={second:?}"
    );
}

/// Set only in the re-executed child, whose environment the parent controls.
const FALLBACK_CHILD: &str = "LSPKIT_TRACING_FALLBACK_CHILD";

/// This test's own name, so the child runs exactly it.
const FALLBACK_TEST: &str = "install_without_explicit_filter_uses_rust_log_then_info_fallback";

#[test]
fn install_without_explicit_filter_uses_rust_log_then_info_fallback() {
    // With no explicit directives and no RUST_LOG, the `info` fallback filter
    // must be selected; a filter error can never surface from this arm. The
    // environment is set on a fresh child process, never mutated in-process.
    if std::env::var_os(FALLBACK_CHILD).is_some() {
        let outcome = TracingBuilder::new().install();
        assert!(
            matches!(outcome, Ok(())),
            "a fresh process must install the fallback filter: {outcome:?}"
        );
        return;
    }
    let output = std::process::Command::new(std::env::current_exe().expect("test binary path"))
        .args([FALLBACK_TEST, "--exact", "--test-threads=1"])
        .env_remove("RUST_LOG")
        .env(FALLBACK_CHILD, "1")
        .output()
        .expect("re-run this test in a child process");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "child install failed: {stdout}");
    assert!(
        stdout.contains("1 passed"),
        "the child must run this test: {stdout}"
    );
}

#[test]
fn json_install_over_an_installed_subscriber_returns_init_error() {
    let temp =
        std::env::temp_dir().join(format!("lspkit-tracing-json-{}.json", std::process::id()));
    // Afterwards a global subscriber is installed, by this call or by an earlier test.
    let _first = TracingBuilder::new().with_filter("info").install();
    let second = TracingBuilder::new()
        .with_filter("info")
        .with_json_file(&temp)
        .install();
    drop(std::fs::remove_file(&temp));
    assert!(
        matches!(&second, Err(TracingError::Init(message)) if !message.is_empty()),
        "a JSON-file install over an installed subscriber must fail with Init: {second:?}"
    );
}
