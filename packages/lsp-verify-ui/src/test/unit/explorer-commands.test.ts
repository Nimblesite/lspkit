// Proof Explorer grouping and server command routing. Implements [LSP-VERIFY-TESTING].

import assert from "node:assert/strict";
import { verifyCommands } from "../../commands";
import { groupFilesByVerifier } from "../../store";
import type { VerificationFileReport, VerificationWorkspaceReport } from "../../wire-generated";

function file(path: string, verifierId: string): VerificationFileReport {
  return {
    file_path: path,
    verifier_id: verifierId,
    generation: 1,
    verdict: { kind: "Proved" },
    freshness: { kind: "Current" },
    duration_ms: 1,
    obligations: [],
    diagnostics: [],
    artifacts: [],
    witnesses: [],
  };
}

function workspace(files: VerificationFileReport[]): VerificationWorkspaceReport {
  return {
    generation: 1,
    verdict: { kind: "Proved" },
    freshness: { kind: "Current" },
    proved_count: 0,
    failed_count: 0,
    unknown_count: 0,
    stale_count: 0,
    files,
    coverage: [],
  };
}

suite("Proof Explorer grouping and verify commands", () => {
  test("files group under their verifier, in report order, honoring the filter", () => {
    const report = workspace([
      file("/ws/a.muro", "muro"),
      file("/ws/b.lean", "lean"),
      file("/ws/c.muro", "muro"),
      file("/ws/Laws.json", "leantesting"),
    ]);
    const groups = groupFilesByVerifier(report, undefined);
    assert.deepEqual(
      groups.map((group) => [group.verifierId, group.files.map((entry) => entry.file_path)]),
      [
        ["muro", ["/ws/a.muro", "/ws/c.muro"]],
        ["lean", ["/ws/b.lean"]],
        ["leantesting", ["/ws/Laws.json"]],
      ],
    );
    const lean = groupFilesByVerifier(report, "lean");
    assert.deepEqual(lean.map((group) => group.verifierId), ["lean"]);
    assert.deepEqual(groupFilesByVerifier(report, "sizzle"), [], "a filter with no files hides every root");
    assert.deepEqual(groupFilesByVerifier(undefined, undefined), [], "no report, no roots");
  });

  test("verify requests go through the host's prefixed lspVerify commands", async () => {
    const calls: [string, unknown][] = [];
    const commands = verifyCommands({
      commandPrefix: "sharplsp",
      executeCommand: async (command, params) => {
        calls.push([command, params]);
        return calls.length;
      },
    });
    assert.equal(await commands.verifyFile("/ws/Ledger.muro"), 1);
    assert.equal(await commands.verifyWorkspace(), 2);
    assert.deepEqual(calls, [
      ["sharplsp.lspVerify.verifyFile", { file_path: "/ws/Ledger.muro" }],
      ["sharplsp.lspVerify.verifyWorkspace", {}],
    ]);
  });
});
