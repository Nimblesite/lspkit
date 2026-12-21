// Public surface of @nimblesite/lsp-verify-ui. Implements [LSP-VERIFY-UI].

import * as vscode from "vscode";
import type { VerifyCommands } from "./commands";
import { verifyCommands } from "./commands";
import { VerifyFileDecorationProvider } from "./decorations";
import { ProofExplorerProvider } from "./explorer";
import { VerifyGutterDecorations } from "./gutter";
import type { VerifyHost } from "./host";
import { VerifyStatusBar } from "./status";
import type { VerifyStore } from "./store";
import { createVerifyStore } from "./store";

export type { VerifyHost } from "./host";
export type { ProofTreeNode } from "./explorer";
export { verifyCommands } from "./commands";
export type { VerifyCommands } from "./commands";
export { VerifyFileDecorationProvider } from "./decorations";
export { ProofExplorerProvider } from "./explorer";
export { VerifyGutterDecorations } from "./gutter";
export { VerifyStatusBar } from "./status";
export { comparablePath, fileNameOf, pathRules } from "./paths";
export type { GutterMark, ProofBadge, VerifierGroup, VerifyStore } from "./store";
export {
  badgeForFilePath,
  badgeForVerdict,
  createVerifyStore,
  formatObligationLabel,
  groupFilesByVerifier,
  gutterMarksForFile,
  formatUnknownReason,
  isEffectiveProved,
  isModelOnlyObligation,
} from "./store";
export type * as Wire from "./wire-generated";
export { ERROR_CODES, METHODS } from "./wire-generated";

/** Registration options passed to `registerVerifyUi`. */
export interface VerifyUiOptions {
  /** Tree view ID registered in the host extension manifest. */
  readonly viewId: string;
  /** Command executed when clicking the verification status bar pill. */
  readonly statusCommand: string;
}

/** Mounted verification UI components and disposer. */
export interface VerifyUi extends VerifyCommands {
  /** Reactive single-root verification store. */
  readonly store: VerifyStore;
  /** Proof Explorer tree data provider. */
  readonly explorer: ProofExplorerProvider;
  /** Reactive file decoration badge provider. */
  readonly decorations: VerifyFileDecorationProvider;
  /** Tear down every registered UI provider and reset state. */
  readonly dispose: () => void;
}

/** Minimal structural disposable contract. */
interface Closable {
  dispose: () => void;
}

/** Mount Proof Explorer, reactive file badges, gutter icons and status bar for `host`. */
export function registerVerifyUi(
  context: vscode.ExtensionContext,
  host: VerifyHost,
  options: VerifyUiOptions,
): VerifyUi {
  const store = createVerifyStore();
  const explorer = new ProofExplorerProvider(store);
  const decorations = new VerifyFileDecorationProvider(store);
  const subscriptions = mountSubscriptions(host, store, { explorer, decorations, options });
  context.subscriptions.push(...subscriptions);
  return {
    store,
    explorer,
    decorations,
    ...verifyCommands(host),
    dispose: (): void => {
      disposeAll(store, subscriptions);
    },
  };
}

/** Mounted providers bundled for subscription registration. */
interface MountedProviders {
  readonly explorer: ProofExplorerProvider;
  readonly decorations: VerifyFileDecorationProvider;
  readonly options: VerifyUiOptions;
}

/** Register VS Code providers and server state listener into one disposable list. */
function mountSubscriptions(
  host: VerifyHost,
  store: VerifyStore,
  mounted: MountedProviders,
): Closable[] {
  const statusBar = new VerifyStatusBar(store, mounted.options.statusCommand);
  return [
    mounted.explorer,
    mounted.decorations,
    statusBar,
    new VerifyGutterDecorations(store),
    vscode.window.registerTreeDataProvider(mounted.options.viewId, mounted.explorer),
    vscode.window.registerFileDecorationProvider(mounted.decorations),
    host.onStateChanged((report) => {
      store.workspaceReport.value = report;
    }),
  ];
}

/** Dispose every subscription and reset `store`. */
function disposeAll(store: VerifyStore, disposables: readonly Closable[]): void {
  for (const disposable of disposables) {
    disposable.dispose();
  }
  store.reset();
}
