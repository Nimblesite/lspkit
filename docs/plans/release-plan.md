# Release plan

**Spec:** [CRATE-LAYOUT], [CRATE-RETIRE] and [Release & publishing](../specs/lspkit-spec.md#release--publishing) in [lspkit-spec.md](../specs/lspkit-spec.md). One-time setup and the release command live in [release-setup.md](../release-setup.md).

The consolidated three-crate layout ships through the tag-only `release.yml` (latest: `v0.10.2`). SharpLsp and Deslop consume `lspkit`, `lspkit-server` and `lsp-profiler` from crates.io. The .NET profiler adapter moved into SharpLsp ([CRATE-LAYOUT-NO-ADAPTERS]).

Finished items are deleted, not ticked; `git log` holds the history. Last verified **2026-12-01**.

## TODO

- [ ] Move Basilisk and lql-lsp-rust onto the consolidated crate paths (`lspkit::vfs`, `lspkit_server::live`, …).
- [ ] Retire `lspkit-vfs` [CRATE-RETIRE]: `cargo yank --version 0.0.1 lspkit-vfs`, plus a deprecation README pointing to `lspkit::vfs`. It is the last absorbed name still live on crates.io; the other five are deleted.

## Rollback

Neither registry allows deleting a version. On crates.io, `cargo yank --version X.Y.Z -p <crate>`. On npm, `npm deprecate <pkg>@X.Y.Z "<reason>"`. Then fix forward on `main` and tag a new patch.
