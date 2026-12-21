// Server verification calls through the host's `<prefix>.lspVerify.*` commands.
// Implements [LSP-VERIFY-UI], [LSP-VERIFY-WIRE-METHODS].

import type { VerifyHost } from "./host";
import type { VerifyFileParams, VerifyWorkspaceParams } from "./wire-generated";

/** Verification requests a consuming extension binds to its own commands. */
export interface VerifyCommands {
  /** Verify one file on the server; the result arrives as a state push. */
  readonly verifyFile: (filePath: string) => Promise<unknown>;
  /** Verify every proof file in the workspace; the result arrives as one state push. */
  readonly verifyWorkspace: () => Promise<unknown>;
}

/** Verification requests sent through `host.executeCommand`. */
export function verifyCommands(host: Pick<VerifyHost, "commandPrefix" | "executeCommand">): VerifyCommands {
  const run = async (action: string, params: unknown): Promise<unknown> =>
    host.executeCommand(`${host.commandPrefix}.lspVerify.${action}`, params);
  return {
    verifyFile: async (filePath: string): Promise<unknown> => {
      const params: VerifyFileParams = { file_path: filePath };
      return run("verifyFile", params);
    },
    verifyWorkspace: async (): Promise<unknown> => {
      const params: VerifyWorkspaceParams = {};
      return run("verifyWorkspace", params);
    },
  };
}
