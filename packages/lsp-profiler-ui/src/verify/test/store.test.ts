// Unit tests for @nimblesite/lsp-profiler-ui verify store, freshness retirement, model-only labeling,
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
} from "../store";
import type { VerificationObligation, VerificationWorkspaceReport } from "../wire-generated";

function sampleObligation(overrides: Partial<VerificationObligation> = {}): VerificationObligation {
  return {
    id: "synthetic:/ws/clamp.synthetic:clamp_ok:0",
    name: "clamp_ok",
    verifier_id: "synthetic",
    kind: { kind: "Evidence" },
    verdict: { kind: "Proved" },
    freshness: { kind: "Current" },
    file_path: "/ws/clamp.synthetic",
    range: { start_line: 1, start_col: 0, end_line: 3, end_col: 0 },
    axioms: [],
    has_hole: false,
    parties: [],
    ...overrides,
  };
}

suite("verify store and verdict/freshness semantics", () => {
  test("verdict and freshness stay strictly separate; stale Proved never shows as Proved", () => {
    assert.equal(isEffectiveProved({ kind: "Proved" }, { kind: "Current" }), true);
    assert.equal(isEffectiveProved({ kind: "Proved" }, { kind: "Stale" }), false);
    assert.equal(isEffectiveProved({ kind: "Proved" }, { kind: "Running" }), false);

    const staleBadge = badgeForVerdict({ kind: "Proved" }, { kind: "Stale" });
    assert.equal(staleBadge.glyph, "◌");
    assert.ok(staleBadge.label.includes("Code changed since last check"));

    const fuelBadge = badgeForVerdict({ kind: "Unknown", reason: { kind: "OutOfFuel" } }, { kind: "Current" });
    assert.equal(fuelBadge.glyph, "⏱");
    assert.ok(fuelBadge.label.includes("Unknown"));
    assert.ok(fuelBadge.label.includes("reached the check limit"));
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
        proof_file: "/ws/Clamp.proof",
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
        proof_file: "/ws/Clamp.proof",
        proof_range: { start_line: 1, start_col: 0, end_line: 5, end_col: 0 },
        theorem_name: "clamp_within",
        drifted: true,
        drift_reason: "Line shifted",
        revision_matches: true,
      },
    });
    assert.ok(formatObligationLabel(drifted).includes("Unknown (source changed)"));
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
          file_path: "/ws/clamp.synthetic",
          verifier_id: "synthetic",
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
    assert.equal(store.statusText.value, "1 proved");
    assert.equal(badgeForFilePath(store.workspaceReport.value, "/ws/clamp.synthetic", "darwin")?.glyph, "✓");

    store.markFileStale("/ws/clamp.synthetic");
    assert.equal(store.workspaceReport.value?.proved_count, 0);
    assert.equal(store.workspaceReport.value?.stale_count, 1);
    assert.equal(store.statusText.value, undefined);
    assert.equal(badgeForFilePath(store.workspaceReport.value, "/ws/clamp.synthetic", "darwin")?.glyph, "◌");

    assert.equal(store.tree.value.length, 1);
    assert.equal(store.tree.value[0]?.kind, "unlinked");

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
    const stale = sampleObligation({
      range: { ...failed.range, start_line: 8 },
      name: "clamp_old",
      freshness: { kind: "Stale" },
    });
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
          file_path: "/ws/clamp.synthetic",
          verifier_id: "synthetic",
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
    const marks = gutterMarksForFile(report, "/ws/sub/../clamp.synthetic", "linux");
    assert.deepEqual(
      marks.map((mark) => [mark.line, mark.badge.glyph]),
      [
        [1, "✓"],
        [7, "✗"],
        [8, "◌"],
      ],
      "the bridged obligation is drawn in Clamp.fs, not the book",
    );
    assert.equal(marks[1]?.badge.label, "Failed");
    assert.deepEqual(gutterMarksForFile(report, "/ws/CLAMP.synthetic", "linux"), [], "posix is case-sensitive");
    assert.equal(gutterMarksForFile(report, String.raw`/WS/CLAMP.synthetic`, "win32").length, 3);
    assert.deepEqual(gutterMarksForFile(undefined, "/ws/clamp.synthetic", "linux"), []);
  });

  test("paths.ts normalizes win32 case-insensitively and posix case-sensitively", () => {
    assert.equal(comparablePath(String.raw`C:\Repo\Sub\..\Clamp.synthetic`, "win32"), String.raw`c:\repo\clamp.synthetic`);
    assert.equal(comparablePath("/Repo/Sub/../Clamp.synthetic", "linux"), "/Repo/Clamp.synthetic");
    assert.equal(fileNameOf(String.raw`C:\Repo\Clamp.synthetic`, "win32"), "Clamp.synthetic");
  });
});
