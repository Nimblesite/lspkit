// Tests for [PROF-MEMORY-ONE-CAPTURE] (UI leg). See docs/specs/LSP-PROFILER-SPEC.md
/**
 * SharpLsp #664: two heap captures of one process ran at once. The autopilot
 * already waited for an operation in flight, but the manual Snapshot / Compare /
 * GC / References commands did not, so a click during an automatic capture sent
 * a second capture request. A manual command that finds one in flight is now
 * refused with a message, and sends nothing.
 */

import * as assert from "node:assert";
import { once } from "node:events";
import type * as vscode from "vscode";
import { handleMemoryDiff, handleMemorySnapshot } from "../../memory-inspect-commands";
import { createProfilerStore } from "../../store";
import type { MemoryResult } from "../../wire-generated";
import { fakeHost, fakeLanguageClient, nextMicrotask, seedSignal } from "./test-helpers";

/** A completed snapshot answer from a direct runtime. */
function completedSnapshot(): unknown {
  const result: MemoryResult = {
    memory_session_id: "m-664",
    outcome: {
      kind: "Snapshot",
      snapshot: { snapshot_id: "s-1", current_bytes: 1, peak_bytes: 1, object_count: 1, gc_generations: [0, 0, 0], sites: [] },
      timeline: [],
      trending_upward: false,
    },
    diagnostics: [],
  };
  return { kind: "Completed", result };
}

suite("Memory UI — one capture at a time (SharpLsp #664)", () => {
  test("a manual capture while one is in flight sends nothing, and a later one is sent", async () => {
    const commands: string[] = [];
    const gate = new EventTarget();
    const store = createProfilerStore(fakeHost());
    seedSignal(store.client, fakeLanguageClient({
      isRunning: (): boolean => true,
      onDidChangeState: (): vscode.Disposable => ({ dispose: (): undefined => undefined }),
      sendRequest: async (_method: string, params: { command: string }): Promise<unknown> => {
        commands.push(params.command);
        await once(gate, "release");
        return completedSnapshot();
      },
    }));
    store.memoryTrackingActive("m-664");

    const first = handleMemorySnapshot(store);
    await nextMicrotask();
    await nextMicrotask();
    assert.strictEqual(commands.length, 1, "the first capture is sent");

    // A Compare and a second Snapshot clicked while the first is running.
    await handleMemoryDiff(store);
    await handleMemorySnapshot(store);
    assert.strictEqual(commands.length, 1, "a capture in flight refuses another; nothing more is sent");

    gate.dispatchEvent(new Event("release"));
    await first;

    // With the first answered, the next capture goes out.
    const later = handleMemorySnapshot(store);
    await nextMicrotask();
    await nextMicrotask();
    assert.strictEqual(commands.length, 2, "a capture after the first has answered is sent");
    gate.dispatchEvent(new Event("release"));
    await later;
    store.memoryTrackingStopped();
  });
});
