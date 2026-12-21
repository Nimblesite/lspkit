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
| [`lspkit`](https://crates.io/crates/lspkit) | `EngineApi` and its types, plus the `config`, `vfs` and `sidecar` modules. |
| [`lspkit-server`](https://crates.io/crates/lspkit-server) | JSON-RPC LSP server scaffolding on `lsp-types`: capabilities, dispatch, URIs, diagnostics, progress, cancellation and live file watching. |
| [`lsp-profiler`](https://crates.io/crates/lsp-profiler) | Language-neutral CPU and memory profiler for language servers. |
| [`lsp-verify`](https://crates.io/crates/lsp-verify) | Formal verification for language servers: Muro and Lean 4 adapters. A result counts as proved only when the kernel checked it and its axioms were audited. |

{% shots "sharplsp-processes", "sharplsp-results" %}

## Features

| Crate | Feature | Adds |
|---|---|---|
| `lspkit` | `treesitter` | Tree-sitter parsing helpers. |
| `lspkit` | `tracing-setup` | A ready-made `tracing` subscriber. |
| `lspkit-server` | `mcp` | The MCP adapter over the same engine. |
| `lspkit-server` | `pull` | Pull-based incremental analysis with salsa. |

## Editor packages

[`@nimblesite/lsp-profiler-ui`](https://www.npmjs.com/package/@nimblesite/lsp-profiler-ui) is the VS Code UI for the profiler: processes, CPU heat map, flame graph, memory dashboard and retention graph. It also carries Debug Adapter Protocol glue for extension tests.

```sh
npm install @nimblesite/lsp-profiler-ui
```

[`@nimblesite/lsp-verify-ui`](https://www.npmjs.com/package/@nimblesite/lsp-verify-ui) is the VS Code UI for `lsp-verify`: Proof Explorer, file badges and status bar.

```sh
npm install @nimblesite/lsp-verify-ui
```

{% shots "sharplsp-memory", "osprey-flamegraph" %}
