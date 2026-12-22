# [LSP-VERIFY] Verification Engine Specification (`lspkit_server::verify`)

> 🔥 **Config yes, feature flags never.** Configuration that lets a user turn something **off** is fine. A flag that keeps **backwards compatibility or legacy behaviour** alive is burned with max prejudice, together with the code it guards: there is no backwards compatibility. **Legacy code is illegal, and so is building on it:** replace or delete it first. **"Experimental" is banned, and so are half-baked features:** every workflow, UI included, is caked in assertions and input permutations and formally verified, or it does not go into the PR. See [the crate layout rules](lspkit-spec.md#crate-layout).

**Plan:** [verify-plan.md](../plans/verify-plan.md) · **Wire model:** [verify.td](../models/verify.td) · **Command registry:** [verify-methods.json](../models/verify-methods.json) · **State proofs:** [VerificationState.lean](../../proofs/VerificationState.lean) · **Upstream issue:** [lspkit#82](https://github.com/Nimblesite/lspkit/issues/82)

`lspkit_server::verify` gives any lspkit-based language server a verifier-neutral formal verification engine, and gives any VS Code-family extension the `verify` export of `@nimblesite/lsp-profiler-ui` to display results. Neither is its own package: new functionality joins an existing crate or npm package ([CRATE-LAYOUT-NO-NEW-PACKAGES]). It mirrors `lsp-profiler` ([PROF]):

- **A Rust engine (`crates/lspkit-server/src/verify`).** Language-neutral verifier backends (**Muro**, **Lean 4** batch check) and external language-specific code-bridge adapters registered by a host (such as SharpLsp's .NET LeanTesting, LeanCIL, and Sizzle bridges) plug behind one `VerifierBackend` trait. Above the backends, one `VerificationService` owns:
  - monotonic document generations and immediate staleness on edit;
  - formally proved soundness-first obligation classification and aggregation (`Verdict` separate from `Freshness`), bound by CI conformance tests to a Lean 4-emitted truth table;
  - bounded timeouts, process-group teardown, and `$/cancelRequest` (`-32800`) cancellation;
  - standard LSP projections: diagnostics (with multi-party `relatedInformation`), CodeLens, and code actions.
- **A TypeScript UI library (`packages/lsp-profiler-ui/src/verify`).** Renders the Proof Explorer tree, reactive `FileDecorationProvider` badges, gutter icons, status bar summary, and lightweight obligation detail/setup views directly from `@preact/signals-core` signals over `wire-generated.ts`. Contains zero verification logic and zero hardcoded verifier branches.

Wherever LSP defines a mechanism, `lspkit_server::verify` uses standard LSP first ([LSP-VERIFY-LSP]). Every editor gets diagnostics, CodeLens, and code actions without needing a VS Code-only webview.

## [LSP-VERIFY-BOUNDARY] Host vs lspkit boundary

`lspkit` ships only language-neutral verification infrastructure:

- The wire model (`docs/models/verify.td`, `docs/models/verify-methods.json`), generated into `crates/lspkit-server/src/verify/wire_generated.rs` and `packages/lsp-profiler-ui/src/verify/wire-generated.ts`.
- `VerificationService`, `VerifierBackend`, `VerifyHost` command routing, soundness classification/aggregation + Lean 4 proofs (`proofs/VerificationState.lean`) and conformance table (`docs/models/verification-state-conformance.json`).
- Built-in CLI adapters for standalone proof languages that do not depend on a host language runtime: **Muro** ([LSP-VERIFY-ADAPTER-MURO]) and **Lean 4** batch check ([LSP-VERIFY-ADAPTER-LEAN]).
- `@nimblesite/lsp-profiler-ui` (`verify` export): Proof Explorer tree, reactive badges, gutter decorations, status bar, and setup/detail views.

Language-specific code bridges and host IDE integrations live in the consuming language server's repository (for example SharpLsp owns LeanTesting, LeanCIL, Sizzle, Solution Explorer proof folders, Test Explorer F#/C# test links, and F#/C# project scaffolding) and register their custom `VerifierBackend` implementations into `VerificationService`. Consumers take `lspkit_server::verify` from crates.io and `@nimblesite/lsp-profiler-ui` (`verify` export) from npm only.

## [LSP-VERIFY-INVARIANTS] Hard invariants

A change that violates one of these invariants is wrong, regardless of what else it achieves.

- **Verdict is strictly separate from Freshness ([LSP-VERIFY-VERDICT], [LSP-VERIFY-FRESHNESS]).** `Verdict` is `Proved | Failed | Unknown { reason }`. `Freshness` is `Current | Running | Stale`. A `Stale` or `Running` `Proved` verdict is NEVER shown or counted as currently proved.
- **Soundness-first classification.** Missing evidence, unsolved holes (`?`, `sorry`, `admit`), axiom declarations, axiom dependencies, `out of fuel`, timeouts, unsupported features, and tool errors NEVER classify or aggregate as `Proved`. `OutOfFuel` and `Timeout` are `Unknown` reasons everywhere — in counts, aggregation, and CI gates (the UI may render a distinct clock icon for them, while still counting them as `Unknown`).
- **Model-only proofs never inflate code coverage.** A proof with `bridge = None` is explicitly model-only ("model only, not linked to code"). Passing generated tests never increase proof counts.
- **One generic UI, no favourite ([LSP-VERIFY-GENERIC]).** Nothing in `VerificationService`, the wire model, or `@nimblesite/lsp-profiler-ui` (`verify` export) branches on a verifier ID.
- **Rust owns computation; UI renders and forwards.** Discovery, subprocess containment, JSON parsing, classification, aggregation, coverage math, and LSP projections live in Rust. The UI renders generated wire types and forwards `workspace/executeCommand` calls.
- **Zero-footprint default.** A workspace with no matching proof files or explicit configuration spawns zero verifier processes and writes zero files.
- **Centralized path handling ([LSP-VERIFY-PATHS]).** Rust uses `lspkit::path` exclusively; TypeScript uses `packages/lsp-profiler-ui/src/paths.ts` exclusively.
- **Memory lifetime discipline ([LSP-VERIFY-LIFETIMES]).** Every keyed map in `VerificationService` evicts per-URI state on `forget_document` (`didClose`) and drops all entries on `clear()`. Every spawned verifier runs with `kill_on_drop(true)`, a bounded timeout, capped output and whole-tree kill. Every long-lived store ships a `Weak` / eviction regression test.
- **No `unwrap()`, `expect()`, `panic!`, indexing, or `as` casts in production code.** Every failure returns a typed `VerifyError`.

### [LSP-VERIFY-GENERIC] One generic UI, no favourite verifier

The UI exists to let people easily add formal guarantees and proofs to their code. It supports many proof languages and systems and **favours none**:

- Nothing is preselected, recommended or given its own chrome, and lists sort by display name.
- The tree starts from the user's code; the system that checked a result is a label on it.
- Every name, install step, starter proof, action and badge comes from `VerifierInfo`, `VerifierCapabilities` and wire data, so adding a system changes no UI code.

### [LSP-VERIFY-GENERIC-WORDS] Rows speak plainly

- A row reads as what its author wrote directly above the declaration (`detail`, without backticks: rows are plain text), and as the declaration's name when nothing is written there.
- A definition that merely checks is not a guarantee and is never listed or counted as proved, whatever the system calls it (`def`, `run`, `spec`). One that fails, has a hole or rests on an axiom is listed. The file's verdict covers every declaration.
- A proof with no code link names its project beside its system, so equal statements in two projects stay apart.

### [LSP-VERIFY-GENERIC-FAILED] A failure is never hidden

A failed file always lists a failed row. When the verifier names no declaration, because the text cannot be read, the row bears the file's name, the first error's message and its place. A failed declaration without a reason of its own takes the first error's message.

### [LSP-VERIFY-GENERIC-ONCE] A promise is counted once

When a project's check and the check of one of its proof files both state a promise (same file and line), the workspace report keeps the project's row, which may link to code. The file's own row goes when it says the same, or merely that the promise is proved, so changed or broken code is never shown beside a green repeat of its proof. A row of the file that failed, is unknown or is out of date is kept unless the project's says the same.

### [LSP-VERIFY-PATHS] Paths and file URIs

Every path normalization, comparison, extension check, and `file://` URI conversion in `crates/lspkit-server/src/verify` goes through `lspkit::path`. `packages/lsp-profiler-ui/src/paths.ts` owns all UI path comparison and keying without importing `vscode`, so its unit tests run under plain Mocha.

### [LSP-VERIFY-LIFETIMES] Memory lifetimes and process containment

- `VerificationService` holds per-document state in one owned store (`state.rs`). `forget_document(path)` removes that document's report, generation, and diagnostic state immediately; `clear()` resets every map.
- Every subprocess invocation uses a bounded timeout and `kill_on_drop(true)`, runs in its own process group (Unix) and has its whole process tree killed when it exits, times out, is cancelled or is dropped (`taskkill /T` on Windows). Cancelling a verification future (e.g. via `$/cancelRequest` → `-32800`) terminates every process the verifier started and never retains orphaned tasks.
- Workspace proof-file discovery walks the tree once per request inside `spawn_blocking`, shared by every backend. The walk is bounded by depth (8), directories opened (`MAX_SCAN_DIRS`, 10 000) and matches (2000). It skips symlinks and VCS, build output, dependency and environment folders (`SKIP_DIRS`: `.git`, `node_modules`, `target`, `bin`, `obj`, `build`, `dist`, `out`, `vendor`, `.venv`, …).
- Each of stdout and stderr is captured up to `OUTPUT_LIMIT_BYTES` (16 MiB); a verifier that writes more is killed with its tree and reported as an error, never buffered without bound.
- Workspace-configured custom binary paths are rejected with `UNTRUSTED_WORKSPACE` (`-32015`) unless the host marks the workspace trusted; `VerifyConfig::trusted_workspace` defaults to `false`.
- A non-empty `VerifyConfig::verifiers` enables only those verifiers: verifying with any other one is `VERIFIER_NOT_FOUND` (`-32011`), and workspace runs skip it. `capabilities` and `detectTools` still list every registered verifier.

## [LSP-VERIFY-VERDICT] Verdict and soundness classification

Every obligation, file report, and workspace summary carries:

| `Verdict` variant | Meaning | Counts as Proved? |
|---|---|---|
| `Proved` | Checker/kernel accepted with zero holes, zero axiom declarations, zero custom axiom dependencies, within bounds | **Yes** (only when `Freshness::Current`) |
| `Failed` | Checker refuted the obligation, type error, protocol mismatch, counterexample found, or executable code depends on an axiom | No |
| `Unknown { reason }` | Not proved and not definitely refuted; `reason` is one of `MissingEvidence`, `Hole`, `AxiomDependency`, `OutOfFuel`, `Timeout`, `Unsupported`, `ToolError` | No |

Aggregation over a list of verdicts is a commutative, associative, idempotent semilattice (`aggregate_verdicts`):

- Empty list → `Unknown { reason: MissingEvidence }` (never `Proved`).
- Any `Failed` → `Failed`.
- Otherwise any `Unknown { reason }` → `Unknown { reason }` picking the highest-priority reason (`Timeout < OutOfFuel < Hole < AxiomDependency < MissingEvidence < ToolError < Unsupported`).
- Otherwise (non-empty, every item `Proved`) → `Proved`.

## [LSP-VERIFY-FRESHNESS] Freshness and generation monotonicity

`Freshness` is tracked independently of `Verdict`:

| `Freshness` variant | Meaning |
|---|---|
| `Current` | Result matches the current document generation (and for code bridges, the current compiled artifact revision) |
| `Running` | Verification is currently executing for this document generation |
| `Stale` | Document was edited (or configuration changed) since the last result; previous verdict is retired immediately |

- A run takes its document's generation when it begins (`VerifyStore::begin_run`). Editing a verified document immediately advances its generation and sets `freshness = Stale` (`mark_stale`); editing one nobody verified stores nothing.
- Generations come from one store-wide clock and are never handed out twice. A late result is accepted exactly when its document was neither edited nor forgotten since the run began (`record_report`), so a superseded run can never overwrite newer state or restore an old `Proved` badge. A superseded result with nothing newer to show is returned `Stale`.
- `lspVerify/stateChanged` pushes the workspace report only on a real change. A single-file verify of a tracked document pushes ⟳ `Running` when it starts and its outcome when it ends: the new report, or `Stale` after a failed run. A workspace run pushes once at its end, not per file. An edit pushes only when a tracked report turns `Stale`: repeat keystrokes and untracked files push nothing.
- `is_effective_proved(verdict, freshness)` is `true` if and only if `verdict == Verdict::Proved && freshness == Freshness::Current`.

## [LSP-VERIFY-PROOFS] Lean 4 formal proofs and Rust conformance binding

`proofs/VerificationState.lean` formally proves (with `set_option warningAsError true`, zero `sorry`, zero custom axioms):

1. `classify_hole_never_proved`, `classify_axiom_dep_never_proved`, `classify_axiom_decl_never_proved`, `classify_outOfFuel_is_unknown`.
2. `combineVerdict_comm`, `combineVerdict_assoc`, `aggregateVerdicts_empty_not_proved`, `aggregateVerdicts_failed_if_any_failed`, `aggregateVerdicts_unknown_prevents_proved`, `aggregateVerdicts_proved_iff_all_proved`.
3. `stale_never_effectively_proved`, `running_never_effectively_proved`, `effective_proved_iff`.
4. `accepted_iff_not_superseded`, `retired_stays_retired`, `edits_alone_track_nothing` over `DocClock`, the model of `VerifyStore`.

`proofs/VerificationStateTable.lean` emits `docs/models/verification-state-conformance.json` directly from Lean containing:
- All **32** `classifyObligation` (`Bool^5`) truth-table rows.
- All **220** unordered multisets of size 0..=3 across all 9 `Verdict` values (`aggregateVerdicts`).
- All **20** unordered multisets of size 0..=3 across all 3 `Freshness` values (`aggregateFreshness`).
- All **27** `(Verdict, Freshness)` pairs (`isEffectiveProved`).
- All **341** sequences of up to 4 document events after a run begins (`DocClock.accepts`), replayed on the shipped `VerifyStore`.

A Rust conformance test in `crates/lspkit-server/src/verify` loads `docs/models/verification-state-conformance.json` and verifies 100% agreement on every row (plus every permutation of each multiset up to size 3), failing CI on any drift between Lean and Rust.

## [LSP-VERIFY-WIRE] Wire model and code generation

`docs/models/verify.td` and `docs/models/verify-methods.json` are the single source of truth. `scripts/typediagram/generate.mjs` generates both:

- `crates/lspkit-server/src/verify/wire_generated.rs` (gitignored, regenerated by `crates/lspkit-server/build.rs`, packaged into crates.io tarballs via `include`)
- `packages/lsp-profiler-ui/src/verify/wire-generated.ts` (gitignored, regenerated before `npm run build` / `npm run lint`)

### [LSP-VERIFY-WIRE-METHODS] Command catalogue

Hosts expose every operation via `workspace/executeCommand` under `<prefix>.lspVerify.<action>`:

| Method key | Command (`<prefix> = sharplsp`) | Params | Result |
|---|---|---|---|
| `lspVerify/capabilities` | `sharplsp.lspVerify.capabilities` | `{}` | `VerifyCapabilities` |
| `lspVerify/detectTools` | `sharplsp.lspVerify.detectTools` | `DetectToolsParams` | `ToolDetectionReport` |
| `lspVerify/verifyFile` | `sharplsp.lspVerify.verifyFile` | `VerifyFileParams` | `VerificationFileReport` |
| `lspVerify/verifyWorkspace` | `sharplsp.lspVerify.verifyWorkspace` | `VerifyWorkspaceParams` | `VerificationWorkspaceReport` |
| `lspVerify/generateTests` | `sharplsp.lspVerify.generateTests` | `GenerateTestsParams` | `GeneratedArtifactReport` |
| `lspVerify/stateChanged` | *(server notification)* | `VerificationWorkspaceReport` | — |

### [LSP-VERIFY-ERRORS] JSON-RPC error codes

| Code | Constant | Meaning |
|---:|---|---|
| `-32010` | `OTHER` | General verifier execution or serialization error |
| `-32011` | `VERIFIER_NOT_FOUND` | Unknown or disabled verifier ID |
| `-32012` | `TOOL_MISSING` | Required binary absent (includes exact install hint) |
| `-32013` | `CAPABILITY_UNSUPPORTED` | Operation not advertised by this backend's capabilities |
| `-32014` | `TIMEOUT` | Verifier exceeded configured timeout and was terminated |
| `-32015` | `UNTRUSTED_WORKSPACE` | Custom binary path, generated-test write, or a checker that runs the file it checks (Lean) refused in an untrusted workspace |
| `-32602` | `INVALID_PARAMS` | Malformed command parameters |
| `-32800` | `REQUEST_CANCELLED` | Request cancelled via `$/cancelRequest` |

## [LSP-VERIFY-LSP] Standard LSP mapping

| Need | Standard LSP mechanism |
|---|---|
| Discover verification | `executeCommandProvider.commands` lists every `<prefix>.lspVerify.*` command; live verifiers, availability and versions come from `<prefix>.lspVerify.capabilities` (`VerifyCapabilities`). Availability depends on tool paths and Workspace Trust, which load after `initialize`, so `initialize` probes no tool |
| Every verification command | `workspace/executeCommand` (`<prefix>.lspVerify.*`) |
| Failures, holes, axioms, protocol party mismatches | `textDocument/publishDiagnostics` (with `relatedInformation` pointing to every party or bridged code location) |
| Per-declaration status & quick jump | `textDocument/codeLens` (verdict + freshness badge, in the file that declares the guarantee, even when its project's own file is the one checked; jump to bridged method or generated test) |
| Follow-up actions | `textDocument/codeAction` (re-verify, generate tests, open linked artifact) |
| Cancellation | `$/cancelRequest` → `-32800` + child termination |

## [LSP-VERIFY-ADAPTERS] Built-in v1 verifier adapters

### [LSP-VERIFY-ADAPTER-MURO] Muro adapter (v0.28.23)

Pinned and verified against **Muro `v0.28.23`** ([GitHub release](https://github.com/murolang/muro/releases/tag/v0.28.23), [Hex `0.28.23`](https://hex.pm/packages/muro)):

- **Discovery:** Configured path → `PATH` (`muro`) → `~/.local/share/mise/shims/muro`. Install hint: `mise use -g github:murolang/muro@0.28.23` ([manual/binary.md](https://github.com/murolang/muro/blob/v0.28.23/manual/binary.md)). Sets `MURO_NO_UPDATE_CHECK=1` in child env so checks make zero network calls.
- **Checking (`muro check --json [--fuel N] <file.muro>`):** Parses `muro.check/v1` ([manual/check-json.md](https://github.com/murolang/muro/blob/v0.28.23/manual/check-json.md)).
  - Maps `proved` → `Verdict::Proved` (only when zero holes, non-axiom, zero axiom dependencies).
  - Maps `failed` → `Verdict::Failed`.
  - Maps `unknown` → `Verdict::Unknown { reason }` (`out of fuel` → `OutOfFuel`, `unsolved hole` → `Hole`, `axiom` / `depends on` → `AxiomDependency`, `not checked` → `MissingEvidence`).
  - Maps `parties` (`{name, side, range}`) on `meet` / `choreography` mismatches to LSP diagnostic `relatedInformation` pointing to every participating party's source range.
- **Test & proof emission (`muro emit`):**
  - F# xUnit tests: `muro emit <file.muro> --backend fsharp-test [--impl Module]` ([manual/fsharp-test.md](https://github.com/murolang/muro/blob/v0.28.23/manual/fsharp-test.md)). Parses `[<Fact(DisplayName = "<file>:<line> <def>")>]` so hosts link generated F# tests back to `<file>:<line>`.
  - C# xUnit tests: `muro emit <file.muro> --backend csharp-test [--impl Type]` ([manual/csharp-test.md](https://github.com/murolang/muro/blob/v0.28.23/manual/csharp-test.md)). Parses `[Xunit.Fact(DisplayName = "<file>:<line> <def>")]` for Go to Proof Definition.
  - Lean 4 kernel emission: `muro emit <file.muro> --backend lean` ([manual/lean.md](https://github.com/murolang/muro/blob/v0.28.23/manual/lean.md)).

#### [LSP-VERIFY-EMIT-CONFINEMENT] Generated-test destinations

`generateTests` writes `<stem>Tests.fs`/`Tests.cs`/`.lean` beside the book, or a client `output_path` resolved against the workspace root. It vets the destination before running the verifier:

- An untrusted workspace never writes (`UNTRUSTED_WORKSPACE`).
- The destination's folder must already exist. Its canonical path (with `..` and links resolved) must lie inside the canonical workspace root, or inside the book's folder when there is no root. Anything else is `INVALID_PARAMS`.
- An existing file is replaced only when it carries the verifier's generated marker (Muro `v0.28.23`: `MURO_BOOK` in F#/C#, `-- Generated by muro ` in Lean). A hand-written file is never overwritten (`INVALID_PARAMS`).

### [LSP-VERIFY-ADAPTER-LEAN] Lean 4 batch adapter

- **Trust:** elaborating a file runs its `#eval`s and macros, so an untrusted workspace never starts Lean (`UNTRUSTED_WORKSPACE`, `VerifyContext::require_trust`).
- **Discovery:** Configured path (used as given) → `PATH` (`lean`, `lake`) → `~/.elan/bin/lean`. Without a configured path, `ELAN_TOOLCHAIN` or a `lean-toolchain` file, the newest installed elan toolchain runs: stable releases before nightlies, versions compared numerically (`v4.19.0` beats `v4.9.0`).
- **Batch checking (`lean --json <file.lean>`):** Parses Lean's structured JSON diagnostics, extracts top-level `theorem`/`lemma`/`def`/`axiom` declarations, and runs a strict soundness audit:
  - Any error diagnostic → `Verdict::Failed` (or `Unknown { reason: OutOfFuel }` on heartbeat/recursion-depth exhaustion).
  - Any `sorry` / `admit` warning or syntax → `Verdict::Unknown { reason: Hole }`.
  - Any `axiom` declaration → `Verdict::Unknown { reason: AxiomDependency }`.
  - Only clean, kernel-accepted declarations with zero holes and zero custom axioms yield `Verdict::Proved`.
- **No home-grown infoview in v1:** Users needing interactive tactic goal panes pair this with `vscode-lean4`; `lspkit_server::verify` provides batch checking, soundness audits, Proof Explorer, badges, and CodeLens.

#### [LSP-VERIFY-ADAPTER-LEAN-LAKE] Files of a Lake project

A file with a `lakefile.toml` or `lakefile.lean` in or above its folder may import the project's modules. The `lake` beside the resolved `lean` checks it from the project's folder (`lake --quiet lean <file> -- --json`), which builds what it imports first. A module or lakefile that does not build fails the file with that error. Any other file is checked by `lean` alone.

#### [LSP-VERIFY-ADAPTER-LEAN-AXIOMS] Axiom audit

- The checked copy of every file ends with one `#print axioms <qualified name>` per scanned declaration, after the source's last line, so source line numbers never move. Qualified names follow `namespace`/`section`/`mutual`/`end` scopes and `_root_.`.
- Each audit line's single message decides its declaration: `does not depend on any axioms`, or `depends on axioms: [..]`. Only `propext`, `Classical.choice` and `Quot.sound` are standard. Any other axiom (a custom `axiom`, `Lean.ofReduceBool` from `native_decide`) is `Unknown { AxiomDependency }`. `sorryAx` on a declaration without an error is `Unknown { Hole }`, even when the `sorry` sits in an imported lemma.
- A declaration whose audit is missing, unreadable or an error (for example an unresolved name) is treated as axiom-dependent: `Proved` always rests on Lean's own audit. Audit messages never appear in the file's diagnostics. An error confined to audit lines does not stop the source from counting as checked.

## [LSP-VERIFY-UI] Editor UI library (`@nimblesite/lsp-profiler-ui` (`verify` export))

`@nimblesite/lsp-profiler-ui` (`verify` export) consumes `wire-generated.ts` directly (zero duplicate model interfaces) and stores all reactive state in one `VerifyStore` built on `@preact/signals-core` signals:

- **Proof Explorer (`TreeDataProvider`):** Starts from the user's code: Project → Method → Guarantee, with the verifier as a label on each guarantee ([LSP-VERIFY-GENERIC]); proofs with no code link sit apart under "Not linked to code", each with its project; shows verdict + freshness icons (`✓` only for `Proved` + `Current`, `✗` for `Failed`, `⏱` for `Unknown(OutOfFuel|Timeout)`, `?` for other `Unknown`, `⟳` for `Running`, dimmed stale badge for `Stale`).
- **Reactive `FileDecorationProvider`:** Paints file badges from `VerifyStore` signals.
- **Editor Gutter Decorations & Status Bar:** Per-declaration gutter icons and workspace status summary (hidden when zero verifiers are active).
- **Detail & Setup Views:** Lightweight capability-gated inspection of one obligation (showing verdict, freshness, reason, related locations, counterexample witness when supplied by the backend, and generated artifacts) without rebuilding prover-specific IDEs.

## [LSP-VERIFY-DEFERRED] Deferred beyond v1

Tracked in [verify-plan.md](../plans/verify-plan.md), explicitly outside v1 scope:
- Additional prover adapters: Rocq/Coq (`coq-lsp`), Dafny (`dafny verify`), F\* (`fstar.exe --ide`).
- Interactive tactic frontier stepping (`StepForward`/`StepBackward`/`VerifyToCursor`), interactive query console, protocol trace stepper (`muro trace`), hole synthesis (`muro fill`), and full 5-tab Proof Workbench webview.

## [LSP-VERIFY-TESTING] Testing

- **Lean 4 proof + conformance table:** `lake build VerificationState` compiles with zero warnings, and `crates/lspkit-server/src/verify` checks all 32 `classify_obligation` rows + all 220 verdict multisets (all permutations) + all 20 freshness multisets + all 27 effective-proved rows against `docs/models/verification-state-conformance.json`.
- **Real Lean 4 E2E:** Drives the real `lean` binary against real `.lean` files (proved theorem → `Proved`, `sorry` → `Unknown(Hole)`, custom `axiom` → `Unknown(AxiomDependency)`, broken proof → `Failed`, edit → `Stale`, fix → re-verify → `Proved`).
- **Muro `v0.28.23` contract tests:** Exercises `muro.check/v1` JSON fixtures (proved, failed, hole, out-of-fuel, axiom dependency, multi-party `meet`/`choreography` divergence), F#/C# xUnit `DisplayName` origin extraction, and live `muro` E2E when `muro` is on `PATH`.
- **Cancellation & memory lifetimes:** Verifies `$/cancelRequest` child teardown, `forget_document` / `clear` eviction, and `Weak` leak regression.
- **UI package tests:** `packages/lsp-profiler-ui/src/verify` lints cleanly under TypeScript 7 + `oxlint --type-aware` and tests `VerifyStore`, Proof Explorer grouping, freshness retirement, and badge computation under Mocha.
