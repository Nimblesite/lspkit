<!-- agent-pmo:74cf183 -->
# LSP Toolkit — Agent Instructions

Reusable Rust components for building language servers, plus the shared CPU and memory profiler every Nimblesite language server mounts. Consumed by SharpLsp, Deslop and lql-lsp-rust, from crates.io and npm only. Spec: [docs/specs/lspkit-spec.md](docs/specs/lspkit-spec.md).

**Languages:** Rust and TypeScript 7 (`packages/`). **Build:** `make ci` · **Test:** `make test` · **Lint:** `make lint` · **Format:** `make fmt`. Repo-specific targets sit below the marker in the [Makefile](Makefile). Debug one test with `cargo test <name> -- --nocapture`.

## Workflow

- 🛑 **Never kill a VS Code process**, including browser-hosted instances.
- 🛑 **No git commands** unless the user asks; CI handles git. Never add `Co-Authored-By` or agent attribution.
- **Don't ask the user questions.** Use judgment, record assumptions, keep replies to a status line. Mark the one critical point with an emoji.
- **Subagents are illegal.** Delegate to `pi` agents (Kimi → GLM → DeepSeek, latest models). You own their output.
- **Use Too Many Cooks** for file locks and agent messaging when available.
- **Never weaken, bypass or narrow a CI gate**, threshold or timeout. A red check means the code is wrong.
- **Don't close GitHub issues** unless the user asks. Keep GitHub Actions spend minimal.
- **Release-only regime** ([REL-REGIME](docs/specs/lspkit-spec.md#release--publishing)). CI runs on PRs to `main` only; a push to `main` triggers nothing. Shipping happens only when a `v*` tag (or `gh release create vX.Y.Z`) runs `release.yml`, which publishes every crate and npm package via OIDC and deploys the website. A website-only change ships with `gh workflow run pages.yml` from `main`. Source versions stay `0.0.0-dev`.
- **Auto-memory is off.** Durable rules are reviewed changes to this file.
- **Clean up after yourself**: temporary files, build output, disk space.

## Code (every language)

- 🛑 **Config yes, feature flags never** ([CRATE-LAYOUT-NO-FEATURE-FLAGS]). Configuration that lets a user turn something **off** is 👍. A flag that keeps **backwards compatibility or legacy behaviour** alive is ❌: burn it with max prejudice, along with the old path, alias, shim or migration it guards. There is no backwards compatibility. Mechanically: no cargo `[features]`, `optional = true`, `#[cfg(feature = …)]`, `--features`/`--all-features`, runtime toggle that decides whether code exists; every module is compiled in and always on. ⚡ **Breaking the build is MANDATED**: change the code outright, let the compiler find every caller, fix them all in the same change. **Never** add a flag, shim or alias to keep things compiling. No `required-features` either.
- 🛑 **No new packages** ([CRATE-LAYOUT-NO-NEW-PACKAGES]). The workspace publishes exactly the crates and npm packages listed in the spec. New functionality becomes a module of an existing one (`lspkit_server::verify`, `@nimblesite/lsp-profiler-ui`'s `verify/`), never a new crate or npm name.
- **Zero duplication.** Run [Deslop](https://deslop.live/docs/for-ai/) `find-similar` before writing code (fused ≥ 0.85 → reuse) and `top-offenders` after. Move code, never copy it.
- **All lints on, all at error.** Never suppress a warning (`#[allow]`, `oxlint-disable`, `#pragma warning disable`); fix the code. A rule is off only with a written reason in its config.
- **No regex or string matching on code or structured data.** Use tree-sitter or a real parser.
- **Functional style.** `Result`/`Option` over exceptions and null, expressions over statements, pure functions, early returns.
- ⛔️ **Legacy code is ILLEGAL, and so is building on it**: code that does not match the specs, survives only for backwards compatibility, or is superseded by a newer path is deleted on sight. An agent that finds legacy code under the change it is making replaces or deletes that code FIRST, in the same change; it never adds a feature, fix, test or caller on top of it. Never copy it, wrap it, adapt to it or route around it ([CRATE-LAYOUT-NO-LEGACY]).
- ⛔️ **No half-baked features** ([CRATE-LAYOUT-NO-HALF-BAKED]): a feature is finished and proven, or it is **not in the PR**. This binds **new features and the UI exactly as it binds the core**. Every workflow is 🎂 caked in assertions on all visible state at each step, 🔀 caked in input permutations (valid, empty, malformed, missing tool, untrusted, cancelled, stale, repeated, odd paths, each OS), 📐 formally verified in `proofs/` with tests tying the code to the model (UI state included), and 🖥️ its UI is driven end to end: every command, button, prompt, dismissal and error path.
- ⛔️ **"Experimental" is BANNED** ([CRATE-LAYOUT-NO-EXPERIMENTAL]), with every synonym (beta, preview, unstable, work in progress), as a description of any feature, setting, command or API of ours. **It works, or it does not go into the PR.** Only exempt: the LSP protocol's own `experimental` capability field.
- **No placeholders or silent no-ops.** Silently broken code becomes an explicit error plus a failing test, reported to the user.
- **Files < 500 lines, functions < 20 lines.** Named constants, not literals.
- **Models are generated with [typeDiagram](https://typediagram.dev/docs/language-reference.html)**, never hand-written or committed.
- **Global state lives in one `state.rs` per crate** (or the language's equivalent).
- **Dependency versions stay in sync** across manifests, `.github/workflows/` and `.devcontainer/`. The Rust toolchain is pinned to one exact version (1.100.1, [DEPS-MSRV]) in `rust-toolchain.toml`, each workflow's `toolchain:` input, the devcontainer and `rust-version`, never `stable`. Every consumer language server pins the same version.
- **Structured logging only**: `tracing` (Rust), the package `logger` module (TypeScript), `Microsoft.Extensions.Logging` (.NET). Never log PII, secrets, file contents or user paths.
- **Bug fixes follow [fix-bug](.agents/skills/fix-bug/SKILL.md)**: failing test first. Skills live in `.agents/skills/`; run `node scripts/link-skills.mjs` after adding one.

## Memory lifetimes 🛑

Language servers run for days, so a retained allocation is a production bug. These rules come from the leaks fixed under `[MEM-LIFETIME]` ([spec](docs/specs/lspkit-spec.md#mem-lifetime-memory-lifetimes)); review every change against them.

- **No ownership cycles.** A handler, callback or spawned task never captures an owner of the registry that stores it (`Server`, `Dispatcher`, correlator). Capture an `Arc` of only the data it needs; back-references are `Weak` and get upgraded per call.
- **Every registration has an RAII owner.** Pending-response entries, cancellation controls, watcher tasks and subscriptions are removed by a guard's `Drop`. That includes error, rejection, cancellation and abandoned-future paths. Never rely on a later sweep or count call.
- **Every spawned task is owned.** Keep the `JoinHandle` and abort it in the owner's `Drop`, never `drop(tokio::spawn(..))`. Background loops exit when their consumers close (`select!` on `closed()`), not only on EOF.
- **Every keyed map or cache has an eviction boundary.** `didClose`, session teardown or an explicit `clear()` removes per-URI state from *every* map that holds it, including memo and Salsa inputs. A new map without a documented, tested eviction path is rejected.
- **Memory-safety lints are all `deny`** ([DEPS-LINT-MEMORY]). They live in the alphabetized `Memory safety` sections of the root `Cargo.toml` lint tables; add new ones there.
- **Every fix and every new long-lived structure ships a leak regression** that fails before the fix. Either a single-test binary using `test-support/state.rs` `assert_releases_heap` (exact allocator bytes), or a `Weak::strong_count() == 0` check after teardown. No RSS, timing or `sleep` probes.

## Rust

- No `unwrap()`/`expect()` in production; tests may `expect` with a message.
- No `panic!`/`todo!`/`unimplemented!`/`unreachable!`, no `unsafe`. Public items carry `///` docs.
- `thiserror` in libraries, `anyhow` only in binaries. Pattern matching over casts; iterator chains over loops.

## TypeScript

- 🛑 **TypeScript 7 only** (`typescript@^7`). Never pin an older compiler or add a tool that needs one.
- **Lint with oxlint** (`--type-aware`, tsgolint) using [packages/.oxlintrc.json](packages/.oxlintrc.json), the one config for every package. ESLint and typescript-eslint don't support TypeScript 7.
- `strict` tsconfig. No `any`, no `!` non-null assertions, no `as` casts, no `@ts-ignore`. Narrow with type guards.
- Explicit return types and member accessibility. `async`/`await`, never `.then()`. No floating promises.
- VS Code extension tests drive the editor through `vscode.commands.executeCommand`, never provider methods.

## Testing

- **Coarse E2E, black-box only**, against real binaries. No fake LSP or MCP. Unit tests only to isolate a problem.
- **Many user interactions per test, many assertions per interaction.** No `assert!(true)` and no swallowed errors.
- **Never delete or skip a failing test or weaken an assertion.** Add failing tests for broken functionality.
- **100% coverage target.** `make test` is fail-fast and enforces `coverage-thresholds.json`, which only ratchets up.
- **Deterministic.** No `sleep`, timing dependencies or random state.

## Docs and spec IDs

- Specs live in `docs/specs/`, plans with TODO checklists in `docs/plans/`. Read the spec before starting a feature.
- Spec IDs are hierarchical and non-numeric (`[GROUP-TOPIC]`, `[GROUP-TOPIC-DETAIL]`). Code and tests cite them so `grep [GROUP-` finds spec, code and tests.
- Diagrams are Mermaid; models are typeDiagram. Specs are for humans first; no forced line wraps.

## Profiler

One language-neutral profiler for every lspkit language server. Read [LSP-PROFILER-SPEC](docs/specs/LSP-PROFILER-SPEC.md) and [the profiler plan](docs/plans/profiler-plan.md) first.

- `[PROF-INVARIANTS]` are hard rules. Every `[PROF-…]` citation must resolve to one spec heading; `make lint` checks this.
- The wire model is `docs/models/profiler.td`, generated by `crates/lsp-profiler/build.rs`.
- 🛑 **No language-specific profiler code here** ([CRATE-LAYOUT-NO-ADAPTERS]). A language adapter (.NET, Python, …) implements `lsp_profiler::runtime::Runtime` and lives in the language server that needs it: SharpLsp owns the .NET adapter, engine and fixtures. Never add an adapter crate, a language engine, language fixtures or a package that ships them.
- 🛑 **Consumers take lspkit from crates.io and npm only** ([REL-CONSUMER-ASSETS]): never this repo's source, release assets or test support.
