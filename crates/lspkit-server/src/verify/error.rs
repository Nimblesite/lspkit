//! Typed errors and JSON-RPC error code mapping for `lspkit_server::verify`.
//! Implements [LSP-VERIFY-ERRORS].

use crate::verify::wire::error_codes;

/// Every fallible operation in `lspkit_server::verify` returns a [`VerifyError`].
#[derive(Debug, thiserror::Error)]
pub enum VerifyError {
    /// General verification execution or serialization failure.
    #[error("{0}")]
    Other(String),
    /// Unknown or disabled verifier identifier.
    #[error("verifier not found or disabled: {0}")]
    VerifierNotFound(String),
    /// Required verifier CLI binary is absent; includes install instructions.
    #[error("{verifier} tool '{binary}' not found. Install: {install_hint}")]
    ToolMissing {
        /// Verifier identifier.
        verifier: String,
        /// Executable name searched.
        binary: String,
        /// Exact installation instruction.
        install_hint: String,
    },
    /// Operation requires a capability not advertised by the verifier.
    #[error("verifier '{verifier}' does not support capability '{capability}'")]
    CapabilityUnsupported {
        /// Verifier identifier.
        verifier: String,
        /// Missing capability name.
        capability: String,
    },
    /// Verifier exceeded its configured timeout and was terminated.
    #[error("verification timed out after {timeout_secs}s")]
    Timeout {
        /// Timeout duration in seconds.
        timeout_secs: u64,
    },
    /// A custom binary path, a file write or a checker that runs the file it checks, blocked in an untrusted workspace.
    #[error("{0} is blocked in an untrusted workspace")]
    UntrustedWorkspace(String),
    /// Malformed command parameters.
    #[error("invalid parameters: {0}")]
    InvalidParams(String),
    /// Request was cancelled by the client.
    #[error("verification request cancelled")]
    Cancelled,
}

impl VerifyError {
    /// JSON-RPC error code matching `[LSP-VERIFY-ERRORS]`.
    #[must_use]
    pub const fn code(&self) -> i64 {
        match self {
            Self::Other(_) => error_codes::OTHER,
            Self::VerifierNotFound(_) => error_codes::VERIFIER_NOT_FOUND,
            Self::ToolMissing { .. } => error_codes::TOOL_MISSING,
            Self::CapabilityUnsupported { .. } => error_codes::CAPABILITY_UNSUPPORTED,
            Self::Timeout { .. } => error_codes::TIMEOUT,
            Self::UntrustedWorkspace(_) => error_codes::UNTRUSTED_WORKSPACE,
            Self::InvalidParams(_) => error_codes::INVALID_PARAMS,
            Self::Cancelled => error_codes::REQUEST_CANCELLED,
        }
    }
}
