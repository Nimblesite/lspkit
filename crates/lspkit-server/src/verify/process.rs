//! Bounded subprocess execution: own process group, capped output, whole-tree kill.
//! Implements [LSP-VERIFY-LIFETIMES].

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;

use crate::verify::error::VerifyError;
use crate::verify::paths;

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
        let stem: String = paths::file_stem(original)
            .unwrap_or_default()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
            .take(64)
            .collect();
        let pid = std::process::id();
        let scratch = |attempt: u32| {
            let name = format!("lsp_verify_{stem}_{pid}_{stamp}_{attempt}.{extension}");
            std::env::temp_dir().join(name)
        };
        write_first_free((0..SCRATCH_ATTEMPTS).map(scratch), text)
            .map(Self::Scratch)
            .map_err(|err| VerifyError::Other(format!("failed writing a scratch file: {err}")))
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

/// Names tried for one scratch file. Checks of files with one name can start within one
/// tick of the clock, so a taken name is no failure.
const SCRATCH_ATTEMPTS: u32 = 1024;

/// Write `text` to the first of `candidates` nobody holds.
fn write_first_free(
    candidates: impl Iterator<Item = PathBuf>,
    text: &str,
) -> std::io::Result<PathBuf> {
    let mut taken = std::io::Error::from(std::io::ErrorKind::AlreadyExists);
    for path in candidates {
        match write_private(&path, text) {
            Ok(()) => return Ok(path),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => taken = error,
            Err(error) => return Err(error),
        }
    }
    Err(taken)
}

/// Create `path` exclusively (never through an existing file or planted symlink) and,
/// on Unix, readable only by the owner: unsaved buffers may hold secrets.
fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write as _;
    let mut options = std::fs::OpenOptions::new();
    let _ = options.write(true).create_new(true);
    #[cfg(unix)]
    let _ = std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)?.write_all(text.as_bytes())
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

/// Upper bound on bytes captured from each of a verifier's output streams.
/// A verifier that writes more is killed with its whole process tree ([LSP-VERIFY-LIFETIMES]).
pub const OUTPUT_LIMIT_BYTES: u64 = 16 * 1024 * 1024;

/// Kills a verifier's whole process tree when dropped: on exit, timeout, overflow or
/// cancellation. Declared after the child so it drops while the tree is still linked.
struct ProcessTree(Option<u32>);

impl ProcessTree {
    /// Kill every process left in the tree; idempotent.
    fn kill(&self) {
        if let Some(pid) = self.0 {
            kill_tree(pid);
        }
    }
}

impl Drop for ProcessTree {
    fn drop(&mut self) {
        self.kill();
    }
}

/// The child leads its own process group, so the group id is its pid.
#[cfg(unix)]
fn kill_tree(pid: u32) {
    use rustix::io::Errno;
    use rustix::process::{Pid, Signal, kill_process_group};
    let Some(group) = i32::try_from(pid).ok().and_then(Pid::from_raw) else {
        return;
    };
    // ESRCH: every process in the group has already exited.
    if let Err(err) = kill_process_group(group, Signal::KILL)
        && err != Errno::SRCH
    {
        tracing::warn!(pid, %err, "failed to kill verifier process group");
    }
}

/// `taskkill /T` walks the tree from the still-running root, so this runs before the
/// child's own kill-on-drop.
#[cfg(windows)]
fn kill_tree(pid: u32) {
    let killed = std::process::Command::new("taskkill")
        .args(["/T", "/F", "/PID", &pid.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if let Err(err) = killed {
        tracing::warn!(pid, %err, "failed to run taskkill on verifier process tree");
    }
}

/// Configure a verifier command with piped output, kill-on-drop and its own process group.
fn contained_command(
    program: &Path,
    args: &[String],
    cwd: Option<&Path>,
    env: &[(&str, &str)],
) -> Command {
    let mut cmd = Command::new(program);
    let _ = cmd
        .args(args)
        .envs(env.iter().copied())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(unix)]
    let _ = cmd.process_group(0);
    if let Some(dir) = cwd {
        let _ = cmd.current_dir(dir);
    }
    cmd
}

/// Read one pipe to its end, failing once it exceeds [`OUTPUT_LIMIT_BYTES`].
async fn read_capped(
    pipe: Option<impl AsyncRead + Unpin>,
    program: &Path,
) -> Result<String, VerifyError> {
    let mut bytes = Vec::new();
    if let Some(pipe) = pipe {
        let _ = pipe
            .take(OUTPUT_LIMIT_BYTES + 1)
            .read_to_end(&mut bytes)
            .await
            .map_err(|err| {
                VerifyError::Other(format!("failed reading {}: {err}", program.display()))
            })?;
    }
    if u64::try_from(bytes.len()).map_or(true, |len| len > OUTPUT_LIMIT_BYTES) {
        return Err(VerifyError::Other(format!(
            "{} wrote more than {OUTPUT_LIMIT_BYTES} bytes and was killed",
            program.display()
        )));
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Run an external verifier binary in its own process group with a strict timeout and
/// capped output. Dropping the returned future (e.g. on `$/cancelRequest`), a timeout, an
/// output overflow or the verifier's exit kills its whole process tree.
///
/// # Errors
/// Returns [`VerifyError::Timeout`] on timeout or [`VerifyError::Other`] on spawn/IO
/// failure or output beyond [`OUTPUT_LIMIT_BYTES`].
pub async fn run_command_bounded(
    program: &Path,
    args: &[String],
    cwd: Option<&Path>,
    env: &[(&str, &str)],
    timeout_secs: u64,
) -> Result<ProcessOutput, VerifyError> {
    let started = Instant::now();
    let mut child = contained_command(program, args, cwd, env)
        .spawn()
        .map_err(|err| {
            VerifyError::Other(format!("failed to spawn {}: {err}", program.display()))
        })?;
    let tree = ProcessTree(child.id());
    let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
    // A leftover grandchild holding a pipe would block the reads, so the tree dies as
    // soon as the root exits.
    let status = async {
        let status = child.wait().await.map_err(|err| {
            VerifyError::Other(format!("failed awaiting {}: {err}", program.display()))
        });
        tree.kill();
        status
    };
    let run = async {
        tokio::try_join!(
            read_capped(stdout, program),
            read_capped(stderr, program),
            status
        )
    };
    let limit = timeout_secs.max(1);
    let (stdout, stderr, status) = tokio::time::timeout(Duration::from_secs(limit), run)
        .await
        .map_err(|_elapsed| VerifyError::Timeout {
            timeout_secs: limit,
        })??;
    Ok(ProcessOutput {
        exit_code: status.code(),
        success: status.success(),
        stdout,
        stderr,
        duration_ms: i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX),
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
