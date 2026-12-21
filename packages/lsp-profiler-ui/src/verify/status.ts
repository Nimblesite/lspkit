// Reactive VS Code status bar item for verification totals. Implements [LSP-VERIFY-UI].

import { effect } from "@preact/signals-core";
import * as vscode from "vscode";
import type { VerifyStore } from "./store";

/** Status bar priority placing the proof pill beside other language status items. */
const STATUS_PRIORITY = 50;

/** Reactive verification status bar item (hidden when no verifiers are active). */
export class VerifyStatusBar implements vscode.Disposable {
  private readonly item: vscode.StatusBarItem;
  private readonly stopEffect: () => void;

  /** Mount the status bar item backed by `store`. */
  public constructor(store: VerifyStore, clickCommand: string) {
    this.item = vscode.window.createStatusBarItem(vscode.StatusBarAlignment.Left, STATUS_PRIORITY);
    this.item.command = clickCommand;
    this.stopEffect = effect(() => {
      const text = store.statusText.value;
      if (text === undefined) {
        this.item.hide();
        return;
      }
      this.item.text = `$(shield) ${text}`;
      this.item.show();
    });
  }

  /** Dispose the status bar item and its signal subscription. */
  public dispose(): void {
    this.stopEffect();
    this.item.dispose();
  }
}
