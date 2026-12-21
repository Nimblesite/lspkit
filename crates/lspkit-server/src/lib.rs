//! `lspkit-server` — hand-rolled JSON-RPC LSP server scaffolding.
//!
//! Provides the primitives every Rust LSP server reimplements:
//!
//! - Content-Length framed JSON-RPC 2.0 reader/writer ([`jsonrpc`]).
//! - Method [`dispatch::Dispatcher`] with cancellation-token plumbing.
//! - [`capabilities::Capabilities`] builder that does not leak protocol types.
//! - [`uri`] — `file://` ↔ `PathBuf`, re-exported from `lspkit::path`, the one
//!   home of path handling ([PATH-CENTRAL]).
//! - [`diagnostics::DiagnosticsBus`] for fan-out to LSP and MCP sinks.
//! - [`progress::ProgressSink`] wrapping `window/workDoneProgress`.
//! - Multi-root [`workspace::Workspace`] tracking.
//! - [`live`] file watching, debouncing and analysis scheduling.
//! - `mcp` — an MCP adapter for the same engine (`mcp` feature).
//! - [`verify`] — the formal verification engine ([LSP-VERIFY]).
//!
//! All routing happens against an [`lspkit::EngineApi`] + [`lspkit::vfs::Vfs`]
//! pair the consumer supplies. This is the L1 toolkit crate and depends only
//! on `lspkit` ([CRATE-LAYOUT-LAYERS]).

pub mod capabilities;
pub mod diagnostics;
pub mod dispatch;
pub mod hover;
pub mod jsonrpc;
pub mod live;
pub mod mcp;
pub mod outbound;
pub mod progress;
pub mod pull;
pub mod reply;
pub mod verify;
pub mod workspace;

/// `file://` ↔ `PathBuf` conversion; lives in `lspkit::path`. [PATH-CENTRAL]
pub use lspkit::path as uri;

pub use crate::capabilities::{Capabilities, Feature, TextSync};
pub use crate::diagnostics::{
    Diagnostic, DiagnosticsBatch, DiagnosticsBus, DiagnosticsSink, Severity, SinkRegistration,
};
pub use crate::dispatch::{
    CancellationHandle, DispatchError, Dispatcher, HandlerResult, QueuedRequest, RequestInterest,
};
pub use crate::hover::hover_markdown;
pub use crate::jsonrpc::{FramingError, JsonRpcError, Message, MessageWriter, RequestId};
pub use crate::outbound::{Outbound, OutboundError, OutboundResponse, OutboundResult};
pub use crate::progress::{NoopReporter, ProgressReporter, ProgressSink, ProgressUpdate};
pub use crate::reply::{EmissionError, ReplyGate};
pub use crate::workspace::{Workspace, WorkspaceFolder};
pub use lspkit::path::{UriError, path_to_uri, uri_to_path};
pub use tokio_util::sync::CancellationToken;
