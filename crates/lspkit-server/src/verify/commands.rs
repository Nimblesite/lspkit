//! `workspace/executeCommand` names for the `lspkit_server::verify` protocol.
//! Implements [LSP-VERIFY-WIRE-METHODS] and [LSP-VERIFY-LSP].

use crate::verify::wire::methods;

/// The command namespace segment after the host prefix (`<prefix>.lspVerify.<action>`).
pub const COMMAND_NAMESPACE: &str = "lspVerify";

/// Every request method exposed via `workspace/executeCommand`.
const REQUEST_METHODS: [&str; 5] = [
    methods::CAPABILITIES,
    methods::DETECT_TOOLS,
    methods::VERIFY_FILE,
    methods::VERIFY_WORKSPACE,
    methods::GENERATE_TESTS,
];

/// Command name of `method` under `prefix`: `lspVerify/verifyFile` → `<prefix>.lspVerify.verifyFile`.
#[must_use]
pub fn command_for(prefix: &str, method: &str) -> String {
    format!("{prefix}.{}", method.replace('/', "."))
}

/// Method key corresponding to `command` under `prefix`, when it belongs to `lspkit_server::verify`.
#[must_use]
pub fn method_for(prefix: &str, command: &str) -> Option<&'static str> {
    let rest = command.strip_prefix(prefix)?.strip_prefix('.')?;
    let method = rest.replace('.', "/");
    REQUEST_METHODS
        .iter()
        .copied()
        .find(|known| *known == method)
}

/// Every command a host advertises in `executeCommandProvider.commands`.
#[must_use]
pub fn command_names(prefix: &str) -> Vec<String> {
    REQUEST_METHODS
        .iter()
        .map(|method| command_for(prefix, method))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_round_trip_to_methods() {
        for method in REQUEST_METHODS {
            let cmd = command_for("sharplsp", method);
            assert!(cmd.starts_with("sharplsp.lspVerify."), "{cmd}");
            assert_eq!(method_for("sharplsp", &cmd), Some(method), "{cmd}");
        }
        assert_eq!(command_names("sharplsp").len(), REQUEST_METHODS.len());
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
