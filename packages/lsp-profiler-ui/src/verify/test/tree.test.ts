// [LSP-VERIFY-GENERIC] [LSP-VERIFY-UI] A host system the editor has never seen.
import assert from "node:assert/strict";
import { signal } from "@preact/signals-core";
import { nodeLabel } from "../tree";
import type { ProofTreeNode } from "../tree";
import type { VerificationObligation, VerificationWorkspaceReport, VerifierInfo } from "../wire-generated";
import { badgeForFilePath, createVerifyStore, gutterMarksForFile } from "../store";

const span = { start_line: 7, start_col: 0, end_line: 8, end_col: 0 };

/** A real source link shape, independent of the system's identity. */
function linked(source: string, system: string): VerificationObligation {
  const file = `/proofs/${system}`;
  return {
    id: system,
    verifier_id: system,
    file_path: file,
    range: span,
    name: "law",
    detail: "Within range",
    kind: { kind: "Evidence" },
    freshness: { kind: "Current" },
    verdict: { kind: "Proved" },
    axioms: [],
    has_hole: false,
    parties: [],
    bridge: {
      symbol_name: "Limits.clamp",
      source_file: source,
      source_range: span,
      proof_file: file,
      proof_range: span,
      source_language: { kind: source.endsWith(".fs") ? "FSharp" : "CSharp" },
      theorem_name: "law",
      drifted: false,
      revision_matches: true,
    },
  };
}

function report(...rows: VerificationObligation[]): VerificationWorkspaceReport {
  return {
    generation: 3,
    verdict: { kind: "Proved" },
    freshness: { kind: "Current" },
    proved_count: rows.length,
    failed_count: 0,
    unknown_count: 0,
    stale_count: 0,
    coverage: [],
    files: rows.map((row) => ({
      file_path: row.file_path,
      verifier_id: row.verifier_id,
      generation: 3,
      verdict: row.verdict,
      freshness: row.freshness,
      duration_ms: 1,
      obligations: [row],
      diagnostics: [],
      artifacts: [],
      witnesses: [],
    })),
  };
}

suite("generic code guarantees", () => {
  for (const source of ["/Å/Types.fs", "/Ω/Types.cs"]) {
    test(`unknown system marks linked code and retires it on edit: ${source}`, () => {
      const store = createVerifyStore();
      store.workspaceReport.value = report(linked(source, "new-system"));
      const marks = (): string[] => gutterMarksForFile(store.workspaceReport.value, source).map((mark) => mark.badge.glyph);
      assert.deepEqual(marks(), ["✓"]);
      assert.equal(badgeForFilePath(store.workspaceReport.value, source)?.glyph, "✓");
      store.markFileStale(source);
      assert.deepEqual(marks(), ["◌"]);
      assert.equal(store.statusText.value, undefined);
      assert.equal(badgeForFilePath(store.workspaceReport.value, source)?.glyph, "◌");
    });
  }
});

function info(id: string, name: string): VerifierInfo {
  return {
    id,
    display_name: name,
    summary: name,
    extensions: [],
    manifest_files: [],
    enabled: true,
    available: true,
    install_hint: "",
    homepage: "",
    capabilities: {
      batch_check: true,
      code_generation: false,
      code_bridge: true,
      counterexamples: false,
      axiom_audit: false,
    },
  };
}

function children(node: ProofTreeNode): ProofTreeNode[] {
  assert.ok(node.kind !== "obligation");
  return node.children;
}

function leaves(nodes: ProofTreeNode[]): VerificationObligation[] {
  return nodes.flatMap((node) => (node.kind === "obligation" ? [node.obligation] : leaves(node.children)));
}

