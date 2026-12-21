//! Bounded subprocess execution with automatic kill-on-drop containment.
//! Implements [LSP-VERIFY-LIFETIMES].

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use tokio::process::Command;

use crate::error::VerifyError;
use crate::paths;

/// Target path passed to a CLI verifier; deletes temporary scratch files on drop.
#[derive(Debug)]
pub enum CheckTarget {
    /// Existing file on disk.
    Disk(PathBuf),
    /// Temporary scratch file removed automatically when dropped.
    Scratch(PathBuf),
}

impl CheckTarget {
    /// Prepare either the original disk path or a temporary scratch file for unsaved text.
    ///
    /// # Errors
    /// Returns [`VerifyError::Other`] if writing the scratch file fails.
    pub fn prepare(
        original: &Path,
        unsaved_content: Option<&str>,
        extension: &str,
    ) -> Result<Self, VerifyError> {
        let Some(text) = unsaved_content else {
            return Ok(Self::Disk(original.to_path_buf()));
        };
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let stem = paths::file_stem(original).unwrap_or_else(|| "scratch".to_owned());
        let pid = std::process::id();
        let scratch =
            std::env::temp_dir().join(format!("lsp_verify_{stem}_{pid}_{stamp}.{extension}"));
        std::fs::write(&scratch, text).map_err(|err| {
            VerifyError::Other(format!(
                "failed writing scratch {}: {err}",
                scratch.display()
            ))
        })?;
        Ok(Self::Scratch(scratch))
    }

    /// Normalized path string for CLI arguments.
    #[must_use]
    pub fn path_string(&self) -> String {
        match self {
            Self::Disk(p) | Self::Scratch(p) => paths::normalize_string(p),
        }
    }
}

impl Drop for CheckTarget {
    fn drop(&mut self) {
        if let Self::Scratch(path) = self {
            drop(std::fs::remove_file(path));
        }
    }
}

/// Captured stdout, stderr, exit status, and wall-clock duration of one subprocess run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessOutput {
    /// Exit status code, when terminated normally.
    pub exit_code: Option<i32>,
    /// True when the process exited with status 0.
    pub success: bool,
    /// Captured UTF-8 standard output (lossy).
    pub stdout: String,
    /// Captured UTF-8 standard error (lossy).
    pub stderr: String,
    /// Elapsed wall-clock time in milliseconds.
    pub duration_ms: i64,
}

/// Run an external verifier binary with `kill_on_drop(true)` and a strict timeout.
/// Dropping the returned future (e.g. on `$/cancelRequest`) immediately terminates the child.
///
/// # Errors
/// Returns [`VerifyError::Timeout`] on timeout or [`VerifyError::Other`] on spawn/IO failure.
pub async fn run_command_bounded(
    program: &Path,
    args: &[String],
    cwd: Option<&Path>,
    env: &[(&str, &str)],
    timeout_secs: u64,
) -> Result<ProcessOutput, VerifyError> {
    let started = Instant::now();
    let mut cmd = Command::new(program);
    let _ = cmd
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if let Some(dir) = cwd {
        let _ = cmd.current_dir(dir);
    }
    for (key, val) in env {
        let _ = cmd.env(key, val);
    }
    let child = cmd.spawn().map_err(|err| {
        VerifyError::Other(format!("failed to spawn {}: {err}", program.display()))
    })?;
    let bounded = Duration::from_secs(timeout_secs.max(1));
    let output = tokio::time::timeout(bounded, child.wait_with_output())
        .await
        .map_err(|_elapsed| VerifyError::Timeout {
            timeout_secs: timeout_secs.max(1),
        })?
        .map_err(|err| {
            VerifyError::Other(format!("failed awaiting {}: {err}", program.display()))
        })?;
    let duration_ms = i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX);
    Ok(ProcessOutput {
        exit_code: output.status.code(),
        success: output.status.success(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        duration_ms,
    })
}

/// Probe the first non-empty version line of a tool within a short 3-second budget.
pub async fn probe_version(program: &Path, args: &[&str], env: &[(&str, &str)]) -> Option<String> {
    let owned_args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
    let out = run_command_bounded(program, &owned_args, None, env, 3)
        .await
        .ok()?;
    let combined = if out.stdout.trim().is_empty() {
        out.stderr
    } else {
        out.stdout
    };
    combined
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_owned)
}
