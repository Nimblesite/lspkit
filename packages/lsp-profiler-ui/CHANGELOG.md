# Changelog

## Unreleased

- Proof Explorer: a proof with no code link shows its project beside its system. `ProofTreeNode.system` is now `origin`.
- The formal verification UI (Proof Explorer, file badges, gutter icons, status bar) ships here as the `verify` export, driven by `lspkit_server::verify`. There is no separate `@nimblesite/lsp-verify-ui` package.
- `vscode-languageclient` 11 is a supported peer (`^9.0.1 || ^10.1.0 || ^11.0.0`); the package builds and tests against 11.0.0.

- Changing the profiler palette no longer leaves the previous colours' decoration types allocated.
- `ProfilerUi.dispose()` now disposes the processes tree view and its provider, including the provider's poll and effects.
- DAP output, stop-state and pending resumes for a debug session are dropped when the session terminates.
- The memory timeline and the autopilot capture ledger keep their newest 120 entries.
- `FileLogSink` gains `dispose(): Promise<void>` and caps its log: past an optional byte limit (8 MiB by default) it continues in `<path>.1`, so at most two capped files stay on disk.
- lspkit no longer ships a .NET engine or profiler fixtures. Language runtimes, engines and fixtures live in each language server's repo; SharpLsp owns the .NET ones.

## 0.4.0

### Breaking

These functions now return a `Promise` and must be awaited:

- `buildFlamegraphHtml(result)` now returns `Promise<string>`.
- `applyProfileDecorations(result)`, `applyMemoryDecorations(result)` and `applyLeakDecorations(result)` now return `Promise<void>`.
- `removeTestDir(dir)` (from `testing`) now returns `Promise<void>`.

A caller that does not await them gets a pending `Promise` instead of the HTML string, or runs ahead before the decorations are applied or the directory is removed.