suite("code-first explorer [LSP-VERIFY-GENERIC]", () => {
  const source = "/base/Types.fs";
  const first = linked(source, "unknown-a");
  const second = linked(source, "unknown-b");
  const model = { ...linked("/unlinked", "unknown-c"), bridge: undefined };
  const projectOf = (path: string): string | undefined => (path === source ? "Base" : undefined);

  test("project, method, statement and display names react to metadata", () => {
    const verifiers = signal<VerifierInfo[]>([]);
    const store = createVerifyStore({ projectOf, verifiers });
    assert.deepEqual(store.tree.value, []);
    store.applyReport(report(model, first, second));
    assert.deepEqual(
      store.tree.value.map((node) => nodeLabel(node)),
      ["Base", "Not linked to code"],
    );
    const method = (): ProofTreeNode => children(store.tree.value[0])[0];
    assert.equal(nodeLabel(method()), "Limits.clamp");
    const systems = (): (string | undefined)[] =>
      children(method()).map((node) => (node.kind === "obligation" ? node.origin : undefined));
    assert.deepEqual(systems(), [undefined, undefined]);
    verifiers.value = [info(first.verifier_id, "X"), info(second.verifier_id, "Y")];
    assert.deepEqual(systems(), ["X", "Y"]);
    assert.deepEqual(
      children(method()).map((node) => nodeLabel(node)),
      ["Within range", "Within range"],
    );
    assert.equal(badgeForFilePath(store.workspaceReport.value, "/unlinked"), undefined);
    store.reset();
    assert.deepEqual(store.tree.value, []);
  });

  test("a standalone proof names its system and project, whichever of them is known", () => {
    const verifiers = signal<VerifierInfo[]>([]);
    const at = (file_path: string): VerificationObligation => ({ ...model, file_path });
    const files = ["/shop/a.x", "/stock/a.x", "/nowhere/a.x"];
    const projects = new Map([
      ["/shop/a.x", "Shop"],
      ["/stock/a.x", "Stock"],
    ]);
    const store = createVerifyStore({ projectOf: (path) => projects.get(path), verifiers });
    store.applyReport(report(...files.map((path) => at(path))));
    const origins = (): (string | undefined)[] =>
      children(store.tree.value[0]).map((node) => (node.kind === "obligation" ? node.origin : undefined));
    assert.deepEqual(origins(), ["Shop", "Stock", ""]);
    verifiers.value = [info(model.verifier_id, "Z")];
    assert.deepEqual(origins(), ["Z · Shop", "Z · Stock", "Z"], "equal statements stay apart");
    assert.deepEqual(
      children(store.tree.value[0]).map((node) => nodeLabel(node)),
      ["Within range", "Within range", "Within range"],
    );
  });

  test("project partition preserves every occurrence, including repeated statements", () => {
    const rows = [first, second, model, linked("/other", "d"), linked("/outside", "e")];
    const store = createVerifyStore({
      projectOf: (path) => (path === "/other" ? "Other" : projectOf(path)),
      verifiers: signal([]),
    });
    for (let mask = 0; mask < 32; mask += 1) {
      const selected = rows.filter((_, index) => Math.floor(mask / 2 ** index) % 2 !== 0);
      const input = [...selected, ...selected];
      store.workspaceReport.value = report(...input);
      const output = leaves(store.tree.value);
      assert.equal(output.length, input.length);
      for (const row of selected) {
        assert.equal(output.filter((value) => value === row).length, 2);
      }
    }
    assert.deepEqual(
      store.tree.value.map((node) => nodeLabel(node)),
      ["Base", "Other", "Outside a project", "Not linked to code"],
    );
  });

  test("overlapping marks show the worst verdict in either order and reject old pushes", () => {
    const failed: VerificationObligation = { ...second, verdict: { kind: "Failed" } };
    const store = createVerifyStore();
    for (const pair of [
      [first, failed],
      [failed, first],
    ]) {
      const snapshot = report(...pair);
      assert.equal(badgeForFilePath(snapshot, source)?.glyph, "✗");
      assert.deepEqual(
        gutterMarksForFile(snapshot, source).map((mark) => mark.badge.glyph),
        ["✗"],
      );
    }
    const initial = report(first);
    store.applyReport(initial);
    store.markFileStale(source);
    store.applyReport(initial);
    store.applyReport({ ...initial, generation: 2 });
    assert.equal(store.statusText.value, undefined);
    store.applyReport({ ...initial, generation: 4 });
    assert.equal(store.statusText.value, "1 proved");
    store.applyReport({ ...report(first, failed), generation: 5, proved_count: 1, failed_count: 1 });
    store.markFileStale(source);
    assert.equal(store.statusText.value, "1 failed", "a failure stands until a check says otherwise");
    assert.equal(store.workspaceReport.value?.stale_count, 2);
  });
});

/** [LSP-VERIFY-PROOFS] Exhaust the Boolean inputs to sourceCheck_iff. */
test("only a matching current proof can mark source green", () => {
  const source = "/workspace/Limits.fs";
  const row = linked(source, "new-system");
  assert.ok(row.bridge);
  const verdicts = [{ kind: "Proved" }, { kind: "Failed" }, { kind: "Unknown", reason: { kind: "Timeout" } }] as const;
  for (const verdict of verdicts) {
    for (const kind of ["Stale", "Running", "Current"] as const) {
      for (const drifted of [true, false]) {
        for (const revision_matches of [true, false]) {
          const bridge = { ...row.bridge, drifted, revision_matches };
          const result = report({ ...row, bridge, verdict, freshness: { kind } });
          const expected = verdict.kind === "Proved" && kind === "Current" && !drifted && revision_matches;
          assert.equal(badgeForFilePath(result, source)?.glyph === "✓", expected);
          assert.equal(gutterMarksForFile(result, source)[0].badge.glyph === "✓", expected);
        }
      }
    }
  }
});
