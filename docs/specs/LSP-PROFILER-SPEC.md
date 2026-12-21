# [PROF] lsp-profiler Specification

> 🔥 **Config yes, feature flags never.** Configuration that lets a user turn something **off** is fine. A flag that keeps **backwards compatibility or legacy behaviour** alive is burned with max prejudice, together with the code it guards: there is no backwards compatibility. **Legacy code is illegal, and so is building on it:** replace or delete it first. **"Experimental" is banned, and so are half-baked features:** every workflow, UI included, is caked in assertions and input permutations and formally verified, or it does not go into the PR. See [the crate layout rules](lspkit-spec.md#crate-layout).

**Plan:** [profiler-plan.md](../plans/profiler-plan.md) · **Wire model:** [profiler.td](../models/profiler.td) · **Command registry:** [profiler-methods.json](../models/profiler-methods.json)

lsp-profiler gives any language server CPU and memory profiling, and gives any IDE extension one UI to drive it. It has two halves:

- **A Rust layer over profiling tools.** Each tool (an out-of-process sampler, a runtime's diagnostics engine, a debuggee-side script) sits behind a backend trait, implemented by a runtime adapter that lives in the language server ([PROF-ADAPTERS-EXTERNAL]). Above the backends, one engine does the rest:
  - it owns sessions, aggregation, hotspot and leak scoring, and exports;
  - it produces everything the editor shows, already resolved and ranked.
- **A UI library for IDE extensions.** It renders what the Rust layer produces and forwards the user's actions back. It contains no profiling logic and no knowledge of which language or tool is underneath.

Wherever LSP has a message for something, lsp-profiler uses it ([PROF-LSP]). That lets editors without the UI library still get profiling through their stock LSP client.

## [PROF-ADAPTERS-EXTERNAL] Runtime adapters live in the language server

🛑 lspkit ships no language-specific profiler code. A runtime adapter for one language implements `lsp_profiler::runtime::Runtime` (with its `CpuBackend` and `MemoryBackend`) and lives in the repo of the language server that needs it, together with any engine, helper, scripts and test fixtures it uses. SharpLsp owns the .NET adapter and its engine; Osprey owns its native runtime. The language server depends on `lsp-profiler` from crates.io and `@nimblesite/lsp-profiler-ui` from npm, never on this repository's source. Everything in this spec outside a runtime adapter is language-neutral and stays here.

## [PROF-INVARIANTS] Hard invariants

A change that violates one of these is wrong, whatever else it achieves.

- **The tool stays behind the backend.** Nothing above `CpuBackend` / `MemoryBackend` names a tool, a language or a runtime. In particular:
  - the core, the wire model and the UI library never branch on a runtime ID;
  - a runtime's differences reach the UI only as capability flags ([PROF-RUNTIME]) and as data.
- **The Rust layer supplies everything the UI needs.** Percentages, rankings, deltas, leak confidence, retention paths, source locations, labels and artifact files are all computed in Rust. The UI library does not aggregate, diff, score, sort semantically or parse anything. It renders and forwards.
- **Standard LSP first.** A custom message exists only where [PROF-LSP] finds no LSP equivalent.
- **No text parsing of tool output where structure exists.** Each backend reads one of:
  - the tool's structured output (NDJSON, JSON, a binary trace through its library);
  - a typed API.

  Scraping human-readable console output (for example SOS `dumpheap` tables) is not a backend.
- **No unwrap, no panic on a live path.** Every failure returns a [PROF-ERRORS] error.
- **Language glue lives only in a runtime adapter**, in the language server's own repo ([PROF-ADAPTERS-EXTERNAL]).
- **Every language gets the same profiler.** C#, F#, Python, Dart, Rust: each is one runtime adapter behind the traits, and nothing above them — the service, the wire, the LSP surface, the UI library, the tests of those layers — changes per language. A feature that works for one runtime and is absent for another is either a capability flag that runtime reports, or a defect. Languages that share a runtime (C# and F# on the CLR) share the adapter.
- **The UI tests move with the UI.** Every test a host's extension has for a screen the library owns runs in the library against a mock server, and every server-backed test runs in each host against that host's real targets, asserting the same behaviour. A host never writes its own copy of a library screen or its tests.

### [PROF-PATHS] Paths and file URIs

🔥 The profiler holds no path handling of its own. Every path it resolves, normalizes, compares or turns into a `file://` URI goes through `lspkit::path`, under the lspkit spec's [path handling rule](lspkit-spec.md#path-central-path-handling). A profiler diagnostic therefore names a file by exactly the URI the language server gives that file. For example, `/home/me/Projects (old)/a+b@c.py` is `file:///home/me/Projects%20%28old%29/a%2Bb%40c.py`, and on Windows `C:\repo\sub\..\a+b.py` is `file:///C:/repo/a%2Bb.py`. The profiler crates take no URL or path crate.

### [PROF-UI-PATHS] UI path handling

🔥 The TypeScript library has one path module: `packages/lsp-profiler-ui/src/paths.ts`. It owns keying a path so runtime and editor paths agree (`editorPathKey`, `pathKeyer`), textual comparison (`comparablePath`), per-platform path rules (`pathRules`) and telling a path from a bare command (`looksLikePath`). No other module normalizes, resolves, case-folds or compares file paths, and none hand-rolls a separator rewrite. An editor URI is built only with VS Code's own `vscode.Uri.file`, never by formatting a string. `paths.ts` stays free of the `vscode` module, so its tests run under plain mocha (`npm run test:paths`).

## [PROF-ARCHITECTURE] Architecture

```mermaid
flowchart LR
    subgraph Editor["IDE extension"]
        UI["lsp-profiler-ui<br/>views · webviews · decorations"]
        Client["LSP client"]
        DAP["Debug adapter (courier mode only)"]
    end
    subgraph Server["Language server (host)"]
        Host["host routing<br/>[PROF-HOST]"]
        Service["ProfilerService<br/>sessions · aggregation · scoring · export"]
        Adapter["runtime adapter<br/>(the host's own code)"]
    end
    Tool["runtime tool<br/>engine · sampler · helper"]
    Target["Target process"]

    UI -- "workspace/executeCommand" --> Client
    Client <-- "LSP" --> Host
    Host --> Service
    Service --> Adapter
    Adapter -- "spawn · NDJSON" --> Tool
    Tool --> Target
    UI -- "evaluate script" --> DAP
```

| Component | Location | Role |
|---|---|---|
| `lsp-profiler` | `crates/lsp-profiler` | Core engine: runtime traits, sessions, aggregation, exports, memory scoring, the service |
| runtime adapter | the language server's repo | Process classification, the runtime's tool driver, mapping tool output to the neutral model ([PROF-ADAPTERS-EXTERNAL]) |
| `lsp-profiler-ui` | `packages/lsp-profiler-ui` | TypeScript UI library for VS Code-family editors ([PROF-UI]) |

## [PROF-LSP] LSP mapping

Every profiler need maps to a standard LSP mechanism where one exists. The host advertises and routes these ([PROF-HOST]). The service produces the payloads.

| Need | LSP mechanism |
|---|---|
| What can this server profile? | `InitializeResult.capabilities.experimental.lspProfiler` holds `ProfilerCapabilities` ([PROF-RUNTIME]). |
| Every operation: processes, kill, CPU, memory | `workspace/executeCommand` with exactly one argument, the typed params object. The result is the typed result ([PROF-WIRE-METHODS]). Commands are advertised in `executeCommandProvider.commands`. |
| Hot lines, hot functions, allocation sites, growth, leaks | `textDocument/publishDiagnostics` ([PROF-DIAGNOSTICS]), merged by the host with its own diagnostics for the same URI. Pull-model hosts use `workspace/diagnostic/refresh`. |
| Per-line numbers in source ("12.4% CPU", "+3.1 MB/snapshot") | `textDocument/inlayHint`, refreshed with `workspace/inlayHint/refresh` after each report ([PROF-LSP-HINTS]). |
| Per-function and per-type summaries with actions | `textDocument/codeLens`, whose commands are profiler commands; refreshed with `workspace/codeLens/refresh` ([PROF-LSP-LENSES]). |
| Follow-up actions on a hotspot or a leak | `textDocument/codeAction` attached to the profiler diagnostic, for example "Show what keeps `T` alive" ([PROF-LSP-ACTIONS]). |
| Long operations: dump, analysis, symbolization, retention graph | The client's `workDoneToken` gets `$/progress` begin/report/end. Without a token, the server creates one with `window/workDoneProgress/create`. |
| A running CPU session | A server-created work-done progress for the session's whole lifetime, `cancellable: true`. `window/workDoneProgress/cancel` stops the session ([PROF-CPU-PROGRESS]). |
| Cancelling a request | `$/cancelRequest` returns `RequestCancelled` (`-32800`) and terminates every tool process the request started ([PROF-HOST-CANCEL]). |
| Opening an exported artifact | `window/showDocument`: `external: true` for browser viewers, a file URI for `.cpuprofile` / `.heapprofile` ([PROF-EXPORT]). |
| Source positions on the wire | LSP `Location` (`uri` + `range`, zero-based lines) ([PROF-WIRE]). |
| Settings: sample rate, thresholds, autopilot | `workspace/configuration`, section `<prefix>.profiler`, and `workspace/didChangeConfiguration` ([PROF-HOST-CONFIG]). |
| Failures that are not a request's response, such as the target exiting mid-session | `window/showMessage` (Warning). |

Two needs have no LSP equivalent and stay outside it:

- **Evaluating a script in a paused debuggee (courier mode).** That is DAP's job, and the editor runs it ([PROF-MEMORY-MODE]).
- **Rich visualizations.** Flame graphs, the memory dashboard, retention graphs and background heat tint are rendered by [PROF-UI]. That data still arrives through executeCommand results.

Conformance on 2026-12-06: operations, capabilities, cancellation, session caps, `openArtifact` (`window/showDocument`), service-side diagnostics (`DiagnosticsStore` + `diagnostics_changed` + `lspkit_server::diagnostics::DiagnosticMerger`), `ProfilerService::{inlay_hints, code_lenses, code_actions}` and work-done progress hooks (`progress_{begin,report,end}`, `cancel_progress`) are built (`crates/lsp-profiler/src/commands.rs` maps `<prefix>.lspProfiler.<area>.<action>` to the service's internal method keys). During host transition, `lspProfiler/cpu/progress` and inline result diagnostics remain emitted alongside the LSP-native hooks, and wire positions are still 1-based `file` + `line`. The plan tracks each remaining migration item.

### [PROF-LSP-HINTS] Inlay hints

After a CPU report or a memory step, every hot line and every allocation site with a location carries an inlay hint at the end of its line. Hints use `InlayHintKind` none, a short label, and a tooltip with the full numbers. Hints exist only while their session or report is current. Clearing a session refreshes them away.

### [PROF-LSP-LENSES] Code lenses

Hot functions get a lens on their definition line:

- the label is the inclusive and self share;
- the command opens the CPU result at that function.

Types with growth or a suspected leak get a lens on their declaration line:

- the label is the growth and the confidence;
- the command fetches the retention graph.

### [PROF-LSP-ACTIONS] Code actions

A memory diagnostic about type `T` offers "Show what keeps `T` alive" and "List objects of `T`". A CPU diagnostic offers "Open flame graph". Each action is a server command, so editors without the UI library still get a result. Those results are a file or URL opened through `window/showDocument`.

## [PROF-WIRE] Wire model

`docs/models/profiler.td` is the single source of every request, response and notification type. Field names are snake_case on both sides.

- Source positions are LSP `Location`s.
- Runtime identity travels as data (`runtime: "dotnet"`), never as a type distinction.
- Sizes are bytes, durations are seconds, and percentages are 0–100.

### [PROF-WIRE-GEN] Generation

`scripts/typediagram/generate.mjs` emits:

- the Rust types, `crates/lsp-profiler/src/wire_generated.rs` ([PROF-WIRE-GEN-RUST]);
- the TypeScript types, `packages/lsp-profiler-ui/src/wire-generated.ts` ([PROF-WIRE-GEN-TS]).

Comments directly above a type, variant or field become doc comments on both sides ([PROF-WIRE-GEN-DOCS]). Generated files are never edited by hand. A build fails if they are stale.

#### [PROF-WIRE-PACKAGED] Published crate build

A crates.io tarball has no workspace, so the generator is absent. `lsp-profiler` packs the generated `src/wire_generated.rs` and its LICENSE through the crate's `include`. `build.rs` runs the generator when `scripts/typediagram/generate.mjs` exists and otherwise requires the packed model, failing with a precise error if it is missing.

#### [PROF-WIRE-GEN-RUST] Rust emission

Serde structs and externally tagged enums.

#### [PROF-WIRE-GEN-TS] TypeScript emission

Readonly interfaces and discriminated unions. Each union member carries its variant's doc, and a member with fields lists them one per line, each readonly and documented, as the Rust variant does.

#### [PROF-WIRE-GEN-DOCS] Doc comments

A comment block resets at each blank line, so only the block touching a declaration documents it.

### [PROF-WIRE-METHODS] Command registry

`docs/models/profiler-methods.json` names every operation and error code once. Generation emits both as constants for both languages.

The command ID of an operation is `<prefix>.lspProfiler.<area>.<action>`, for example `sharplsp.lspProfiler.cpu.start`.

- The host sets `<prefix>` ([PROF-HOST-CONFIG]). Two servers in one editor can therefore never register the same command.
- The UI library's user-facing commands use `<prefix>.profiler.*` ([PROF-UI-IDS]). Those never collide with server commands, which LSP clients auto-register.

## [PROF-RUNTIME] Runtimes and capabilities

A `Runtime` is one language's set of profiling tools:

- `id` and `display_name`;
- `classify(candidates)` recognises its processes ([PROF-PROCESSES]);
- `frame_filter()` removes its plumbing frames ([PROF-AGGREGATION-SCAFFOLD]);
- `cpu()` returns an optional `CpuBackend`;
- `memory()` returns an optional `MemoryBackend`.

`info()` reports a `RuntimeInfo` with:

- `CpuCapabilities`: `live_progress`, `line_level`, `native_frames`, `cooperative`;
- `MemoryCapabilities`: `mode`, `allocation_sites`, `references`, `objects_by_type`, `gc_collect`.

The UI library derives every enabled action, column and empty state from these flags. A runtime without a capability makes the matching UI absent, not disabled-and-broken.

### [PROF-CPU-BACKEND] CPU backend

`attach(&SamplerConfig) -> SamplerHandle` starts a tool and returns a channel of `SampleBatch`es.

- A batch is one sampling tick: every thread's leaf-first stack, plus an optional `weight_secs` when ticks are not evenly spaced.
- `SamplerHandle::stop` signals the tool and waits up to the handle's finish timeout. That timeout covers tools that symbolize after stopping.
- `cooperative_script` is the optional debuggee-side sampler of [PROF-CPU-COOPERATIVE].

### [PROF-MEMORY-BACKEND] Memory backend

Each step (`start`, `snapshot`, `diff`, `references`, `objects_by_type`, `gc_collect`, `stop`) returns a `MemoryAction`, either:

- `Evaluate { script, output_marker }` in courier mode, whose output comes back through `parse`; or
- `Payload(MemoryPayload)` in direct mode.

Payloads are neutral: `Ack`, `Snapshot`, `Diff`, `Compare`, `Gc`, `Refs`, `Objects`.

A runtime that captures snapshots but cannot diff natively returns `Compare(snapshot)`. The core then computes the diff against the session baseline ([PROF-MEMORY-COMPARE]).

## [PROF-SERVICE] Service

`ProfilerService::new(runtimes, config, events)` is the whole server-side surface.

- It dispatches every [PROF-WIRE-METHODS] operation.
- It owns the CPU and memory session managers.
- It sends server-to-client traffic through the host's `ProfilerEvents`: progress, diagnostics changes and messages.
- `shutdown()` stops every session and terminates every tool process. Hosts call it from their LSP `shutdown` handling.

`ProfilerConfig` carries:

- the command prefix;
- the session cap, which counts CPU and memory sessions together;
- diagnostic branding ([PROF-DIAGNOSTICS-CODES]);
- hotspot thresholds ([PROF-AGGREGATION-THRESHOLD]);
- the artifact output directory.

## [PROF-PROCESSES] Process discovery

The `processes` command reads the OS process table once (`sysinfo`), with no elevation. It offers every candidate to every runtime's `classify`. Each result is a `ProcessInfo` containing:

- `pid`, `ppid`, name and executable;
- the entry (script or assembly);
- the runtime and its version;
- CPU, the physical memory the OS charges the process, and its resident set ([PROF-PROCESSES-MEMORY]);
- user, launcher, workspace membership;
- whether elevation is needed;
- `attachable`, and the reason when it is not.

Attachable processes sort by CPU, and non-attachable ones sort last.

### [PROF-PROCESSES-SINGLE-FLIGHT] One enumeration per burst

Reading the process table takes most of a second. A `processes` request that arrives while an enumeration with the same `workspace_roots` is in flight joins it and gets the same list; it never takes a list that finished before it arrived. The service keeps one list at most, replaced by each enumeration. The enumeration logs its count at debug level. The UI library sends one request at a time per store: a poll tick, the refresh command or the explorer that finds a fetch in flight joins it.

### [PROF-PROCESSES-SCOPE] Scope

Every process a runtime recognises is returned. Workspace membership and debugger plumbing are display attributes, not filters. Logs record counts only, never argv or user names.

### [PROF-PROCESSES-MEMORY] Memory

Each process carries two memory figures, never one ambiguous one.

`physical_memory_bytes` is the physical memory the OS charges the process, the figure its own tools show. It is the figure the UI leads with.

| Platform | Figure |
|---|---|
| macOS | physical footprint (`ri_phys_footprint` from `proc_pid_rusage`), as Activity Monitor shows |
| Linux | resident plus swapped (`VmRSS` + `VmSwap`) |
| Windows | private commit (`PrivateUsage`) |

It is absent when the platform figure cannot be read (the process exited, access is denied, or the platform has none). It is never filled with the resident set.

`resident_memory_bytes` is the resident set size (RSS): the pages in RAM right now. It is not physical memory. It understates a long-running process, because pages the kernel has compressed or swapped out leave it. The UI shows it only labelled as the resident set ([PROF-UI-PROCESSES]).

### [PROF-PROCESSES-KILL] Kill

The `kill` command terminates a process only when a registered runtime recognises it. A PID that names no process is `PROCESS_NOT_FOUND`; a live process no runtime recognises is `UNSUPPORTED_RUNTIME`, so `kill` can never reach the editor or any other unprofilable process. A whole tree is killed on Windows. The UI asks for confirmation before sending it ([PROF-UI-PROCESSES]).

## [PROF-CPU] CPU profiling

### [PROF-CPU-START] Start

`cpu.start { pid, runtime?, sample_rate?, include_native?, duration?, preset? }`:

1. Resolves the runtime: the one named, or the first whose `classify` accepts the PID.
2. Attaches its CPU backend.
3. Returns `{ session_id, pid, runtime, runtime_version, started_at }`.

A second session on the same PID fails with `ALREADY_PROFILING`. A start beyond the session cap fails with `OTHER`, and the message lists the active sessions. The same cap applies to `memory.start`. A missing PID is invalid: discovery is always explicit.

### [PROF-CPU-PRESETS] Presets

Named presets fill unset parameters: sample rate, native frames and duration. Explicit parameters always win.

### [PROF-CPU-STOP] Stop

`cpu.stop { session_id }` stops the backend, drains every batch, aggregates, exports ([PROF-EXPORT]), publishes diagnostics ([PROF-DIAGNOSTICS-CPU]) and returns the `ProfileReport`.

### [PROF-CPU-SNAPSHOT] Snapshot

`cpu.snapshot { session_id }` returns the same report shape for the data so far, without ending the session. A backend that buffers recording segments acknowledges a snapshot barrier only after delivering the samples recorded before the request. The session drains samples while awaiting the bounded barrier; a failed or timed-out barrier returns an error rather than a stale report.

### [PROF-CPU-SESSIONS] Sessions

`cpu.list` returns every active session with its ID, PID, runtime, version, start time, sample count and duration. A `duration` on start ends the session automatically. Its report is kept for the next `stop` or `list`.

A session has ended when its duration elapsed or its producer finished, for example because the target exited. Ended sessions nobody stops are bounded: when a new session starts, all but the newest eight ended sessions leave the manager, so neither their profile data nor a dead PID's "already profiling" entry outlives them. The live-progress notifier holds only a weak reference to the service, so it never keeps a dropped service alive.

Recording operations serialize per session. A snapshot barrier releases the session registry before waiting, so another session's controls and progress remain available. A stop control does not wait for the recording lock before signalling its producer; stopping retires the recording exactly once, and a previously cloned request cannot resurrect it.

### [PROF-CPU-PROGRESS] Live progress

While a session runs, the service holds a work-done progress for it.

- Begin: "Profiling `<name>` (PID n)".
- A report each second gives the elapsed time, plus the sample count and top function when the backend has `live_progress`.
- The top function is the one with the most self samples, ties broken by name. Ranked by inclusive samples, the root of every whole stack would always win.
- Cancelling the progress stops the session exactly as `cpu.stop` would. Its report is then delivered to the UI through `cpu.list`, and published as diagnostics.

### [PROF-CPU-REPORT] Report

A `ProfileReport` contains the session, PID, runtime, duration, total and user samples, the sample rate, and:

- hot functions: inclusive and self share, ordered by inclusive share, then self share, then name;
- hot lines;
- artifacts.

Diagnostics are not part of the report. They reach the editor only through LSP ([PROF-DIAGNOSTICS]). The same holds for `MemoryResult`.

### [PROF-CPU-COOPERATIVE] Cooperative sampling

When the target cannot be attached from outside, the editor injects the runtime's `cooperative_script` at a debug pause. Today that case is macOS without the elevated helper, for a runtime that advertises `cooperative`. A runtime that samples itself, such as one reading a runtime event stream, attaches to a debug-launched program on every platform, once the debuggee reports its process.

The script appends ticks to a minted file, framed one JSON array per line:

`[[thread_id, active, [[file, line, name], …]], …]`

`cpu.cooperativeAttach` tails the file into the normal aggregator. Stopping writes a sentinel and removes the file. Cooperative stacks have no native frames.

## [PROF-SAMPLE] Samples

A `ThreadSample` is a thread ID, an optional name, an active flag and leaf-first `StackFrame`s. A frame has a name, an optional location and an optional module.

### [PROF-SAMPLER] Sampler plumbing

`SamplerHandle::channel(pid, runtime_version, finish_timeout)` gives a backend its parts:

- a sink: a bounded sender plus a stop flag;
- a done signal;
- the handle the session keeps.

Dropping the handle stops the backend.

## [PROF-AGGREGATION] Aggregation

### [PROF-AGGREGATION-STRUCTS] Data

`ProfileData` holds, per file:

- line hits;
- function totals and self counts.

It also holds the total and per-thread tick counts, deduplicated frames, thread names, and per-thread stacks with their weights for export.

### [PROF-AGGREGATION-LOGIC] Logic

Each tick adds one to `total_samples`. A retained thread stack increments each distinct line and function at most once per tick, across every thread's stack, so neither recursion nor a frame every thread shares (a runtime's thread entry point) pushes a share past 100%. The leaf increments self time, also once per tick. Idle threads count only when `include_idle` is set.

Every tick has a weight: the time it stands for, from `weight_secs`, otherwise `1 / sample_rate`. A weight that is not a positive, finite duration counts as `1 / sample_rate`. **Shares are time, not tick counts**: the summed weight of the ticks credited to a line or function, over the summed weight of the ticks that retained at least one stack (counted by `user_samples`). A loaded machine slows the sampler, so equal times can get unequal tick counts; the weights keep their shares equal. Rankings order by share. The `samples` fields stay tick counts.

### [PROF-AGGREGATION-SCAFFOLD] Runtime filtering

The runtime's `FrameFilter` removes plumbing frames at ingest: interpreter bootstrap, debugger, and the sampler itself. A thread left with only plumbing is dropped. Filtering decides on frame identity (module and path segment), never on substrings of user paths.

### [PROF-AGGREGATION-THRESHOLD] Thresholds

By default a line is hot at 1% and a function at 2%. Each file gets at most 20 diagnostics. All three are configurable.

## [PROF-EXPORT] Exports

On stop, the service writes three files to the output directory:

- speedscope JSON ([PROF-EXPORT-SPEEDSCOPE]);
- a self-contained flame-graph SVG ([PROF-EXPORT-FLAMEGRAPH]);
- a V8 `.cpuprofile` ([PROF-EXPORT-CPUPROFILE]).

An export failure fills `export_error` and never fails the report. The `openArtifact` command opens a file through `window/showDocument`.

Every artifact is named `lsp-profiler-<id>.<extension>`. After each write, the output directory keeps only the newest 32 profiler artifacts of that extension (`.speedscope.json`, `.svg`, `.cpuprofile`, `.heapprofile`); files it did not write stay.

### [PROF-EXPORT-VALIDATE] Validation

A profile is refused for export when any of these holds:

- it has zero samples;
- a weight is non-finite or negative;
- a frame index is out of range;
- samples and weights are mismatched.

One guard protects every format.

### [PROF-EXPORT-SPEEDSCOPE] Speedscope

- Frames are deduplicated by name, file and line.
- Leaf-first stacks become root-first samples.
- Each thread becomes a profile, with tick weights.

### [PROF-EXPORT-FLAMEGRAPH] Flame graph

`inferno` renders collapsed stacks to SVG.

### [PROF-EXPORT-CPUPROFILE] V8 CPU profile

The node tree, samples and time deltas, readable by the editor's built-in profile viewer.

## [PROF-DIAGNOSTICS] Diagnostics

The service turns reports and memory results into LSP `Diagnostic`s:

- on a range at the reported line;
- with `source` set to the configured branding;
- with a stable `code`;
- with typed `data` carrying the numbers and the action targets for [PROF-LSP-ACTIONS].

It keeps the current set per URI and tells the host which URIs changed. The host merges them into its own publication ([PROF-HOST-DIAGNOSTICS]). Clearing a session clears its diagnostics.

### [PROF-DIAGNOSTICS-CPU] CPU diagnostics

Hot lines and hot functions with a location become `Hint` diagnostics carrying their share.

### [PROF-DIAGNOSTICS-MEMORY] Memory diagnostics

Memory findings carry their sizes and counts:

- large allocation sites are `Information`;
- growth is `Information`;
- suspected leaks are `Warning`;
- a definite cycle is `Warning`.

A site with no location produces no diagnostic, but still appears in the UI.

### [PROF-DIAGNOSTICS-CODES] Codes

Codes are `<code_prefix>-PROF-LINE`, `-PROF-FUNC`, `-MEM-ALLOC`, `-MEM-GROWTH`, `-MEM-LEAK` and `-MEM-CYCLE`. The prefix comes from the host's `DiagnosticStyle`.

## [PROF-MEMORY] Memory profiling

### [PROF-MEMORY-MODE] Modes

Runtimes use one of two modes:

- **Courier.** The language server cannot reach the heap itself. Each step returns `MemoryStep::Evaluate`:
  1. the UI evaluates the script in the paused debuggee through DAP;
  2. the UI collects output until `output_marker` appears;
  3. the UI posts the output to `memory.ingest`.

  The server never owns a DAP connection.
- **Direct.** The runtime captures the data itself from the PID. Steps return `MemoryStep::Completed` immediately. A direct runtime reads the live heap, which it cannot do while a debugger holds the program paused, so the UI refuses a direct step on a paused debuggee and says to continue. "Run & Track Memory" starts tracking once the debuggee reports its process, with no pause, and takes a baseline snapshot so the run always has a result. When the tracked program ends, its last snapshot opens.

### [PROF-MEMORY-SESSION] Sessions

`MemorySessionManager` owns per-session state: the runtime, the PID, the baseline snapshot, leak history and the timeline. Sessions are independent of CPU sessions.

A session leaves the manager through `memory.stop`, through eviction once more than 32 are open, or at service shutdown. Every path calls the backend's `stop`, so backend state such as heap graphs on disk goes with the session.

### [PROF-MEMORY-START] Start

`memory.start { pid, runtime?, traceback_depth? }` first requires a runtime to recognise the PID, with the same codes as `kill` ([PROF-PROCESSES-KILL]), so a refused start leaves no session behind. It then opens a session and returns:

- `{ memory_session_id, runtime, mode, step }`;
- `traceback_depth`, which defaults to 25;
- `max_sites`, which defaults to 50.

### [PROF-MEMORY-STEP] Steps

The `snapshot`, `diff`, `references`, `objectsByType`, `gcCollect` and `stop` commands each return a `MemoryStep`.

### [PROF-MEMORY-ONE-CAPTURE] One capture per process

A heap capture reads the whole managed heap and can need gigabytes. At most one memory step runs per target process at a time: a second `start`, `snapshot`, `diff`, `gcCollect`, `references` or `objects` step on that process, from the same session or another, waits until the first answers. A queued step is still ended by a stop ([PROF-MEMORY-STOP]). The per-process lock is removed when no step holds or awaits it, including when a queued step is cancelled. The UI library sends one memory operation at a time: a manual Snapshot, Compare, GC, References or Objects command that finds an operation in flight (manual or autopilot) is refused with a message and sends nothing.

### [PROF-MEMORY-STOP] Stop

A step can wait on its target indefinitely: a direct runtime reads the live heap, which a frozen, paused or dying program never yields. `stop` never waits on that. It first ends every step in flight on the session, the way cancellation does ([PROF-HOST-CANCEL]): the step's future is dropped, which terminates every tool it started and leaves the target running. Each such step answers `OTHER`, "memory session `<id>` stopped before the step finished". `stop` answers only once every one of them has answered, then the runtime releases the session (deleting any graphs it keeps) and the session closes. A step that arrives while the session is stopping is refused the same way; one that arrives after is an unknown session. Stopping one session never touches another's steps.

An editor tracking on a timer ([PROF-UI-AUTOPILOT]) relies on this: a capture still in flight when tracking stops answers at once, so it never holds the next session's captures back.

### [PROF-MEMORY-INGEST] Ingest

`memory.ingest { memory_session_id, output }` parses courier output with the runtime's `parse`. It scores the payload ([PROF-MEMORY-OUTCOME]) and returns a `MemoryResult`. These are errors:

- an unknown session;
- output with no recognised payload, reported with the delivered text quoted back.

### [PROF-MEMORY-OUTCOME] Outcomes

Scoring maps each payload to a `MemoryOutcome`:

- **Ack** → `Ack`.
- **Snapshot**:
  1. becomes the baseline;
  2. joins the timeline ([PROF-MEMORY-TIMELINE]);
  3. is exported ([PROF-MEMORY-HEAPPROFILE]);
  4. becomes an `Outcome::Snapshot` with the timeline and `trending_upward`.
- **Compare** is diffed against the baseline ([PROF-MEMORY-COMPARE]), then becomes the baseline. Scoring treats the resulting diff as **Diff**.
- **Diff** updates the leak streaks ([PROF-MEMORY-CONFIDENCE]) and becomes `Outcome::Diff` with its suspected leaks.
- **Gc**, **Refs** and **Objects** pass through.

### [PROF-MEMORY-COMPARE] Compare

Sites match by location when they have one, otherwise by type. The diff reports per-site growth in bytes and count, new and freed sites, and net, grown and freed totals.

### [PROF-MEMORY-CONFIDENCE] Leak confidence

| Evidence | Confidence |
|---|---|
| One growth | Low |
| Two consecutive growths, or one growth over 10 MiB | Medium |
| Three consecutive growths | High |
| An uncollectable cycle the runtime reports as such | Definite |

A non-growing diff resets that site's streak. Freed allocations count toward the freed and net totals only.

### [PROF-MEMORY-TIMELINE] Timeline

Every snapshot adds a `TimelinePoint`: elapsed time, current, peak and object counts. `trending_upward` is true when live bytes rose across the recent points.

### [PROF-MEMORY-HEAPPROFILE] Heap profile export

Each snapshot writes a V8 `.heapprofile` built from its sites and tracebacks, for the editor's built-in viewer. Runtime and debugger frames are filtered first.

## [PROF-ERRORS] Errors

| Code | Name | Meaning |
|---:|---|---|
| -32000 | `OTHER` | Session, export or backend failure |
| -32001 | `PROCESS_NOT_FOUND` | No such process, or it exited before attach |
| -32002 | `UNSUPPORTED_RUNTIME` | No registered runtime recognises the process, or it exposes no diagnostics endpoint |
| -32003 | `PERMISSION_DENIED` | Attaching needs privileges the server does not have; the message says how to grant them |
| -32004 | `ALREADY_PROFILING` | The PID already has a CPU session |
| -32005 | `ATTACH_FAILED` | Any other attach failure |
| -32006 | `TOOL_MISSING` | A required tool is not installed; the message says how to install it |
| -32602 | `INVALID_PARAMS` | Malformed parameters |
| -32800 | `RequestCancelled` | LSP cancellation ([PROF-HOST-CANCEL]) |

Every backend maps its tool's failures to these kinds. A tool's raw output is logged at `warn` only when it contains no file contents and no PII. It is never parsed to produce an error kind.

A backend decides `UNSUPPORTED_RUNTIME` for a live process with no diagnostics endpoint before any connection attempt, never by letting a connect timeout surface as `ATTACH_FAILED`.

## [PROF-HOST] Hosting in a language server

A host is any language server that embeds `ProfilerService`.

### [PROF-HOST-ROUTING] Routing

On `initialize`, the host adds:

- the profiler's command IDs to `executeCommandProvider.commands`;
- `ProfilerCapabilities` under `experimental.lspProfiler`.

It routes each `workspace/executeCommand` with its prefix to `ProfilerService` and maps errors to the [PROF-ERRORS] codes. Profiler requests never block the host's message loop.

### [PROF-HOST-DIAGNOSTICS] Diagnostics merging

`publishDiagnostics` replaces a URI's whole set. So when the service reports changed URIs, the host republishes each one with its own diagnostics plus the profiler's. Pull-model hosts include the profiler's diagnostics in `textDocument/diagnostic` and send `workspace/diagnostic/refresh`.

### [PROF-HOST-CANCEL] Cancellation

When a request is cancelled, the host drops its future. Every tool process a backend spawns is tied to that future: `kill_on_drop` plus process-tree cleanup. Dropping it therefore terminates the tool and leaves the target running. The response is `-32800`, and the next request works normally.

### [PROF-HOST-CONFIG] Configuration

The host builds `ProfilerConfig` from its own settings source: `workspace/configuration` section `<prefix>.profiler`, or its config file. That covers the command prefix, the diagnostic prefix and source, the thresholds, the output directory and each runtime's tool paths.

### [PROF-HOST-LIFECYCLE] Lifecycle

Sessions live in the host process. They survive anything else the host restarts, such as sidecars or analysis workers, and end on `shutdown` or `exit`.

## [PROF-UI] UI library

`packages/lsp-profiler-ui` is the IDE half. It is one library for every runtime. An extension calls `activateProfiler(host)` and gets the full CPU and memory UI.

### [PROF-UI-HOST] Host injection

The library imports no editor API statically. The host passes in:

- the editor API object;
- the LSP client: `sendRequest` for executeCommand, `onProgress`, and the initialize result;
- the ID prefix and the display name;
- the languages it can run and profile: their editor IDs, and the names a message shows a user (`F#`, never `fsharp`);
- the debug types it may courier through.

The same code then runs in any VS Code-family editor and under test fakes.

### [PROF-UI-LIFETIME] Lifetimes

An editor session runs for days, so nothing the library keeps grows without a bound or outlives its owner (see lspkit's [memory lifetime rules](lspkit-spec.md#mem-lifetime-memory-lifetimes)):

- `ProfilerUi.dispose()` disposes everything `registerProfilerUi` created, the processes tree view and its provider (with the provider's poll and effects) included.
- A debug session's output buffer, stop-state and pending resume requests are dropped when the session terminates.
- The memory timeline and the autopilot's capture ledger keep their newest 120 entries, matching the core timeline.
- Heat and memory decoration types are keyed by colour. When the palette changes, the types for colours it no longer uses are disposed.
- `FileLogSink` is capped: past its byte limit it continues in `<path>.1`, so at most two capped files stay on disk. `dispose()` closes it.

### [PROF-UI-STATE] Reactive state

All state lives in `@preact/signals-core` signals in one store:

- processes;
- the CPU session and its last report;
- memory sessions and their results;
- UI preferences.

Views, decorations, context keys and the status item are effects over signals. A view never fetches on its own.

### [PROF-UI-IDS] IDs

Every view ID, command ID, context key, configuration section and webview type is `<prefix>.profiler.*`. Two hosts in one editor (for example SharpLsp and Osprey) coexist.

### [PROF-UI-CAPABILITIES] Capability gating

The library reads `experimental.lspProfiler`. A runtime without CPU shows no CPU action. Once the server has advertised its runtimes and none of them has memory, the Processes view pins no memory launch, and a host whose runtimes never track memory passes `memory: false` to the contributions generator, so its manifest declares no memory command, menu, launch link or autopilot setting. A direct-mode runtime shows no debug-session requirement. A runtime without `references` hides retention actions. A runtime's `display_name` labels its rows. A process row opens its `entry` in the editor only when its runtime advertises `source_entries`; an entry that is a binary or an assembly is never opened. The library never branches on a runtime ID.

### [PROF-UI-PROCESSES] Processes view

The processes view shows:

- one row per process: name or entry, PID, runtime and version, CPU, physical memory, and launcher, workspace and elevation hints;
- for an unattachable process, its reason;
- the active session's marker.

The row's memory figure is physical memory, labelled `physical`, and sorting by memory orders by it ([PROF-PROCESSES-MEMORY]). The tooltip lists `Physical memory` first, then `Resident set (RSS, not physical memory)`. When physical memory is unreadable the row shows the resident set labelled `RSS`, and the tooltip says physical memory is unavailable. No figure is ever labelled plain "memory".

Rows open grouped by runtime version. The group action cycles runtime version → executable → user → parent process → none, then back to runtime version.

Polling is visibility-scoped. Actions resolve an explicit item, then the current selection, and never guess a PID. Kill shows a modal naming the process and PID first.

### [PROF-UI-CPU] CPU results

The results panel shows:

- the summary;
- hot functions and hot lines, which navigate to their source;
- the inline flame-graph SVG, when within the size limit;
- the artifacts to open.

When samples exist but none landed in user code, the panel says the program ran too briefly to sample.

### [PROF-UI-HEATMAP] Heat tint

Source matching resolves filesystem symlinks on every platform, including macOS `/var` aliases and Windows junctions/short names. Windows keys fold case; other platforms preserve it. Missing source files fall back to a resolved path. Canonical keys are cached only for one decoration pass so later filesystem changes cannot leave stale matches.

The numbers come from LSP inlay hints and code lenses ([PROF-LSP-HINTS], [PROF-LSP-LENSES]). The library adds only what LSP cannot express:

- a background tint graded by share;
- CPU on one track, memory on another;
- controlled by a setting.

### [PROF-UI-MEMORY] Memory dashboard

The dashboard shows:

- the timeline chart;
- current, peak and object counts;
- top sites, labelled with the runtime's own type name when it reports one, which navigate to their source;
- the growth table of the last diff;
- suspected leaks with confidence and actions.

An induced GC reports the bytes it freed and any uncollectable objects. `collected` is runtime-defined ([PROF-MEMORY-OUTCOME]), so it is never shown as an object count.

Collection counts (`gc_generations`) and named generation sizes (`generation_sizes`, in bytes) are distinct metrics. Unsupported counts stay empty; the dashboard never presents generation bytes as counts. Generation sizes use the runtime's labels and human-readable byte units. Long type names wrap within the allocation table so Size and Objects remain visible in narrow editor panels.

Snapshot, compare, GC and stop are reachable from the dashboard, the processes view and, in courier mode, the debug toolbar.

Stop ends the server's session (`memory.stop`) before the UI forgets it, so a stopped session refuses every later step and its kept graphs are removed. A site or hot function with no location is listed by name and paints no line.

### [PROF-UI-REFGRAPH] Retention graph

The retention graph is a layered layout of a `RefGraph`: a node's row is its `depth`, its distance from the targets, so the roots sit on top and the targets along the bottom.

- node radius is logarithmic in size;
- targets, roots and cycles are distinct;
- a root is named by its label above its type, so a static field or an F# module value reads as written (`static sessions`);
- edge labels name the field;
- a row too tight to label each node names its type once, with a count (`40 × App.Session`);
- labels are fitted to their node's share of the row, ending in an ellipsis, so no two labels overlap;
- the canvas backing store is scaled by `devicePixelRatio` (one helper shared with the memory timeline and the flame graph), so it is sharp on Retina screens.

The type picker offers the server's ranked type names (the latest snapshot's top types) plus free text, so it is language-neutral. It never offers names taken from source text or from one language's builtins.

### [PROF-UI-AUTOPILOT] Autopilot

Autopilot runs interval capture (default 30 s) in either mode. With `autoSnapshotOnPause`, a courier runtime is also captured at each genuine debug pause. A direct runtime is never captured around a pause: its heap cannot be read while paused, and a read begun just after a Continue blocks at the next pause, so it is captured on the interval only, and a tick is skipped while the debugger holds the program paused ([PROF-MEMORY-MODE]). The UI reads pauses and resumptions off the host debug adapter's own messages. It reuses snapshot-then-compare and updates the open views in place. The first high-confidence leak in a session offers the retention graph once. The offer names the leak by its type and source line, as far as the runtime reported them, and never by an empty location; among equally confident leaks it offers one with a source line. The toast that opens tracking says what happens next in the runtime's own mode: a courier runtime is captured at each pause, and a direct runtime only while it runs, on the interval when that is on.

### [PROF-UI-WEBVIEW] Webview host

All panels share:

- one singleton-per-kind lifecycle;
- a nonce-gated CSP;
- `<`-safe JSON embedding;
- source-navigation routing;
- theme variables.

Palettes follow [PROF-UI-PALETTE], over editor theme surfaces and text.

### [PROF-UI-PALETTE] Host palettes

A host supplies CPU critical/hot/warm, memory critical/hot (optionally warm/cool), leak and success colors. The user can override these through `<host>.profiler.palette`; only six-digit hex colors are accepted. The fallback keeps the original orange/purple palette. SharpLsp supplies green; Osprey supplies olive/brown-green. Panels, sampled frames and editor heat consume the same resolved palette: no view draws an accent of its own, and a label names its metric, never a colour. A palette without a memory ramp ramps from its own memory colour. Text drawn on an accent, a flame-graph label or an active toggle, takes the ink readable on that accent, so a dark host palette keeps light text. Runtime frames retain their host-supplied source classification. Frame identity determines color rank, independently of input ordering. Scientific totals render immediately; a counter animation must never temporarily misstate a measurement. Short captures display milliseconds.

### [PROF-UI-SAMPLED] Interactive sampled profiles

The shared CPU panel consumes sampled Speedscope exports and renders a canvas with left-heavy and time-order layouts, zoom, pan, frame tooltips, substring search, reset and per-thread/fiber selection. Existing SVG previews and native trace exports remain available. A native host may supply its already-parsed model and runtime summary, including CPU/waiting counts, sample rate and dropped samples. Missing scheduling metadata is labelled as sample counts rather than fabricated CPU utilization. Each layout embeds at most 150,000 slabs, so a long recording of a deep program, whose stack changes below the root on every sample, still opens: the widest slabs are kept first and the shallowest among equal widths, which keeps every kept slab's parents, and the toolbar states how many narrow frames were not drawn, all of which remain in the Speedscope export. Osprey owns capture, symbolization, compiler invocation, cancellation and its source classification; the shared package owns rendering and interactions.

### [PROF-UI-DEBUG-LINK] Debugger selections

Watch/Variables actions carry the adapter's expression, type, value and session identity into shared profiler panels. Hosts with a custom variable tree can invoke the same command on selection. The reverse action adds the exact expression to Watch through VS Code's variable context. A selection from another session is rejected; resume and termination clear it. Type-retention navigation is offered only with a backend callback and is explicitly a type query, never a claim that a type uniquely identifies the selected object. Osprey's native heap backend is not supplied by this UI integration.

### [PROF-UI-CONTRACT] Shared VSIX contracts

The same `testing/webview-contract` module runs inside both SharpLsp and Osprey. It covers CSP, hostile payloads, memory/retention presentation, singleton handlers, theme support, host palettes and debugger selection boundaries. `testing/cpu-capture-contract` drives each host's real runtime capture and checks attribution, Speedscope/V8 exports, interactive controls and source navigation. Runtime-specific capture and debugger tests remain alongside these contracts; sharing UI tests is not proof of backend parity.

## [PROF-COURIER] Debuggee courier scripts

A runtime that advertises `cooperative`, or a memory mode that works inside the debuggee, supplies scripts the editor evaluates through the debug adapter. Their output is framed by `__LSPPROF_*` markers.

### [PROF-COURIER-PAYLOAD] Large payloads

A script hands a large payload back through a minted file that it publishes atomically, printing only the `__LSPPROF_MEM_FILE__<path>` marker. The editor reads the file once it is non-empty, deletes it and ingests the payload.

### [PROF-COURIER-INGEST] Ingest markers

The editor dispatches evaluated output by its marker.

### [PROF-COURIER-FINAL] Final snapshot

An exit hook in the debuggee writes one last snapshot, which the editor ingests when the debug session ends.

### [PROF-HELPER-PROTOCOL] Elevated helper protocol

The language server and the elevated macOS helper exchange newline-delimited JSON (`HelperCommand` / `HelperMessage`) over a Unix socket.

- The helper reports attach failures as a structured `AttachErrorKind` before it exits.
- EOF falls back to the helper's reaped exit status and stderr.

### [PROF-HELPER-SOCKET] Helper socket lifecycle

The server binds the socket before spawning the helper and accepts one stream. It forwards sample batches into the normal sampler channel. Cleanup removes the socket and the helper.

## [PROF-TESTING] Testing

- Every backend is tested against a real target process that the backend's own repo owns ([PROF-ADAPTERS-EXTERNAL]). The language-neutral layers here are tested against the mock runtimes in `crates/lsp-profiler` and the mock server in `packages/lsp-profiler-ui`.
- Every test asserts a specific outcome. A call that only proves something returned is not a test.
- The UI library is tested inside VS Code against a mock language server that speaks the wire (`packages/lsp-profiler-ui/src/test/host`): command registration and advertisement, manifest contributions, settings, reactive state and gating, the processes panel, webview CSP and theming, decorations. Server-backed flows (CPU attach to a live process, heap snapshot and diff, retention graph, induced collection, autopilot) are tested in each host's extension suite against that host's real targets; SharpLsp's are `profiler-cpu-e2e.test.ts` and `memory-e2e.test.ts` against `ProfileTarget` and `ProfileLeakTarget`.
- [PROF-LSP] conformance is tested at the host boundary:
  - commands are advertised;
  - diagnostics merge with the host's own;
  - progress begins and ends;
  - cancellation returns `-32800` and leaves the target alive.
- Coverage is measured per crate and per package. Thresholds live in `coverage-thresholds.json` and only ratchet up.

## [PROF-SCOPE] Scope

| Capability | Status in this spec |
|---|---|
| CPU sampling, line-level hotspots, exports | Required |
| Heap snapshots, compare, leak confidence, retention graph, objects by type, GC | Required |
| LSP-native surfacing ([PROF-LSP]) | Required |
| One UI library for every runtime | Required |
| Language runtimes | Out of scope: each lives in its language server ([PROF-ADAPTERS-EXTERNAL]) |
| Native (Rust/C/C++) runtime | Not yet specified |
| Live runtime metrics (GC rate, allocation rate, thread pool, exceptions) | Not yet specified: a neutral `metrics` capability is needed before any runtime ships one |
| Opening recorded captures (`.nettrace`, dumps) without a live process | Not yet specified: a neutral `import` command, so recorded files reuse the live pipeline |
| Inspecting one object's fields | Not yet specified |
| Allocation sites (sampled allocation stacks) | Not yet specified |
