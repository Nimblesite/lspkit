typeDiagram

# Wire models for the lspkit_server::verify protocol: every request, response, and
# notification shared by crates/lspkit-server/src/verify and packages/lsp-profiler-ui/src/verify.
# Implements [LSP-VERIFY-WIRE]. Field names are snake_case on both sides.
# Comments directly above a type, variant, or field become its doc comment.

# ---------------------------------------------------------------------------
# Verdict and Freshness — [LSP-VERIFY-VERDICT], [LSP-VERIFY-FRESHNESS]
# ---------------------------------------------------------------------------

# Exact reason an obligation has verdict Unknown.
union UnknownReason {
  # No proof, evidence, or declaration result was produced.
  MissingEvidence
  # An unsolved proof hole (`?`, `sorry`, `admit`) remains.
  Hole
  # The declaration is an axiom or depends on a non-standard axiom.
  AxiomDependency
  # The checker exhausted its reduction fuel or solver resource budget.
  OutOfFuel
  # Verification exceeded its configured wall-clock timeout.
  Timeout
  # The backend does not support checking this construct.
  Unsupported
  # The verifier tool failed to run or returned malformed output.
  ToolError
}

# Soundness-first verification verdict, strictly separate from freshness.
union Verdict {
  # Checker or kernel accepted with zero holes, zero custom axioms, within bounds.
  Proved
  # Refuted, type error, protocol mismatch, counterexample found, or invalid axiom use.
  Failed
  # Neither kernel-proved nor definitely refuted; `reason` explains why.
  Unknown {
    # Specific soundness or resource reason the obligation is unknown.
    reason: UnknownReason
  }
}

# Lifecycle freshness of a verification result, kept separate from Verdict.
union Freshness {
  # Result matches the current document generation and artifact revision.
  Current
  # Verification is currently running for this document generation.
  Running
  # Document was edited or invalidated since the last verification run.
  Stale
}

# Semantic kind of a verified declaration, protocol check, or code bridge.
union ObligationKind {
  # Formal theorem or lemma.
  Theorem
  # Formal specification declaration.
  Spec
  # Executable verified program definition.
  Run
  # Explicit proof or evidence declaration.
  Evidence
  # Session or choreography protocol check.
  Protocol
  # Method contract (e.g. Requires/Ensures rule).
  Contract
  # Unproved axiom declaration (always Unknown).
  Axiom
  # Explicit unsolved hole (`?`, `sorry`, `admit`).
  Hole
  # Code-bridge binding between a source method and a formal theorem.
  CodeBridge
}

# Diagnostic severity matching LSP `DiagnosticSeverity`.
union DiagnosticSeverityKind {
  # Fatal error or refuted obligation.
  Error
  # Non-fatal warning, hole, or drifted code bridge.
  Warning
  # Informational note (e.g. axiom dependency).
  Information
  # Low-priority hint.
  Hint
}

# Kind of generated verification artifact.
union ArtifactKind {
  # Generated F# xUnit test file.
  FSharpTest
  # Generated C# xUnit test file.
  CSharpTest
  # Generated Lean 4 proof or double-check file.
  LeanProof
  # Conformance vectors or oracle test fixture.
  ConformanceVectors
}

# Target host language for test emission and code bridges.
union TargetLanguage {
  # F# target language (first-class).
  FSharp
  # C# target language.
  CSharp
  # Standalone proof language without a host code bridge.
  Proof
}

# Zero-based source span inside a document.
type SourceRange {
  # Zero-based inclusive start line.
  start_line: Int
  # Zero-based inclusive start character offset.
  start_col: Int
  # Zero-based inclusive end line.
  end_line: Int
  # Zero-based exclusive end character offset.
  end_col: Int
}

# Source location with an optional label (for example a protocol party or method).
type SourceLocation {
  # Normalized filesystem path.
  file_path: String
  # Source span within `file_path`.
  range: SourceRange
  # Optional human-readable label for this location.
  label: Option<String>
}

