// Host boundary supplied by any consuming VS Code extension. Implements [LSP-VERIFY-UI].

import * as vscode from "vscode";
import { saveDirtyOrReject } from "../debug/launch-lifecycle";
import { comparablePath } from "../paths";
import { verifyCommands } from "./commands";
import type { VerifyCommands } from "./commands";
import type { ReadonlySignal } from "@preact/signals-core";
import type { VerificationWorkspaceReport, VerifierInfo } from "./wire-generated";

/** Adapter interface a consuming language extension passes to `registerVerifyUi`. */
export interface VerifyHost {
  /** Project display name supplied by the language host. */
  readonly projectOf: (filePath: string) => string | undefined;
  /** Single reactive source of available systems and their display names. */
  readonly verifiers: ReadonlySignal<readonly VerifierInfo[]>;
  /** Host command prefix (for example `"sharplsp"`). */
  readonly commandPrefix: string;
  /** Execute one `<prefix>.lspVerify.<action>` LSP command on the language server. */
  readonly executeCommand: (command: string, params: unknown) => Promise<unknown>;
  /** Subscribe to server-pushed `lspVerify/stateChanged` workspace reports. */
  readonly onStateChanged: (listener: (report: VerificationWorkspaceReport) => void) => vscode.Disposable;
}

/** Tools read from disk. Do not ask for a verdict on a rejected save. */
export function editorCommands(host: VerifyHost): VerifyCommands {
  const commands = verifyCommands(host);
  return {
    ...commands,
    verifyFile: async (path) => {
      const wanted = comparablePath(path, process.platform);
      const open = vscode.workspace.textDocuments.find(
        (doc) => doc.uri.scheme === "file" && comparablePath(doc.uri.fsPath, process.platform) === wanted,
      );
      const saved = await saveDirtyOrReject(
        open,
        (message) => {
          void vscode.window.showWarningMessage(message);
        },
        "Save the file before verifying it.",
      );
      return saved ? commands.verifyFile(path) : undefined;
    },
  };
}
