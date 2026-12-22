// Proof Explorer grouping and server command routing. Implements [LSP-VERIFY-TESTING].

import assert from "node:assert/strict";
import { verifyCommands } from "../commands";

suite("Proof Explorer grouping and verify commands", () => {
  test("verify requests go through the host's prefixed lspVerify commands", async () => {
    const calls: [string, unknown][] = [];
    const commands = verifyCommands({
      commandPrefix: "sharplsp",
      executeCommand: async (command, params) => {
        calls.push([command, params]);
        return calls.length;
      },
    });
    assert.equal(await commands.verifyFile("/ws/Ledger.proof"), 1);
    assert.equal(await commands.verifyWorkspace(), 2);
    assert.deepEqual(calls, [
      ["sharplsp.lspVerify.verifyFile", { file_path: "/ws/Ledger.proof" }],
      ["sharplsp.lspVerify.verifyWorkspace", {}],
    ]);
  });
});
