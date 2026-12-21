// Unit tests for @nimblesite/lsp-verify-ui store, freshness retirement, model-only labeling,
// and path handling. Implements [LSP-VERIFY-TESTING].

import assert from "node:assert/strict";
import { comparablePath, fileNameOf } from "../../paths";
import {
  badgeForFilePath,
  badgeForVerdict,
  createVerifyStore,
  formatObligationLabel,
  gutterMarksForFile,
  isEffectiveProved,
} from "../../store";
import type {
  VerificationObligation,
  VerificationWorkspaceReport,
} from "../../wire-generated";

function sampleObligation(overrides: Partial<VerificationObligation> = {}): VerificationObligation {
  return {
    id: "muro:/ws/clamp.muro:clamp_ok:0",
    name: "clamp_ok",
    verifier_id: "muro",
    kind: { kind: "Evidence" },
    verdict: { kind: "Proved" },
    freshness: { kind: "Current" },
    file_path: "/ws/clamp.muro",
    range: { start_line: 1, start_col: 0, end_line: 3, end_col: 0 },
    axioms: [],
    has_hole: false,
    parties: [],
    ...overrides,
  };
}

suite("lsp-verify-ui store and verdict/freshness semantics", () => {
  test("verdict and freshness stay strictly separate; stale Proved never shows as Proved", () => {
    assert.equal(isEffectiveProved({ kind: "Proved" }, { kind: "Current" }), true);
    assert.equal(isEffectiveProved({ kind: "Proved" }, { kind: "Stale" }), false);
    assert.equal(isEffectiveProved({ kind: "Proved" }, { kind: "Running" }), false);

    const staleBadge = badgeForVerdict({ kind: "Proved" }, { kind: "Stale" });
    assert.equal(staleBadge.glyph, "◌");
    assert.ok(staleBadge.label.includes("Stale"));

    const fuelBadge = badgeForVerdict(
      { kind: "Unknown", reason: { kind: "OutOfFuel" } },
      { kind: "Current" },
    );
    assert.equal(fuelBadge.glyph, "⏱");
    assert.ok(fuelBadge.label.includes("Unknown"));
    assert.ok(fuelBadge.label.includes("out of fuel"));
  });

  test("model-only proofs are explicitly labeled and bridged proofs are not", () => {
    const modelOnly = sampleObligation();
    assert.ok(formatObligationLabel(modelOnly).includes("model only, not linked to code"));

    const bridged = sampleObligation({
      bridge: {
        source_file: "/ws/Clamp.fs",
        source_range: { start_line: 4, start_col: 0, end_line: 8, end_col: 0 },
        symbol_name: "Ledger.clamp",
        source_language: { kind: "FSharp" },
        proof_file: "/ws/Clamp.lean",
        proof_range: { start_line: 1, start_col: 0, end_line: 5, end_col: 0 },
        theorem_name: "clamp_within",
        drifted: false,
        revision_matches: true,
      },
    });
    const bridgedLabel = formatObligationLabel(bridged);
    assert.ok(bridgedLabel.includes("Proved"));
    assert.ok(!bridgedLabel.includes("model only"));

    const drifted = sampleObligation({
      bridge: {
        source_file: "/ws/Clamp.fs",
        source_range: { start_line: 4, start_col: 0, end_line: 8, end_col: 0 },
        symbol_name: "Ledger.clamp",
        source_language: { kind: "FSharp" },
        proof_file: "/ws/Clamp.lean",
        proof_range: { start_line: 1, start_col: 0, end_line: 5, end_col: 0 },
        theorem_name: "clamp_within",
        drifted: true,
        drift_reason: "Line shifted",
        revision_matches: true,
      },
    });
    assert.ok(formatObligationLabel(drifted).includes("bridge drifted"));
  });

  test("markFileStale immediately retires Proved count and updates file badges", () => {
    const store = createVerifyStore();
    assert.equal(store.statusText.value, undefined, "hidden when empty");

    const report: VerificationWorkspaceReport = {
      generation: 1,
      verdict: { kind: "Proved" },
      freshness: { kind: "Current" },
      proved_count: 1,
      failed_count: 0,
      unknown_count: 0,
      stale_count: 0,
      files: [
        {
          file_path: "/ws/clamp.muro",
          verifier_id: "muro",
          generation: 1,
          verdict: { kind: "Proved" },
          freshness: { kind: "Current" },
          duration_ms: 15,
          obligations: [sampleObligation()],
          diagnostics: [],
          artifacts: [],
          witnesses: [],
        },
      ],
      coverage: [],
    };
    store.workspaceReport.value = report;
    assert.equal(store.statusText.value, "Proofs: ✓ 1 · ✗ 0 · ? 0");
    assert.equal(badgeForFilePath(store.workspaceReport.value, "/ws/clamp.muro", "darwin")?.glyph, "✓");

    store.markFileStale("/ws/clamp.muro");
    assert.equal(store.workspaceReport.value?.proved_count, 0);
    assert.equal(store.workspaceReport.value?.stale_count, 1);
    assert.equal(store.statusText.value, "Proofs: ✓ 0 · ✗ 0 · ? 0 · ◌ 1 stale");
    assert.equal(badgeForFilePath(store.workspaceReport.value, "/ws/clamp.muro", "darwin")?.glyph, "◌");

    store.filterProblemsOnly.value = true;
    assert.equal(store.filteredObligations.value.length, 1);
    store.filterVerifier.value = "lean";
    assert.equal(store.filteredObligations.value.length, 0);

    store.reset();
    assert.equal(store.statusText.value, undefined);
  });

  test("gutter marks follow each declaration's own verdict, freshness and file", () => {
    const failed = sampleObligation({
      name: "clamp_bad",
      verdict: { kind: "Failed" },
      range: { start_line: 7, start_col: 0, end_line: 9, end_col: 0 },
    });
    const bridged = sampleObligation({ name: "clamp_code", file_path: "/ws/Clamp.fs" });
    const stale = sampleObligation({ name: "clamp_old", freshness: { kind: "Stale" } });
    const report: VerificationWorkspaceReport = {
      generation: 1,
      verdict: { kind: "Failed" },
      freshness: { kind: "Current" },
      proved_count: 1,
      failed_count: 1,
      unknown_count: 0,
      stale_count: 1,
      files: [
        {
          file_path: "/ws/clamp.muro",
          verifier_id: "muro",
          generation: 1,
          verdict: { kind: "Failed" },
          freshness: { kind: "Current" },
          duration_ms: 15,
          obligations: [sampleObligation(), failed, bridged, stale],
          diagnostics: [],
          artifacts: [],
          witnesses: [],
        },
      ],
      coverage: [],
    };
    const marks = gutterMarksForFile(report, "/ws/sub/../clamp.muro", "linux");
    assert.deepEqual(
      marks.map((mark) => [mark.line, mark.badge.glyph]),
      [
        [1, "✓"],
        [7, "✗"],
        [1, "◌"],
      ],
      "the bridged obligation is drawn in Clamp.fs, not the book",
    );
    assert.equal(marks[1]?.badge.label, "Failed");
    assert.deepEqual(gutterMarksForFile(report, "/ws/CLAMP.muro", "linux"), [], "posix is case-sensitive");
    assert.equal(gutterMarksForFile(report, String.raw`/WS/CLAMP.muro`, "win32").length, 3);
    assert.deepEqual(gutterMarksForFile(undefined, "/ws/clamp.muro", "linux"), []);
  });

  test("paths.ts normalizes win32 case-insensitively and posix case-sensitively", () => {
    assert.equal(
      comparablePath(String.raw`C:\Repo\Sub\..\Clamp.muro`, "win32"),
      String.raw`c:\repo\clamp.muro`,
    );
    assert.equal(comparablePath("/Repo/Sub/../Clamp.muro", "linux"), "/Repo/Clamp.muro");
    assert.equal(fileNameOf(String.raw`C:\Repo\Clamp.muro`, "win32"), "Clamp.muro");
  });
});
