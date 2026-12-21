//! Real-Lean tests require Lean: CI installs it (`lean-action`), so a missing toolchain
//! fails loudly instead of passing silently ([LSP-VERIFY-TESTING]).

use std::path::PathBuf;

/// The `lean` or `lake` executable these tests run, or a failure naming the fix.
///
/// # Panics
/// When the tool is not installed.
#[expect(
    clippy::expect_used,
    reason = "a missing prover must fail the test run"
)]
pub fn require(tool: &str) -> PathBuf {
    lspkit_server::verify::paths::find_command(
        tool,
        &lspkit_server::verify::paths::default_tool_dirs(),
    )
    .expect("Lean is required: install elan (https://lean-lang.org/install)")
}
