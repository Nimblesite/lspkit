# Profiler plan

**Spec:** [LSP-PROFILER-SPEC.md](../specs/LSP-PROFILER-SPEC.md)

**Goal:** one profiler for every lspkit language server. Each runtime crate (the CLR today; Python, Dart and Rust later) gets the same CPU and memory profiling through the same Rust layer, wire and UI library. SharpLsp is the first consumer. Python is parked.

Finished items are deleted, not ticked; `git log` holds the history. Last verified **2026-12-01**.

## LSP-native protocol [PROF-LSP]

- [ ] Positions become LSP `Location`s with zero-based lines [PROF-WIRE]. The wire still carries 1-based `file` + `line`; the UI library's adapter is the one place that reads them.
- [ ] Diagnostics [PROF-DIAGNOSTICS]: a service-side store, a `publishDiagnostics` merge on the host [PROF-HOST-DIAGNOSTICS] (it replaces a URI's whole set) and a `diagnostics_changed` event. Today they ride inside `ProfileReport` / `MemoryResult`.
- [ ] Work-done progress [PROF-CPU-PROGRESS] replaces the `lspProfiler/cpu/progress` notification.
- [ ] `ProfilerService::{inlay_hints, code_lenses, code_actions}` [PROF-LSP-HINTS], [PROF-LSP-LENSES], [PROF-LSP-ACTIONS]; then the UI's numeric line decorations become inlay hints [PROF-UI-HEATMAP].
- [ ] `openArtifact` through `window/showDocument` [PROF-EXPORT]. The UI opens artifacts itself today.
- [ ] Session cap in `ProfilerConfig` [PROF-CPU-START]. SharpLsp's `max_concurrent_sessions` setting is read but not enforced until this lands.
- [ ] `GcResult` reports real collection counts; `collected` is still 1/0 for "a collection was observed".
- [ ] Host-boundary tests [PROF-TESTING] for diagnostics merging and progress begin/end, once those land.

## .NET engine and runtime [PROF-DOTNET]

- [ ] Packaging: framework-dependent publish output, a size budget and licence notices for the bundled packages. SharpLsp copies the engine's `bin/Release` directory beside its server binary today.
- [ ] Windows validation of the heap snapshot and symbolization. macOS runs locally and Linux runs in CI; Windows has no CI job.

## UI library [PROF-UI]

- [ ] Port SharpLsp's retention-graph extras onto the neutral `RefGraph` [PROF-UI-REFGRAPH]: nested expansion, filters, SVG/PNG export and the browser harness. Sources are in SharpLsp's history (`src/editors/vscode/src/profiler-graph*.ts`, `profiler-graph-webview.mts`).
- [ ] The VS Code suites under `src/test` keep 60-odd functions over 20 lines, mostly suite bodies that share setup state. Hoist each test into a named function, threading that state explicitly. Production modules and `src/testing` are already within the limits.

## SharpLsp parity

Tracked in SharpLsp's `docs/plans/PROFILER-PLAN.md`, section "Migration to lsp-profiler".

- [ ] Decide and specify before a SharpLsp release: live counters (`metrics`), opening a recorded `.nettrace` (`import`), object field inspection (`inspect`), keeping a dump for external tools.

## Parked runtimes

- [ ] **Python** (`crates/lsp-profiler-python`, helper as its `[[bin]]`): excluded from the workspace, no `lib.rs`; 78 legacy `PROFILE-*` citations to rename; must adopt the stop-drain and the executeCommand mapping. Before un-parking, replace the console-marker results of the cooperative CPU path and the memory courier (`__LSPPROF_*`), which [PROF-INVARIANTS] forbids.
- [ ] **Basilisk** has no profiler until it is rewired onto this library and the Python runtime.
- [ ] **Dart, Rust/native**: not specified [PROF-SCOPE]. Each is one crate implementing `Runtime`.
