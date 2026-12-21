---
layout: docs.njk
title: Crates.
description: What each published crate and package provides.
eleventyNavigation:
  key: Crates
  order: 3
---
<!-- [WEB-CONTENT] -->
| Crate | What it gives you |
|---|---|
| [`lspkit`](https://crates.io/crates/lspkit) | `EngineApi` and its types, plus the `config`, `vfs`, `sidecar`, `treesitter` and `tracing_setup` modules. |
| [`lspkit-server`](https://crates.io/crates/lspkit-server) | JSON-RPC LSP server scaffolding on `lsp-types`: capabilities, dispatch, URIs, diagnostics, progress, cancellation, live file watching, the MCP adapter, salsa pull diagnostics and `verify`: formal verification with Muro and Lean 4 adapters, where a result counts as proved only when the kernel checked it and its axioms were audited. |
| [`lsp-profiler`](https://crates.io/crates/lsp-profiler) | Language-neutral CPU and memory profiler for language servers. |

{% shots "sharplsp-processes", "sharplsp-results" %}

## No feature flags

Every module is always compiled in. lspkit has no cargo features, so there is nothing to turn on: configure behaviour through settings and TOML instead.

## Editor packages

[`@nimblesite/lsp-profiler-ui`](https://www.npmjs.com/package/@nimblesite/lsp-profiler-ui) is the VS Code UI for the profiler: processes, CPU heat map, flame graph, memory dashboard and retention graph. It also carries Debug Adapter Protocol glue for extension tests and, under `verify`, the formal verification UI: Proof Explorer, file badges and status bar.

```sh
npm install @nimblesite/lsp-profiler-ui
```

{% shots "sharplsp-memory", "osprey-flamegraph" %}
