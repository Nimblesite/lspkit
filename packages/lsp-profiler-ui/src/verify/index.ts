// Verify surface of @nimblesite/lsp-profiler-ui, exported as `verify`. Implements [LSP-VERIFY-UI].

import * as vscode from "vscode";
import { batch } from "@preact/signals-core";
import type { VerifyCommands } from "./commands";
import { editorCommands } from "./host";
import { VerifyFileDecorationProvider } from "./decorations";
import { ProofExplorerProvider } from "./explorer";
import { VerifyGutterDecorations } from "./gutter";
import type { VerifyHost } from "./host";
import { VerifyStatusBar } from "./status";
import type { VerifyStore } from "./store";
import { createVerifyStore } from "./store";

export type { VerifyHost } from "./host";
export type { ProofTreeNode } from "./tree";
export { verifyCommands } from "./commands";
export type { VerifyCommands } from "./commands";
export { VerifyFileDecorationProvider } from "./decorations";
export { ProofExplorerProvider } from "./explorer";
export { VerifyGutterDecorations } from "./gutter";
export { VerifyStatusBar } from "./status";
export { fileNameOf } from "../paths";
export type { GutterMark, ProofBadge, VerifyStore } from "./store";
export {
  badgeForFilePath,
  badgeForVerdict,
  createVerifyStore,
  formatObligationLabel,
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
export function registerVerifyUi(context: vscode.ExtensionContext, host: VerifyHost, options: VerifyUiOptions): VerifyUi {
  const store = createVerifyStore(host);
  const explorer = new ProofExplorerProvider(store);
  const decorations = new VerifyFileDecorationProvider(store);
  const subscriptions = mountSubscriptions(host, store, { explorer, decorations, options });
  const lifetime = new vscode.Disposable(() => { disposeAll(store, subscriptions); });
  context.subscriptions.push(lifetime);
  return {
    store,
    explorer,
    decorations,
    ...editorCommands(host),
    dispose: (): void => {
      lifetime.dispose();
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
function mountSubscriptions(host: VerifyHost, store: VerifyStore, mounted: MountedProviders): Closable[] {
  const statusBar = new VerifyStatusBar(store, mounted.options.statusCommand);
  return [
    mounted.explorer,
    mounted.decorations,
    statusBar,
    new VerifyGutterDecorations(store),
    vscode.window.registerTreeDataProvider(mounted.options.viewId, mounted.explorer),
    vscode.window.registerFileDecorationProvider(mounted.decorations),

    vscode.workspace.onDidChangeTextDocument(({ document, contentChanges }) => {
      if (contentChanges.length > 0 && document.uri.scheme === "file") {
        store.markFileStale(document.uri.fsPath);
      }
    }),
    subscribeReports(host, store),
  ];
}

/** Dispose every subscription and reset `store`. */
function disposeAll(store: VerifyStore, disposables: readonly Closable[]): void {
  for (const disposable of disposables) {
    disposable.dispose();
  }
  store.reset();
}

function subscribeReports(host: VerifyHost, store: VerifyStore): Closable {
  return host.onStateChanged((report) => {
    batch(() => {
      store.applyReport(report);
      for (const doc of vscode.workspace.textDocuments) {
        if (doc.isDirty && doc.uri.scheme === "file") {
          store.markFileStale(doc.uri.fsPath);
        }
      }
    });
  });
}