# ---------------------------------------------------------------------------
# Capabilities and tool detection — [LSP-VERIFY-WIRE]
# ---------------------------------------------------------------------------

# Capability matrix advertised by one verifier backend.
type VerifierCapabilities {
  # Supports batch or continuous file checking.
  batch_check: Bool
  # Reports structured counterexample witnesses on refutation.
  counterexamples: Bool
  # Emits generated tests or cross-check proof artifacts.
  code_generation: Bool
  # Links host source methods to formal theorems and tracks proof coverage.
  code_bridge: Bool
  # Audits declarations for holes (`?`, `sorry`) and custom axiom dependencies.
  axiom_audit: Bool
}

# Description and runtime availability of one registered verifier backend.
type VerifierInfo {
  # Stable lowercase identifier (e.g. `muro`, `lean`, `leantesting`).
  id: String
  # Human-readable verifier name.
  display_name: String
  # One-sentence description of what this verifier checks.
  summary: String
  # File extensions handled by this backend (e.g. `.muro`, `.lean`).
  extensions: List<String>
  # Names of project files this verifier checks; never its settings or build files.
  manifest_files: List<String>
  # Capability flags driving editor chrome.
  capabilities: VerifierCapabilities
  # True when the required CLI tool or manifest engine is available locally.
  available: Bool
  # Detected tool version string, when available.
  version: Option<String>
  # Exact command or instruction to install the tool when absent.
  install_hint: String
  # Primary documentation URL.
  homepage: String
  # True when enabled for the current workspace.
  enabled: Bool
}

# Result of `lspVerify/capabilities`.
type VerifyCapabilities {
  # All registered verifier backends and their current capabilities.
  verifiers: List<VerifierInfo>
}

# Parameters of `lspVerify/detectTools`.
type DetectToolsParams {
  # Optional workspace root to scan for proof files and manifests.
  workspace_root: Option<String>
}

# Tool probe result for one verifier backend.
type ToolDetectionEntry {
  # Stable verifier identifier.
  verifier_id: String
  # Human-readable verifier name.
  display_name: String
  # True when the verifier binary or bridge is usable.
  available: Bool
  # Detected version string, when available.
  version: Option<String>
  # Resolved executable path, when available.
  resolved_path: Option<String>
  # Install instruction shown when `available` is false.
  install_hint: String
  # Matching proof or manifest files discovered in the workspace.
  detected_files: List<String>
}

# Result of `lspVerify/detectTools`.
type ToolDetectionReport {
  # Probe entry for each registered verifier.
  tools: List<ToolDetectionEntry>
  # Verifier IDs currently active for the workspace.
  active_verifiers: List<String>
  # Resolved workspace root that was scanned, if any.
  workspace_root: Option<String>
}

# ---------------------------------------------------------------------------
# Obligations, diagnostics, bridges, witnesses, and artifacts
# ---------------------------------------------------------------------------

# Structured verification diagnostic with optional related locations.
type VerifyDiagnostic {
  # Human-readable diagnostic message.
  message: String
  # Severity level mapped to LSP `DiagnosticSeverity`.
  severity: DiagnosticSeverityKind
  # Optional verifier diagnostic code (e.g. `LT0002`, `SZ2002`).
  code: Option<String>
  # Source span of the diagnostic.
  range: SourceRange
  # Related locations (e.g. both diverging protocol parties or linked theorem).
  related: List<SourceLocation>
}

# Bidirectional link between a host source method and a formal theorem.
type CodeBridgeLink {
  # Path to the host implementation source file (e.g. `.fs`, `.cs`).
  source_file: String
  # Source span of the bridged method.
  source_range: SourceRange
  # Fully qualified or display symbol name of the method.
  symbol_name: String
  # Language of the host source file.
  source_language: TargetLanguage
  # Path to the formal proof or theorem file.
  proof_file: String
  # Source span of the theorem in `proof_file`.
  proof_range: SourceRange
  # Theorem or law identifier.
  theorem_name: String
  # True when the source anchor or contract no longer matches the proof.
  drifted: Bool
  # Explanation of why the bridge is marked drifted, when applicable.
  drift_reason: Option<String>
  # True when the compiled assembly/revision matches the current source revision.
  revision_matches: Bool
}

