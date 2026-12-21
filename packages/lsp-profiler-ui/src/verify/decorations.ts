// Reactive file decoration badges for Solution Explorer and editor tabs.
// Implements [LSP-VERIFY-UI].

import { effect } from "@preact/signals-core";
import * as vscode from "vscode";
import type { VerifyStore } from "./store";
import { badgeForFilePath } from "./store";

/** Reactive file decoration badges driven by `VerifyStore` signals. */
export class VerifyFileDecorationProvider
  implements vscode.FileDecorationProvider, vscode.Disposable
{
  private readonly emitter = new vscode.EventEmitter<vscode.Uri | vscode.Uri[] | undefined>();
  private readonly stopEffect: () => void;
  private readonly store: VerifyStore;

  /** Fires whenever workspace verification reports change. */
  public readonly onDidChangeFileDecorations = this.emitter.event;

  /** Bind file badges to `store`. */
  public constructor(store: VerifyStore) {
    this.store = store;
    this.stopEffect = effect(() => {
      observeValue(this.store.workspaceReport.value);
      this.emitter.fire(undefined);
    });
  }

  /** Provide a concise proof badge for tracked proof or bridged files. */
  public provideFileDecoration(uri: vscode.Uri): vscode.FileDecoration | undefined {
    const badge = badgeForFilePath(this.store.workspaceReport.value, uri.fsPath);
    if (badge === undefined) {
      return undefined;
    }
    return new vscode.FileDecoration(
      badge.glyph,
      badge.label,
      new vscode.ThemeColor(badge.colorId),
    );
  }

  /** Release reactive subscription and emitter. */
  public dispose(): void {
    this.stopEffect();
    this.emitter.dispose();
  }
}

/** Read a signal value inside an `effect()` so Preact tracks the dependency. */
function observeValue(value: unknown): boolean {
  return value !== undefined;
}
