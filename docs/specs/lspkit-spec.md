# SPEC — `lspkit`

> 🔥 **Config yes, feature flags never.** Configuration that lets a user turn something **off** is fine. A flag that keeps **backwards compatibility or legacy behaviour** alive is burned with max prejudice, together with the code it guards: there is no backwards compatibility. **Legacy code is illegal, and so is building on it:** replace or delete it first. **"Experimental" is banned, and so are half-baked features:** every workflow, UI included, is caked in assertions and input permutations and formally verified, or it does not go into the PR. See [the crate layout rules](lspkit-spec.md#crate-layout).

## Identity

`lspkit` is a public, fully generic Rust workspace published as three crates (`lspkit`, `lspkit-server` and `lsp-profiler`) and one npm package (`@nimblesite/lsp-profiler-ui`) that supplies the cross-cutting infrastructure every LSP+MCP server reimplements. Its headline contribution is the **"one engine, two surfaces"** contract: a single `EngineApi` trait that an LSP backend and an MCP server both consume, so live analysis state computed once is vended two ways.

## Hard invariants

These are non-negotiable. Any patch violating one is illegal.

- **Generic only.** Toolkit code, docs, READMEs, comments, and examples MUST NOT reference any specific consumer, domain, language ecosystem, or product. A grep for known consumer names returns zero hits in `crates/` and `README.md`.
- **No language-specific backend code.** No Roslyn, FCS, Pyright, Ruff, tree-sitter grammar bundling, nor any other language ecosystem glue lives in any crate. `lspkit::sidecar` is pure transport — its public surface MUST NOT name any backend technology.
- **Maintained bedrock or self-owned.** Toolkit MUST NOT depend on unmaintained crates for core protocol handling. `tower-lsp` is forbidden (last release 2023). The toolkit depends on `lsp-types` (maintained) and ships its own JSON-RPC server loop inside `lspkit-server`.
- **Third-party LSP/MCP types stay hidden.** No MCP SDK or `lsp_types::*` request/response type appears in a `pub` signature of `lspkit` or `lspkit-server`. Newtype wrappers are required at every boundary.
- **No wire-format coupling.** The toolkit ships no typeDiagram-generated types. Consumers define their own wire schemas case-by-case.
- **🔥 [PATH-CENTRAL] Path handling is centralized.** Every file path operation in every published crate goes through `lspkit::path`, and nowhere else. A loose path helper anywhere else is a defect, however small. Details under [Path handling](#path-central-path-handling).
- **Locks never span `.await`.** `lspkit::vfs` MUST scope all `RwLock` and `Mutex` guards inside synchronous blocks; public methods MUST NOT return guards.

## Public crate inventory

Three published crates. The split is locked.

| Crate | Public surface (intent) |
|---|---|
| **lspkit** | Façade. Exposes `EngineApi` trait + `Generation`, `Snapshot<R>`, `GenerationEvent`, `Cause`, `RescanScope`, `RescanTicket` types. Module `tracing_setup` exposes a stdio-safe `tracing-subscriber` builder. `prelude` module re-exports the headline items. Module `path` is the workspace's only path handling ([PATH-CENTRAL]). Modules `config` (layered TOML loader), `vfs` (concurrent open-document store), `sidecar` (framed IPC transport) and `treesitter` (parse cache). |
| **lspkit-server** | LSP server scaffolding built on `lsp-types`: Content-Length framing, JSON-RPC request/response/notification dispatcher, capability builder, URI ↔ `PathBuf` conversion (re-exported from `lspkit::path` as `lspkit_server::uri`), workspace-folders abstraction, diagnostics fan-out bus, progress sink, cancellation plumbing. Consumers register handlers; the crate routes them to an `EngineApi` + VFS pair. Modules `live` (file-watcher → debouncer → single-flight scheduler → session lifecycle), `mcp` (tool adapter; it takes no MCP SDK, since every `rmcp` release pulls unmaintained `chrono`, RUSTSEC-2026-0543), `pull` (salsa pull-diagnostics store) and `verify` (formal verification engine, [LSP-VERIFY](LSP-VERIFY-SPEC.md)). |
| **lsp-profiler** | Language-neutral CPU and memory profiler core: sessions, hotspots, flame graphs, speedscope/V8 exports, heap snapshots, leak scoring, one JSON-RPC protocol. Spec: [LSP-PROFILER-SPEC.md](LSP-PROFILER-SPEC.md). |

## Crate layout

Implementation tracker: [docs/plans/release-plan.md](../plans/release-plan.md). The layer graph is under [Dependency direction](#dependency-direction-acyclic).

- **[CRATE-LAYOUT]** The workspace publishes exactly three crates in dependency order: `lspkit`, `lsp-profiler`, `lspkit-server`.
- **[CRATE-LAYOUT-NO-ADAPTERS]** 🛑 lspkit holds no language-specific code. A profiler runtime for one language (.NET, Python, …) is an adapter: it implements `lsp-profiler`'s `Runtime` trait (`lsp_profiler::runtime`) and lives in the language server that needs it. SharpLsp owns the .NET adapter and its engine. lspkit never adds an adapter crate, a language engine, language fixtures or a package that ships them.
- **[CRATE-LAYOUT-LAYERS]** `lspkit` is the only L0 crate and has no internal dependencies. `lspkit-server` and `lsp-profiler` are L1 and depend only on `lspkit`. The profiler tree depends on `lspkit` so that it uses the one path module ([PATH-CENTRAL]).
- **[CRATE-LAYOUT-NO-NEW-PACKAGES]** 🛑 The three crates above and the one npm package `@nimblesite/lsp-profiler-ui` are the whole published surface. New functionality is a module of an existing package, never a new crate or npm name: the verification engine is `lspkit_server::verify` and its UI is `@nimblesite/lsp-profiler-ui`'s `verify/` folder.
- **[CRATE-LAYOUT-MODULES]** Each absorbed crate becomes a top-level module with the same name: `lspkit::config`, `lspkit::vfs`, `lspkit::treesitter`, `lspkit::sidecar`, `lspkit_server::live`, `lspkit_server::mcp`, `lspkit_server::verify`. Each module keeps its absorbed crate's coverage floor as a `<crate>::<module>` key in `coverage-thresholds.json`.
- **[CRATE-LAYOUT-NO-FEATURE-FLAGS]** 🛑 Config yes, feature flags never. Configuration that lets a consumer or user turn something **off** (settings, TOML keys, builder options) is allowed. A flag that keeps **backwards compatibility or legacy behaviour** alive is burned with max prejudice, along with the old API, alias, shim or migration it guards: lspkit keeps no backwards compatibility, and a breaking change replaces the old surface outright. No crate declares `[features]` or an `optional = true` dependency; no code uses `#[cfg(feature = …)]`; no build, test or install command passes `--features` or `--all-features`. Every module (`treesitter`, `tracing_setup`, `pull`, `verify`, …) is compiled in and always on. Breaking the build is mandated: a change replaces the old code outright, lets the compiler find every caller and fixes them all in the same change. No change ever adds a flag, shim or alias to keep the build compiling.
- **[CRATE-LAYOUT-NO-LEGACY]** 🛑 Legacy code is illegal, and building on it is illegal too. Code that does not match the specs, survives only for backwards compatibility, or is superseded by a newer path is deleted on sight. A change that touches legacy code replaces or deletes it first, in the same change, and never adds a feature, fix, test or caller on top of it.
- **[CRATE-LAYOUT-NO-HALF-BAKED]** 🛑 A feature is finished and proven, or it does not go into the pull request. New features and the UI meet the same bar as the core. Every workflow asserts all of its visible state at each step, exercises every input permutation (valid, empty, malformed, missing tool, untrusted, cancelled, stale, repeated, odd paths, each OS), has its state machines, ordering, bounds and UI state proved in `proofs/` with tests that tie the code to the model, and has its UI driven end to end through every command, button, prompt, dismissal and error path.
- **[CRATE-LAYOUT-NO-EXPERIMENTAL]** 🛑 "Experimental" and its synonyms (beta, preview, unstable, work in progress) are banned as a description of any lspkit feature, setting, command or API. A feature works, or it does not go into the pull request. The one exemption is the LSP protocol's own field name, `ServerCapabilities.experimental`.
- **[CRATE-RETIRE]** The six absorbed `lspkit-*` names are already on crates.io at 0.0.1. After the consolidated release ships, delete `lspkit-config`, `lspkit-treesitter`, `lspkit-sidecar`, `lspkit-mcp` and `lspkit-live` on crates.io, and yank `lspkit-vfs` 0.0.1 with a deprecation README pointing to `lspkit::vfs`.

## Dependency direction (acyclic)

```mermaid
flowchart TD
    lspkit-server["lspkit-server (L1)"] --> lspkit["lspkit (L0)"]
    lsp-profiler["lsp-profiler (L1)"] --> lspkit
```

## `EngineApi` contract

```rust
#[async_trait::async_trait]
pub trait EngineApi: Send + Sync + 'static {
    type Report: Send + Sync + 'static;
    type Query: Send + Sync;
    type Error: std::error::Error + Send + Sync + 'static;

    fn generation(&self) -> Generation;

    async fn report(
        &self,
        query: Self::Query,
        cancel: CancellationToken,
    ) -> Result<Snapshot<Self::Report>, Self::Error>;

    async fn rescan(
        &self,
        scope: RescanScope,
        progress: Progress,
    ) -> Result<RescanTicket, Self::Error>;

    fn subscribe(&self) -> BoxStream<'static, GenerationEvent>;

    async fn shutdown(&self) -> Result<(), Self::Error>;
}

#[non_exhaustive] pub struct Snapshot<R> { pub generation: Generation, pub data: R }
#[non_exhaustive] pub struct GenerationEvent { pub generation: Generation, pub cause: Cause }
#[non_exhaustive] pub enum RescanScope { All, Paths(Vec<PathBuf>) }
```

### Behavioral guarantees

- **Monotonicity.** `Generation` is strictly increasing for the lifetime of an `EngineApi` instance. Two successful `rescan` calls produce two distinct, ordered generations.
- **Snapshot honesty.** `Snapshot::generation` MUST equal the generation that produced `Snapshot::data`. A consumer comparing snapshot generations across calls can detect staleness.
- **Cancellation propagation.** `report` MUST observe `cancel` and return its error variant for cancellation within a bounded delay. Implementations MUST NOT swallow cancellation.
- **Progress is best-effort.** `rescan` MAY emit zero progress events; consumers MUST handle absence.
- **Subscription liveness.** `subscribe` returns a stream that delivers every `GenerationEvent` for as long as the subscriber polls. A slow consumer MAY miss intermediate events (channel discretion), but the latest `Generation` is always discoverable via `generation()`.
- **Shutdown drains.** `shutdown` MUST NOT return until in-flight `report` / `rescan` calls have observed cancellation and the subscription stream has yielded `None`. After `shutdown` returns, further method calls MUST return `Self::Error`.

## Cross-cutting helpers — required behavior

- **[SIDECAR-REQUEST-LIFETIME]** Dropping a correlator response future immediately unregisters and frees its response channel without another correlator call or a runtime. Abandoned IDs are no longer pending, so later responses return `UnknownId`; no cancellation tombstones accumulate. `register` returns `PendingResponse`, supporting `Future` and `try_recv`. A receiver holds only a weak registry reference, so it cannot prolong the correlator's lifetime. Inbound readers terminate when both destination receivers close, even without EOF or another frame.
- **[JSONRPC-FRAME-LIMIT]** `read_message` accepts a body of at most `MAX_FRAME_BYTES` (64 MiB); `read_message_within` takes a server-chosen cap. A larger `Content-Length` is `FramingError::FrameTooLarge`: its body is discarded through a fixed-size buffer, never allocated, so the connection stays usable and the next read starts at the following frame. A length beyond `u64` is `BadHeader`, and the body is read incrementally, so memory follows the bytes that arrive, never the claimed length. A body shorter than its claim is `Io(UnexpectedEof)`. The header block, every line and terminator included, is read through one `MAX_HEADER_BYTES` (8 KiB) budget, so one endless line and endless short lines both end in `HeaderTooLarge` with memory bounded by the cap; no frame boundary is known after it, so the connection cannot continue. Peer input never panics.
- **[LSP-OUTBOUND]** Server→client requests (`lspkit-server::outbound::Outbound`): `request` allocates a numeric JSON-RPC id from the sidecar correlator and returns the request frame plus an `OutboundResponse` future; once ids pass `i64::MAX` it returns `IdsExhausted` instead of reusing a number. `null` params are omitted from the frame. `resolve` routes an inbound response to its waiter as the editor's `result` (absent or `null` is `Value::Null`) or its `JsonRpcError`. Requests and notifications are `NotAResponse`; ids never allocated, already answered or abandoned are `UnknownId`. Dropping a wait unregisters it ([SIDECAR-REQUEST-LIFETIME]). `sidecar::RequestId` rebuilds from its raw wire number with `From<u64>`, and `JsonRpcError` implements `Display` and `std::error::Error`.
- **Position encoding** (`lspkit::vfs::PositionEncoding`): negotiates encoding at `initialize` per LSP 3.17 client capabilities; converts on every read; round-trips byte/char offsets correctly across multi-byte scalars and surrogate pairs.
- **Position-aware text primitives** (`lspkit::vfs::text`): generic word and column helpers over plain text plus the negotiated `PositionEncoding`. Classification is per Unicode scalar value — no regexes, no language knowledge.
  - **[VFS-TEXT-IDENTIFIER]** An identifier character is a Unicode `XID_Continue` scalar (via the `unicode-ident` crate), which covers letters, digits, `_` and combining marks; an identifier is a non-empty run of identifier characters. Decomposed text forms one run: `e` + `U+0301` is the identifier `e\u{0301}`. Emoji and other symbols are never identifier characters.
  - **[VFS-TEXT-WORD]** `word_at(text, position, encoding)` returns the identifier run under the cursor as text plus a `Range` (line and encoded columns), or `None`. A line beyond the document or a column beyond the line's encoded width is `None`; so is a cursor with no run at or immediately behind it. A column inside a multi-unit character resolves to that character. A cursor on an identifier character selects its run; a cursor on any other character, or at end of line, selects the run ending exactly at that boundary — never crossing a non-identifier character.
  - **[VFS-TEXT-OCCURRENCES]** `occurrences(text, name, encoding)` scans identifier runs line by line (`\n` line breaks) and returns one `Range` per run equal to `name`, so `foo` never matches inside `foobar`, `_foo` or `foo2`. A `name` that is not a valid identifier yields no occurrences; matching is case-sensitive and never spans lines.
  - **[VFS-TEXT-MEASURE]** `char_width(ch, encoding)` is the position units one scalar occupies — UTF-8 bytes, UTF-16 code units (2 for surrogate pairs), one UTF-32 unit — and `measure(text, encoding)` is its saturating sum over a text.
  - **[VFS-TEXT-PREFIX]** `prefix_to(line, character, encoding)` returns the line's UTF-8 prefix up to an encoded column boundary; `None` when the column splits a multi-unit character or lies beyond the line.
- **[LSP-HOVER-MARKDOWN]** `lspkit_server::hover_markdown(Option<String>)` builds the `textDocument/hover` result `{ "contents": { "kind": "markdown", "value": … } }` as a plain `serde_json::Value`; `None` is JSON `null` (no hover). No protocol type appears in its signature.
- **URI ↔ `PathBuf`** (`lspkit::path`, re-exported as `lspkit_server::uri`): handles `file://`, percent-decoding, Windows drive letters, UNC paths, and non-UTF-8 paths. It is part of the one path module ([PATH-CENTRAL]).
  - **[URI-AUTHORITY]** A URI's authority is its host, never a path segment. An empty or `localhost` host names a local path; any other host names a UNC path (`file://server/share/a.rs` ↔ `\\server\share\a.rs`) on Windows and is an error elsewhere. `uri_to_path` never returns a relative path. `path_to_uri` removes the extended-length prefixes `\\?\` and `\\?\UNC\` that `std::fs::canonicalize` adds.
  - **[URI-WINDOWS]** All path ↔ URI handling in the workspace lives in `lspkit::path`; nothing else parses or builds a file path from a URI, or a URI from a path ([PATH-CENTRAL]). On Windows one file has one URI, and every URI decodes to one exact, absolute path:
    - The drive letter is upper case and the UNC server name lower case, in both directions. Repeated separators collapse, and `.` and `..` resolve lexically without climbing above the drive or share.
    - `file:////server/share` (an empty authority before a UNC path) decodes like `file://server/share`. An IPv6 host `[fe80::1%25eth0]` becomes the server `fe80--1seth0.ipv6-literal.net`.
    - `uri_to_path` returns the `\\?\` form only when Win32 would otherwise open a different file: a segment ending in `.` or a space, or a DOS device name (`CON`, `NUL`, `aux.rs`, `COM1`).
    - These are errors, never a relative path: a URI with no drive or share; a host with a port, userinfo, or the device namespaces `.` and `?`; a `%2F` or `%5C` inside a name; and, on every platform, a `%` not followed by two hex digits. `path_to_uri` rejects device paths (`\\.\…`, `\\?\Volume{…}`, `\\?\GLOBALROOT\…`).
- **Cancellation** (`lspkit-server::dispatch`): a `CancellationToken` is plumbed through every request handler and triggered when the client sends `$/cancelRequest`.
- **Progress** (`lspkit-server::progress`): wraps LSP `window/workDoneProgress`; the `Progress` sink is a no-op when the client did not advertise the capability.
- **Diagnostics bus** (`lspkit-server::diagnostics`): fan-out from one source to LSP `publishDiagnostics` AND MCP resource-updated notifications, atomically per generation.
- **Workspace folders** (`lspkit-server::workspace`): multi-root aware; `Workspace` exposes folder enumeration and per-folder configuration scope.

## [PATH-CENTRAL] Path handling

🔥 **One module owns every file path operation: `lspkit::path`.** No other module in any crate, test-support file or example parses, builds, converts, normalizes, resolves, compares or rebases a file path. A loose path helper is a defect, whatever its size, and a review rejects it on sight. Paths that disagree split one file into two documents: the editor then shows a profiler hint on a phantom file, or a diagnostic never clears.

- **[PATH-CENTRAL-SCOPE]** `lspkit::path` owns:
  - path ↔ `file://` URI conversion and `DocumentUri` construction;
  - resolving a relative path against a base;
  - canonicalization and normalization;
  - containment and equality between two paths (`is_within`, `same_path`, `path_in_roots`);
  - rebasing a path from one root to another (`rebase`);
  - walking up a tree to find a file (`find_ancestor`).

  The rule covers production code, tests, examples and `test-support/` alike. There are three exceptions. Std accessors that read one already-resolved path's own parts (`file_name`, `file_stem`, `extension`, a single `parent`) and `join` with a plain relative name are not path handling. The tests of `lspkit::path` itself use the OS as their oracle. A literal `file:///…` URI for a synthetic document that exists on no disk is wire data in a test or audit fixture.
- **[PATH-CENTRAL-ONE-URI]** One file has one URI everywhere. The profiler's diagnostics, the server's diagnostics bus and the VFS all spell a file's URI with `lspkit::path::path_to_uri`, so their URIs compare equal byte for byte. `tests::diagnostic_uri_is_the_servers_uri_for_the_same_file` in `lsp-profiler` pins this: `/home/me/Projects (old)/a+b@c.py` is `file:///home/me/Projects%20%28old%29/a%2Bb%40c.py`, and on Windows `C:\repo\sub\..\a+b.py` is `file:///C:/repo/a%2Bb.py`.
- **[PATH-CENTRAL-NO-DEPS]** No third-party path or URL crate (`url`, `path-clean`, `dunce`, `normpath`, …) enters the workspace. `lspkit::path` implements the rules in [URI-AUTHORITY] and [URI-WINDOWS] itself.
- **[PATH-CENTRAL-NEW]** A new path operation is added to `lspkit::path` with its tests, then called from where it is needed. It is never written inline in a caller first. Other crates may re-export it (`lspkit_server::uri`), but never wrap it.
- **[PATH-CENTRAL-TS]** The TypeScript library follows the same rule through its one module, `packages/lsp-profiler-ui/src/paths.ts`; the profiler spec's `PROF-UI-PATHS` section lists what it owns.
- **[PATH-CENTRAL-REVIEW]** `.claude/rules/path-handling.md` carries this rule into every agent session that edits Rust, and reviews check every diff against it.

## [MEM-LIFETIME] Memory lifetimes

Language servers run for days, so an allocation retained after the work that needed it ends is a production bug. The rules are in [AGENTS.md](../../AGENTS.md#memory-lifetimes-). Every fix ships a regression that failed on the leak: exact allocator bytes through `test-support/state.rs` in a single-test binary, or a `Weak::strong_count() == 0` check after teardown. RSS, timing and `sleep` never prove or disprove a leak.

- **[MEM-LIFETIME-PARSE-CACHE]** `treesitter::ParseCache` keeps at most `MAX_TREES` (128) trees and evicts the oldest first, so an edited document never keeps one tree per keystroke.
- **[MEM-LIFETIME-SIDECAR-NOTIFICATIONS]** `sidecar::inbound` buffers at most `NOTIFICATION_CAPACITY` (1024) unread notifications; later ones are dropped, counted in `Inbound::dropped_notifications` and logged, so a consumer that only reads responses never accumulates them and the reader never blocks.
- **[MEM-LIFETIME-QUEUED-REQUEST]** `CancellationHandle::queue` is the only way to register a request before dispatch. It returns a `QueuedRequest` guard; dropping it before `prepare` releases the queued control, so a request rejected or abandoned before preparation leaves nothing behind. Once prepared, the request owns the control and releases it on completion, cancellation or drop. A terminal preparation error (an unknown method) releases its registration. There is no unguarded registration.
- **[MEM-LIFETIME-DIAGNOSTICS-SINK]** `DiagnosticsBus::attach_owned` returns a `SinkRegistration`; dropping it detaches the sink. `attach` stays for sinks that live as long as the bus.
- **[MEM-LIFETIME-SCHEDULER-TASK]** The live scheduler's task ends when its consumer drops the trigger receiver, not only when the events end.
- **[MEM-LIFETIME-SCHEDULER-BACKLOG]** At most one trigger waits for a busy consumer (`spawn_scheduler` returns a bounded `mpsc::Receiver`). Bursts that complete while it waits merge, in order, into the next trigger, which holds at most `MAX_PENDING_EVENTS` (1024) events; past that it is one `ChangeEvent::Rescan`. A consumer that keeps up sees one trigger per burst, as before.
- **[MEM-LIFETIME-EXAMPLE-TASKS]** The reference server's `Tasks` owns its request tasks in a `JoinSet`, reaped per spawn and aborted when the session ends. Its handlers never capture the dispatcher that stores them, and its initialized watcher is owned and aborted by the session.
- **[MEM-LIFETIME-PULL-ADMIT]** The reference server forgets a pulled URI that is neither open nor a JSON file in the watched root, after pulls, scans and watched-file changes, and `didClose` releases a document's source buffer and its pull state ([LSP-PULL-FORGET]).
- **[MEM-LIFETIME-EXAMPLE-OUTBOX]** One queued workspace-change notification covers every change until the output pump dequeues it, so a stalled editor never accumulates them.

## Tech stack (locked)

- `tokio` 1.x, `tracing` + `tracing-subscriber`, `serde` + `serde_derive`, `async-trait`.
- `lsp-types` (current major).
- `notify` 8.x, `ropey` 1.x, `tokio-util` (for `CancellationToken`). Concurrent maps are std `RwLock`/`Mutex` maps, not a map crate.
- **[DEPS-MINIMAL]** Every third-party crate earns its place. A crate used for one or two calls is replaced by a small, tested function in the owning module, unless it carries a hard correctness domain (a parser, Unicode tables, a flame-graph renderer, OS process APIs). Every capability enabled on a dependency is used.
- **[DEPS-MSRV]** `rust-version` is the one pinned toolchain, 1.100.1: the same exact version in `rust-toolchain.toml`, every workflow's `toolchain:` input, the devcontainer's Rust feature and `[workspace.package].rust-version`. Never `stable`, never a range. The workspace is edition 2024.
- **[DEPS-LINT-MEMORY]** Every rustc and clippy lint that guards memory safety, pointer validity, FFI layout, drop order, lock lifetimes or memory footprint is `deny`, from every group including nursery and restriction. Each lint table keeps them in one alphabetized `Memory safety` section of the root `Cargo.toml`; a new lint goes there. `unknown_lints` is `deny`, so a misspelt or retired lint name fails the build.
- `lspkit::sidecar` carries opaque length-prefixed payloads; the consumer picks the encoding (JSON, MessagePack, CBOR) and its crate.
- **No `tower-lsp`.** Ever.

## Public API hygiene

- Every public struct and enum that may grow carries `#[non_exhaustive]`.
- No `pub` fields except on transparent newtypes.
- Extension methods on `EngineApi` live on a sealed `EngineApiExt` trait with a private supertrait, so the toolkit can add helper methods without breaking impls.
- Workspace lint `missing_docs = "deny"`; every public item carries a `///` doc comment.
- Workspace lint `unsafe_code = "deny"`.

## Release & publishing

lspkit runs a **release-only** regime modelled on [Shipwright](https://github.com/Nimblesite/Shipwright/tree/main/docs/specs) and the AgentPMO repo standard. The one way to ship is to push a version tag: [.github/workflows/release.yml](../../.github/workflows/release.yml) gates the tagged commit, cuts a signed GitHub Release and publishes the three crates to crates.io and every package under `packages/` to npm. Spec IDs below are cited by the workflows and by the plan in [docs/plans/release-plan.md](../plans/release-plan.md).

- **[REL-REGIME]** Workflow triggers are fixed:

  | Workflow | Trigger | Purpose |
  |---|---|---|
  | `ci.yml` | PR to `main` | `make ci` gate |
  | `supply-chain.yml` | PR to `main`, weekly cron | cargo-deny + osv-scanner |
  | `codeql.yml` | PR to `main`, weekly cron | CodeQL scan |
  | `release.yml` | push of a `v*` tag | package security checks, GitHub Release, crates.io, npm, GitHub Pages |
  | `dependabot-automerge.yml` | Dependabot PR | sweep the bump into `dependabot-upgrades` |

  A push or merge to `main` triggers nothing. Nothing publishes on a schedule, from a branch or from `workflow_dispatch`.
- **[REL-TRIGGER]** A release starts when a tag matching `v[0-9]+.[0-9]+.[0-9]+` (or `v[0-9]+.[0-9]+.[0-9]+-*` for a prerelease) is pushed at a commit on `main`. Publishing a GitHub Release from the UI or with `gh release create vX.Y.Z` creates that tag and so starts the same workflow; the workflow then fills in that release instead of creating a new one.
- **[REL-VERSION]** Every source version is the placeholder `0.0.0-dev`: `[workspace.package].version`, the internal `[workspace.dependencies]` pins and each `packages/*/package.json`. The release stamps the tag version into every carrier with `shipwright-version-stamp` in the runner working tree, and never commits it back. `[SWR-VERSION-BUILD-STAMPING]`
- **[REL-GATES]** Releases run no tests: `main` accepts only squash-merged PRs that passed the `CI` check, so a tagged `main` commit has already passed `make ci`. Before anything publishes, only the package security checks run on the stamped, relocked graph:
  1. `cargo deny check advisories bans licenses sources`.
  2. `npm audit --omit=dev --audit-level=high` for each npm package.
  3. `cargo package --workspace --locked` builds every crate tarball against its siblings.
  4. `grype` over the release SBOM fails on any high or critical vulnerability, covering the npm components too.
  5. `codeql.yml`, called with `gate: true`, scans the tagged SHA and blocks on any High or Critical finding. `[SWR-SEC-CODE-SCANNING]`

  Every `uses:` is pinned to a 40-character commit SHA. Workflows default to `permissions: contents: read` and elevate per job. Installs are frozen (`npm ci`, `--locked`), and the release job uses no caches.
- **[REL-GITHUB]** The release attaches every crate tarball, every npm tarball, a CycloneDX SBOM and one `SHA256SUMS` over them all, cosign keyless-signed (`SHA256SUMS.sigstore.json`). Build provenance and the SBOM are attested against `SHA256SUMS`, so consumers can run `gh attestation verify <file> --repo Nimblesite/lspkit`. `[SWR-SEC-CHECKSUM]` `[SWR-SEC-PROVENANCE]` `[SWR-SEC-SBOM]`
- **[REL-CONSUMER-ASSETS]** Consumers take lspkit only from crates.io and npm. They never fetch this repository's source, release assets or test support, and never vendor a copy. A consumer's language adapter, its engine and its fixtures live in the consumer's repo ([CRATE-LAYOUT-NO-ADAPTERS]).
- **[REL-LICENSES]** Every published file carries its license. `cargo deny check licenses` gates the crate graph against the permissive allow-list in `deny.toml`. The release SBOM covers what ships (`.github/syft.yaml` leaves out `node_modules` tooling and intermediate build output) and names every component's license: syft looks npm licenses up on the registry, and `scripts/licenses.py` fills Rust crates from `cargo metadata`, warning on any it cannot fill.
- **[REL-OIDC]** crates.io and npm both publish through OIDC Trusted Publishing from `release.yml` in the protected `release` environment. The repo stores no `CARGO_REGISTRY_TOKEN` or `NPM_TOKEN`. npm packages also publish with `--provenance`. `[SWR-SEC-OIDC-PUBLISH]`
- **[REL-ORDER]** Crates publish in dependency order: `lspkit`, `lsp-profiler`, `lspkit-server`. `cargo publish` waits for each crate to appear in the index, so no sleeps are needed. The npm package `@nimblesite/lsp-profiler-ui` publishes after the crates. Every publish step skips a version that is already on the registry, so a re-run after a failure partway through is safe.
- **[REL-METADATA]** Every published crate and npm package declares the MIT license and a repository. The root `LICENSE-MIT` is staged into each crate (`LICENSE-MIT`) and each npm package (`LICENSE`) at publish time, so the declared license ships with the package. `[SWR-REL-LICENSE]`
- **[REL-PACKAGED-BUILD]** A published crate builds without the workspace around it. `lsp-profiler`'s `build.rs` runs the typeDiagram generator only when the workspace generator exists. Otherwise it requires the generated `src/wire_generated.rs` that the crate's `include` packs. `[PROF-WIRE-PACKAGED]`
- **[REL-PAGES]** `pages.yml` builds the Eleventy website with the GitHub Pages base path and deploys it to `https://lspkit.dev` through the `github-pages` environment, which allows `main` and `v*` tags. `release.yml` calls it after the packages publish; a website-only change ships by running it by hand from `main` (`gh workflow run pages.yml`), with no release.
- **[REL-DEPENDABOT]** Every Dependabot bump lands on the unprotected `dependabot-upgrades` staging branch. CI, CodeQL and supply-chain skip Dependabot PRs, and the batch reaches `main` through one consolidation PR.

## Acceptance — externally verifiable

A patch is acceptable iff:

1. `cargo build --workspace` succeeds from a clean checkout.
2. `cargo test --workspace` runs to completion.
3. `cargo doc --workspace --no-deps` produces docs with zero `missing_docs` warnings.
4. `cargo clippy --workspace -- -D warnings` is clean.
5. `rg -i -e 'basilisk' -e 'deslop' -e 'sharplsp' -e 'lql' -e 'tower-lsp' -e 'roslyn' -e 'pyright' crates/` returns **zero hits**. The crates stay generic; the README and website name consumers only as showcased examples.
6. `grep -R 'tower_lsp' crates/*/src/lib.rs` returns **zero hits** in `pub` signatures (manual review against the rule).
7. The `EngineApi` trait skeleton compiles and is exercised by a smoke test that constructs a no-op implementation and calls each method.
8. Each of the four source repos has a "Migration to `lspkit`" section in its AI-guidance file.
9. **[REL-OIDC]** `.github/workflows/release.yml` publishes crates.io (`rust-lang/crates-io-auth-action`) and npm (`--provenance`) under `environment: release`, references no registry token secret, and pins every `uses:` to a 40-char SHA.
10. **[REL-VERSION]** Every source version is `0.0.0-dev`, and the release stamps from `${{ github.ref_name }}`.
11. **[REL-ORDER]** The release publishes all three crates and the npm package in the order above, each skipping an already-published version.
12. **[REL-REGIME]** No workflow triggers on `push` to a branch. `actionlint` and `zizmor --min-severity medium` report nothing for `.github/workflows/`.
