# lsp-verify Implementation Plan

**Spec:** [LSP-VERIFY-SPEC.md](../specs/LSP-VERIFY-SPEC.md) · **Issue:** [lspkit#82](https://github.com/Nimblesite/lspkit/issues/82)

## Phase 1 — Proofs, Wire Model & Conformance Table

- [x] Prove `Verdict`, `UnknownReason`, `Freshness`, `classifyObligation`, `aggregateVerdicts`, `aggregateFreshness`, `isEffectiveProved`, `applyResult`, and `markStaleOnEdit` in `proofs/VerificationState.lean` ([LSP-VERIFY-PROOFS])
- [x] Emit `docs/models/verification-state-conformance.json` directly from Lean (`proofs/VerificationStateTable.lean`) covering all 32 `classifyObligation` inputs and all verdict/freshness multisets up to size 3 ([LSP-VERIFY-PROOFS])
- [x] Declare `docs/models/verify.td` and `docs/models/verify-methods.json` with `Verdict` separate from `Freshness` and extend `scripts/typediagram/generate.mjs` to emit `crates/lsp-verify/src/wire_generated.rs` and `packages/lsp-verify-ui/src/wire-generated.ts` ([LSP-VERIFY-WIRE])

## Phase 2 — Rust `crates/lsp-verify` Engine & v1 Adapters

- [x] Implement `crates/lsp-verify` core (`state.rs`, `error.rs`, `commands.rs`, `backend.rs`, `process.rs`, `service.rs`, `lsp.rs`) with `lspkit::path`, RAII eviction on `forget_document`/`clear`, and `build.rs` wire generation ([LSP-VERIFY-INVARIANTS], [LSP-VERIFY-LIFETIMES])
- [x] Implement Rust conformance test against Lean-emitted `docs/models/verification-state-conformance.json` (32 classify rows + all permutations of 220 verdict multisets + 20 freshness multisets + 27 effective-proved rows) ([LSP-VERIFY-PROOFS])
- [x] Implement **Muro** adapter (`v0.28.23` `muro check --json` `muro.check/v1`, party `relatedInformation`, `muro emit --backend fsharp-test / csharp-test / lean`, `MURO_NO_UPDATE_CHECK=1`, DisplayName origin parsing) ([LSP-VERIFY-ADAPTER-MURO])
- [x] Implement **Lean 4** batch adapter (`lean --json`, `sorry`/`admit`/axiom soundness audit, real `lean` binary E2E tests) ([LSP-VERIFY-ADAPTER-LEAN])
- [x] Add `crates/lsp-verify` to workspace `Cargo.toml`, `coverage-thresholds.json`, and spec-citation checks; pass `cargo clippy -- -D warnings`, `cargo test`, and leak regression tests ([LSP-VERIFY-TESTING])

## Phase 3 — TypeScript `@nimblesite/lsp-verify-ui` Package

- [x] Implement `packages/lsp-verify-ui` (TypeScript 7 + `oxlint --type-aware` + `@preact/signals-core`): `paths.ts`, `store.ts`, `host.ts`, `explorer.ts`, `decorations.ts`, `status.ts`, consuming `wire-generated.ts` directly with zero model duplication ([LSP-VERIFY-UI])
- [x] Add Mocha unit tests for `paths.ts`, `store.ts`, freshness staleness retirement, model-only labeling, Proof Explorer tree, and badge derivation ([LSP-VERIFY-TESTING])
- [ ] Publish `lsp-verify` to crates.io and `@nimblesite/lsp-verify-ui` to npm via `release.yml` so SharpLsp consumes published versions ([LSP-VERIFY-BOUNDARY])

## Deferred (Post-v1)

- [ ] Additional language-neutral prover adapters: Rocq/Coq (`coq-lsp`), Dafny (`dafny verify` + counterexamples), F\* (`fstar.exe --ide`) ([LSP-VERIFY-DEFERRED])
- [ ] Interactive tactic frontier stepping, query console, Muro protocol trace stepper (`muro trace`) and hole synthesis (`muro fill`), and full 5-tab Proof Workbench webview ([LSP-VERIFY-DEFERRED])
