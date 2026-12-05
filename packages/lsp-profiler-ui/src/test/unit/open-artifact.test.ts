// Tests [PROF-EXPORT]: server-driven openArtifact capability gating and dispatch.
import * as assert from "node:assert";
import type { LanguageClient } from "vscode-languageclient/node";
import { installIds, lsp } from "../../ids";
import { bindArtifactClient, openArtifactOrFallback, requestOpenArtifact, supportsOpenArtifact } from "../../open-artifact";

interface CapturedCall {
  readonly method: string;
  readonly params: unknown;
}

function isLanguageClient(value: unknown): value is LanguageClient {
  return typeof value === "object" && value !== null;
}

function fakeClient(
  running: boolean,
  commands: readonly string[],
  reply: unknown,
): { client: LanguageClient; calls: CapturedCall[] } {
  const calls: CapturedCall[] = [];
  const stub: unknown = {
    isRunning: (): boolean => running,
    initializeResult: { capabilities: { executeCommandProvider: { commands: [...commands] } } },
    sendRequest: async (method: string, params: unknown): Promise<unknown> => {
      calls.push({ method, params });
      return reply;
    },
  };
  if (!isLanguageClient(stub)) {
    throw new Error("stub must be an object");
  }
  return { client: stub, calls };
}

suite("openArtifact server command dispatch [PROF-EXPORT]", () => {
  suiteSetup(() => {
    installIds({ idPrefix: "lspui", brand: "LspUi", configSection: "lspui", debugType: "lspui-debug" });
  });

  test("returns false without sending when client is absent, stopped, or lacks capability", async () => {
    assert.strictEqual(supportsOpenArtifact(undefined), false);
    assert.strictEqual(await requestOpenArtifact(undefined, "/tmp/a.svg"), false);

    const stopped = fakeClient(false, [lsp("openArtifact")], { uri: "file:///tmp/a.svg", opened: true });
    assert.strictEqual(await requestOpenArtifact(stopped.client, "/tmp/a.svg"), false);
    assert.strictEqual(stopped.calls.length, 0);

    const oldServer = fakeClient(true, [lsp("cpu.start")], { uri: "file:///tmp/a.svg", opened: true });
    assert.strictEqual(await requestOpenArtifact(oldServer.client, "/tmp/a.svg"), false);
    assert.strictEqual(oldServer.calls.length, 0);
  });

  test("dispatches openArtifact with optional external flag and reflects server reply", async () => {
    const ok = fakeClient(true, [lsp("openArtifact")], { uri: "file:///tmp/a.svg", opened: true });
    assert.strictEqual(await requestOpenArtifact(ok.client, "/tmp/a.svg", true), true);
    assert.deepStrictEqual(ok.calls[0], {
      method: "workspace/executeCommand",
      params: { command: "lspui.lspProfiler.openArtifact", arguments: [{ path: "/tmp/a.svg", external: true }] },
    });

    const inferred = fakeClient(true, [lsp("openArtifact")], { uri: "file:///tmp/a.cpuprofile", opened: true });
    assert.strictEqual(await requestOpenArtifact(inferred.client, "/tmp/a.cpuprofile"), true);
    assert.deepStrictEqual(inferred.calls[0], {
      method: "workspace/executeCommand",
      params: { command: "lspui.lspProfiler.openArtifact", arguments: [{ path: "/tmp/a.cpuprofile" }] },
    });

    const declined = fakeClient(true, [lsp("openArtifact")], { uri: "file:///tmp/a.svg", opened: false });
    assert.strictEqual(await requestOpenArtifact(declined.client, "/tmp/a.svg"), false);
  });

  test("openArtifactOrFallback skips fallback when server opens, runs fallback otherwise", async () => {
    let fallbackRuns = 0;
    const ok = fakeClient(true, [lsp("openArtifact")], { uri: "file:///tmp/a.svg", opened: true });
    bindArtifactClient(() => ok.client);
    await openArtifactOrFallback("/tmp/a.svg", true, () => { fallbackRuns += 1; });
    assert.strictEqual(fallbackRuns, 0);

    const declined = fakeClient(true, [lsp("openArtifact")], { uri: "file:///tmp/a.svg", opened: false });
    bindArtifactClient(() => declined.client);
    await openArtifactOrFallback("/tmp/a.svg", true, () => { fallbackRuns += 1; });
    assert.strictEqual(fallbackRuns, 1);

    bindArtifactClient(null);
    await openArtifactOrFallback("/tmp/a.svg", false, () => { fallbackRuns += 1; });
    assert.strictEqual(fallbackRuns, 2);
  });
});