# Per-verifier compiled-method proof coverage metrics.
type ProofCoverageSummary {
  # Verifier identifier reporting this coverage summary.
  verifier_id: String
  # Total host methods in the coverage denominator (including unproved methods).
  total_methods: Int
  # Methods with `Verdict::Proved`, `Freshness::Current`, non-drifted bridge, and matching revision.
  proved_methods: Int
  # Bridged methods whose source anchor or contract drifted.
  drifted_links: Int
  # Integer coverage percentage in `0..=100`.
  coverage_percent: Int
  # Locations of host methods still lacking a current proof.
  unproved_symbols: List<SourceLocation>
}

# Variable binding inside a counterexample witness step.
type CounterexampleBinding {
  # Parameter or variable name.
  name: String
  # Static type name, when reported.
  type_name: String
  # Concrete counterexample value.
  value: String
}

# One step in a verifier-supplied counterexample witness.
type CounterexampleStep {
  # Zero-based step index.
  step_index: Int
  # Step description or assertion summary.
  label: String
  # Optional source location for this step.
  location: Option<SourceLocation>
  # Concrete input/state bindings at this step.
  bindings: List<CounterexampleBinding>
}

# Structured counterexample witness supplied by a verifier (never fabricated).
type CounterexampleWitness {
  # Verifier identifier that produced the witness.
  verifier_id: String
  # Identifier of the refuted obligation.
  obligation_id: String
  # Short witness heading.
  title: String
  # Human-readable witness summary.
  summary: String
  # Ordered witness steps.
  steps: List<CounterexampleStep>
}

# One verified declaration, protocol check, contract rule, or code-bridge law.
type VerificationObligation {
  # Stable obligation identifier unique within its file report.
  id: String
  # Declaration, theorem, or rule name.
  name: String
  # Verifier backend identifier.
  verifier_id: String
  # Semantic category of this obligation.
  kind: ObligationKind
  # Soundness-first verdict (`Proved`, `Failed`, or `Unknown { reason }`).
  verdict: Verdict
  # Lifecycle freshness (`Current`, `Running`, or `Stale`).
  freshness: Freshness
  # Normalized path to the file containing this obligation.
  file_path: String
  # Source span of this obligation.
  range: SourceRange
  # What it promises, in its author's words; the name stands in without one.
  detail: Option<String>
  # Optional raw checker explanation string.
  reason: Option<String>
  # Optional documentation comment from the proof source.
  doc: Option<String>
  # Non-standard axioms this declaration depends on, if any.
  axioms: List<String>
  # Elapsed verification time in milliseconds, when reported.
  duration_ms: Option<Int>
  # Reduction fuel or solver resource count, when reported.
  fuel_used: Option<Int>
  # True when an unsolved hole (`?`, `sorry`, `admit`) is present.
  has_hole: Bool
  # Related party locations for multi-party protocol mismatches.
  parties: List<SourceLocation>
  # Linked host code method when verified via a code bridge; absent for model-only proofs.
  bridge: Option<CodeBridgeLink>
}

# One generated test file, Lean cross-check file, or conformance vector file.
type GeneratedArtifact {
  # Stable artifact identifier.
  id: String
  # Verifier identifier that emitted this artifact.
  verifier_id: String
  # Artifact category.
  kind: ArtifactKind
  # Human-readable artifact title.
  title: String
  # Normalized path to the generated file on disk.
  file_path: String
  # Normalized path to the originating proof file.
  source_file: String
  # Originating proof definition name, when applicable.
  source_definition: Option<String>
  # One-based line number in `source_file`, when applicable.
  source_line: Option<Int>
  # Number of generated runnable tests, when applicable.
  test_count: Option<Int>
  # Number of skipped generated tests, when applicable.
  skipped_count: Option<Int>
}

