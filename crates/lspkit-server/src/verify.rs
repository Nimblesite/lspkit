//! Verifier-neutral formal verification engine for language servers.
//! Implements [LSP-VERIFY]. Ships inside `lspkit-server`, never as its own
//! package ([CRATE-LAYOUT-NO-NEW-PACKAGES]).
//!
//! Built-in language-neutral adapters (**Muro `v0.28.23`** and **Lean 4 batch check**)
//! and host-owned language code bridges (e.g. `SharpLsp`'s `LeanTesting`, `LeanCIL`, and
//! Sizzle) plug behind [`backend::VerifierBackend`]. Soundness-first [`wire::Verdict`]
//! classification and [`wire::Freshness`] tracking are formally proved in Lean 4
//! (`proofs/VerificationState.lean`) and bound to Rust by CI conformance tests.

pub mod adapters;
pub mod backend;
pub mod commands;
pub mod error;
pub mod lsp;
pub mod paths;
pub mod process;
pub mod service;
pub mod state;

/// Wire models, method names, and error codes generated from `docs/models/verify.td`.
#[expect(
    clippy::struct_excessive_bools,
    reason = "capability flags are independent booleans of the wire protocol"
)]
#[path = "verify/wire_generated.rs"]
pub mod wire;

pub use adapters::{LeanBackend, MuroBackend};
pub use backend::{VerifierBackend, VerifyConfig, VerifyContext};
pub use error::VerifyError;
pub use service::{NoopEvents, VerificationService, VerifyEvents};
pub use state::{
    DocVerifyState, VerifyStore, aggregate_freshness, aggregate_verdicts, apply_result,
    classify_obligation, combine_freshness, combine_verdict, is_effective_proved,
    mark_stale_on_edit,
};
