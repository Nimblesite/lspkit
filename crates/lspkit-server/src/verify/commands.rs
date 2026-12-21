//! `workspace/executeCommand` names for the `lspkit_server::verify` protocol.
//! Implements [LSP-VERIFY-WIRE-METHODS] and [LSP-VERIFY-LSP].

use crate::verify::wire::methods;

/// The command namespace segment after the host prefix (`<prefix>.lspVerify.<action>`).
pub const COMMAND_NAMESPACE: &str = "lspVerify";

/// A request method exposed via `workspace/executeCommand`; a closed set, so every
/// dispatch over it is exhaustive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    /// `lspVerify/capabilities`.
    Capabilities,
    /// `lspVerify/detectTools`.
    DetectTools,
    /// `lspVerify/verifyFile`.
    VerifyFile,
    /// `lspVerify/verifyWorkspace`.
    VerifyWorkspace,
    /// `lspVerify/generateTests`.
    GenerateTests,
}

impl Method {
    /// Every request method, in advertisement order.
    pub const ALL: [Self; 5] = [
        Self::Capabilities,
        Self::DetectTools,
        Self::VerifyFile,
        Self::VerifyWorkspace,
        Self::GenerateTests,
    ];

    /// The JSON-RPC method name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Capabilities => methods::CAPABILITIES,
            Self::DetectTools => methods::DETECT_TOOLS,
            Self::VerifyFile => methods::VERIFY_FILE,
            Self::VerifyWorkspace => methods::VERIFY_WORKSPACE,
            Self::GenerateTests => methods::GENERATE_TESTS,
        }
    }
}

/// Command name of `method` under `prefix`: `lspVerify/verifyFile` → `<prefix>.lspVerify.verifyFile`.
#[must_use]
pub fn command_for(prefix: &str, method: &str) -> String {
    format!("{prefix}.{}", method.replace('/', "."))
}

/// Method key corresponding to `command` under `prefix`, when it belongs to `lspkit_server::verify`.
#[must_use]
pub fn method_for(prefix: &str, command: &str) -> Option<Method> {
    let rest = command.strip_prefix(prefix)?.strip_prefix('.')?;
    let method = rest.replace('.', "/");
    Method::ALL.into_iter().find(|known| known.name() == method)
}

/// Every command a host advertises in `executeCommandProvider.commands`.
#[must_use]
pub fn command_names(prefix: &str) -> Vec<String> {
    Method::ALL
        .into_iter()
        .map(|method| command_for(prefix, method.name()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_round_trip_to_methods() {
        for method in Method::ALL {
            let cmd = command_for("sharplsp", method.name());
            assert!(cmd.starts_with("sharplsp.lspVerify."), "{cmd}");
            assert_eq!(method_for("sharplsp", &cmd), Some(method), "{cmd}");
        }
        assert_eq!(command_names("sharplsp").len(), Method::ALL.len());
    }

    #[test]
    fn rejects_foreign_and_notification_commands() {
        assert_eq!(
            method_for("sharplsp", "sharplsp.lspVerify.stateChanged"),
            None
        );
        assert_eq!(method_for("other", "sharplsp.lspVerify.verifyFile"), None);
        assert_eq!(method_for("sharplsp", "sharplsp.lspVerify.unknown"), None);
    }
}
