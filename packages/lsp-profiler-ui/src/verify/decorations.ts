// Reactive file decoration badges for Solution Explorer and editor tabs.
// Implements [LSP-VERIFY-UI].

import { VerificationView } from "./view";
import * as vscode from "vscode";
import type { VerifyStore } from "./store";

/** Reactive file decoration badges driven by the shared mark index. */
export class VerifyFileDecorationProvider extends VerificationView implements vscode.FileDecorationProvider {
  /** Invalidate tracked paths whenever marks change. */
  public readonly onDidChangeFileDecorations = this.change;

  public constructor(store: VerifyStore) {
    super(store, store.marks);
  }

  /** Provide a concise proof badge for tracked proof or bridged files. */
  public provideFileDecoration(uri: vscode.Uri): vscode.FileDecoration | undefined {
    const badge = this.store.marks.value.badge(uri.fsPath);
    if (badge === undefined) {
      return undefined;
    }
    return new vscode.FileDecoration(badge.glyph, badge.label, new vscode.ThemeColor(badge.colorId));
  }
}
