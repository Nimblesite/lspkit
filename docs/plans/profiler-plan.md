# Profiler plan

**Spec:** [LSP-PROFILER-SPEC.md](../specs/LSP-PROFILER-SPEC.md)

**Goal:** one profiler for every lspkit language server. Each language server's own runtime adapter ([PROF-ADAPTERS-EXTERNAL]) gets the same CPU and memory profiling through the same Rust layer, wire and UI library. SharpLsp (.NET) and Osprey (native) are the consumers.

Finished items are deleted, not ticked; `git log` holds the history. Last verified **2026-12-01**.

## LSP-native protocol [PROF-LSP]

- [ ] Positions become LSP `Location`s with zero-based lines [PROF-WIRE]. The wire still carries 1-based `file` + `line`; the UI library's adapter is the one place that reads them.
- [ ] Diagnostics [PROF-DIAGNOSTICS]: wire the host-side `publishDiagnostics` merge [PROF-HOST-DIAGNOSTICS] onto `ProfilerService::{diagnostics_for, all_diagnostics}` and `ProfilerEvents::diagnostics_changed` (service-side store landed; results still carry diagnostics during transition).
- [ ] Work-done progress [PROF-CPU-PROGRESS] replaces the `lspProfiler/cpu/progress` notification.
- [ ] `ProfilerService::{inlay_hints, code_lenses, code_actions}` [PROF-LSP-HINTS], [PROF-LSP-LENSES], [PROF-LSP-ACTIONS]; then the UI's numeric line decorations become inlay hints [PROF-UI-HEATMAP].
- [ ] `openArtifact` through `window/showDocument` [PROF-EXPORT]: server command + `ProfilerEvents::show_document` landed; switch the UI library from opening artifacts locally to calling the server command.
- [ ] `GcResult` reports real collection counts; `collected` is still 1/0 for "a collection was observed".
- [ ] Host-boundary tests [PROF-TESTING] for diagnostics merging and progress begin/end, once those land.

## UI library [PROF-UI]

- [ ] Port SharpLsp's retention-graph extras onto the neutral `RefGraph` [PROF-UI-REFGRAPH]: nested expansion, filters, SVG/PNG export and the browser harness. Sources are in SharpLsp's history (`src/editors/vscode/src/profiler-graph*.ts`, `profiler-graph-webview.mts`).
- [ ] The VS Code suites under `src/test` keep 60-odd functions over 20 lines, mostly suite bodies that share setup state. Hoist each test into a named function, threading that state explicitly. Production modules and `src/testing` are already within the limits.

## SharpLsp parity

Tracked in SharpLsp's `docs/plans/PROFILER-PLAN.md`, section "Migration to lsp-profiler".

- [ ] Decide and specify before a SharpLsp release: live counters (`metrics`), opening a recorded `.nettrace` (`import`), object field inspection (`inspect`), keeping a dump for external tools.

## Courier [PROF-COURIER]

- [ ] Replace the console-marker results of the cooperative CPU path and the memory courier (`__LSPPROF_*`), which [PROF-INVARIANTS] forbids, with structured results. Its only adapter (Python) was deleted with the move of adapters out of lspkit; delete the courier instead if no consumer adopts it.
