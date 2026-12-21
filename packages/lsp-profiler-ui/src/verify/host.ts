// Host boundary supplied by any consuming VS Code extension. Implements [LSP-VERIFY-UI].

import type * as vscode from "vscode";
import type { VerificationWorkspaceReport } from "./wire-generated";

/** Adapter interface a consuming language extension passes to `registerVerifyUi`. */
export interface VerifyHost {
  /** Host command prefix (for example `"sharplsp"`). */
  readonly commandPrefix: string;
  /** Execute one `<prefix>.lspVerify.<action>` LSP command on the language server. */
  readonly executeCommand: (command: string, params: unknown) => Promise<unknown>;
  /** Subscribe to server-pushed `lspVerify/stateChanged` workspace reports. */
  readonly onStateChanged: (listener: (report: VerificationWorkspaceReport) => void) => vscode.Disposable;
}
