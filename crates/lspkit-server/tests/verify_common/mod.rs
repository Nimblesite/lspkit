//! Fixtures shared by the `lspkit_server::verify` integration test crates.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use lspkit_server::verify::VerifyEvents;
use lspkit_server::verify::wire::VerificationWorkspaceReport;

/// Recording event sink used to assert live state pushes.
#[derive(Debug, Default)]
pub struct RecordingEvents {
    /// Captured workspace reports in emission order.
    pub reports: Mutex<Vec<VerificationWorkspaceReport>>,
}

impl VerifyEvents for RecordingEvents {
    fn on_state_changed(&self, report: &VerificationWorkspaceReport) {
        if let Ok(mut guard) = self.reports.lock() {
            guard.push(report.clone());
        }
    }
}

/// Write a tiny executable shell script mimicking `muro` v0.28.23 CLI on POSIX.
#[cfg(unix)]
pub fn write_muro_cli_fixture(dir: &Path) -> Result<PathBuf, std::io::Error> {
    use std::os::unix::fs::PermissionsExt;

    let script_path = dir.join("fake-muro.sh");
    let script = r#"#!/bin/sh
if [ "$1" = "--version" ]; then
  echo "Muro v0.28.23"
  exit 0
fi
if [ "$1" = "check" ]; then
  printf '%s\n' '{"schema":"muro.check/v1","version":"0.28.23","files":[{"path":"spec.muro","version":"0.28.23","status":"proved","diagnostics":[],"definitions":[{"name":"ok","kind":"evidence","status":"proved","range":{"start":{"line":1,"column":1},"end":{"line":2,"column":1}},"messages":[],"reason":null,"parties":null}]}]}'
  exit 0
fi
if [ "$1" = "emit" ]; then
  case "$*" in
    *"fsharp-test"*)
      printf 'module specTests\n[<Fact(DisplayName = "spec.muro:1 ok")>]\nlet ok () = ()\n'
      exit 0
      ;;
    *"csharp-test"*)
      printf '[Xunit.Fact(DisplayName = "spec.muro:1 ok")]\npublic void ok() {}\n'
      exit 0
      ;;
    *"lean"*)
      printf 'theorem ok : True := trivial\n'
      exit 0
      ;;
  esac
fi
echo "unknown muro command" >&2
exit 1
"#;
    std::fs::write(&script_path, script)?;
    let mut perms = std::fs::metadata(&script_path)?.permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(&script_path, perms)?;
    Ok(script_path)
}