# Verification report for a single file.
type VerificationFileReport {
  # Normalized path to the verified file.
  file_path: String
  # Verifier identifier that produced this report.
  verifier_id: String
  # Monotonic document generation this report applies to.
  generation: Int
  # Aggregated verdict across `obligations`.
  verdict: Verdict
  # Lifecycle freshness of this report.
  freshness: Freshness
  # Elapsed wall-clock time in milliseconds.
  duration_ms: Int
  # Obligations extracted and classified for this file.
  obligations: List<VerificationObligation>
  # File-level and obligation diagnostics.
  diagnostics: List<VerifyDiagnostic>
  # Generated tests or cross-check artifacts from this run.
  artifacts: List<GeneratedArtifact>
  # Verifier-supplied counterexample witnesses, if any.
  witnesses: List<CounterexampleWitness>
  # Method coverage summary when produced by a code-bridge backend.
  coverage: Option<ProofCoverageSummary>
}

# Aggregated verification report across the workspace.
type VerificationWorkspaceReport {
  # Monotonic workspace verification generation.
  generation: Int
  # Aggregated verdict across all workspace files.
  verdict: Verdict
  # Aggregated freshness across all workspace files.
  freshness: Freshness
  # Count of obligations with `Verdict::Proved` AND `Freshness::Current`.
  proved_count: Int
  # Count of obligations with `Verdict::Failed`.
  failed_count: Int
  # Count of obligations with `Verdict::Unknown` (including `OutOfFuel` and `Timeout`).
  unknown_count: Int
  # Count of obligations whose freshness is `Freshness::Stale`.
  stale_count: Int
  # Per-file verification reports.
  files: List<VerificationFileReport>
  # Code-bridge proof coverage summaries across the workspace.
  coverage: List<ProofCoverageSummary>
}

# ---------------------------------------------------------------------------
# Command parameter and result types — [LSP-VERIFY-WIRE-METHODS]
# ---------------------------------------------------------------------------

# Parameters of `lspVerify/verifyFile`.
type VerifyFileParams {
  # Path to the proof or bridged source file to verify.
  file_path: String
  # Optional explicit verifier ID; auto-detected from extension/manifest when omitted.
  verifier_id: Option<String>
  # Optional unsaved buffer content to verify in a scratch check.
  content: Option<String>
  # Optional reduction fuel override (e.g. Muro `--fuel`).
  fuel: Option<Int>
  # Optional per-run timeout override in seconds.
  timeout_secs: Option<Int>
  # Whether to emit generated tests alongside verification.
  generate_tests: Option<Bool>
}

# Parameters of `lspVerify/verifyWorkspace`.
type VerifyWorkspaceParams {
  # Optional workspace root to scan and verify.
  workspace_root: Option<String>
  # Optional subset of verifier IDs to run.
  verifier_ids: Option<List<String>>
  # Whether to emit generated tests alongside verification.
  generate_tests: Option<Bool>
}

# Parameters of `lspVerify/generateTests`.
type GenerateTestsParams {
  # Path to the originating proof file.
  file_path: String
  # Target host language (`FSharp`, `CSharp`, or `Proof` for Lean emission).
  target_language: TargetLanguage
  # Optional implementation module/type passed to `--impl`.
  impl_module: Option<String>
  # Optional destination file path; defaults beside the project/spec when omitted.
  output_path: Option<String>
  # Optional explicit verifier ID.
  verifier_id: Option<String>
}

# Result of `lspVerify/generateTests`.
type GeneratedArtifactReport {
  # Verifier identifier that emitted the artifacts.
  verifier_id: String
  # Emitted artifact entries with source-origin metadata.
  artifacts: List<GeneratedArtifact>
  # Short human-readable summary of generated and skipped tests.
  summary: String
}
