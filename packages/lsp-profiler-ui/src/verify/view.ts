// Lifetime of reactive verification views. [LSP-VERIFY-UI]

import type { ReadonlySignal } from "@preact/signals-core";
import * as vscode from "vscode";
import type { VerifyStore } from "./store";

/** One subscription per provider, released with its event emitter. */
export abstract class VerificationView implements vscode.Disposable {
  private readonly emitter = new vscode.EventEmitter<undefined>();
  private readonly unsubscribe: () => void;
  protected readonly change = this.emitter.event;
  protected readonly store: VerifyStore;

  protected constructor(store: VerifyStore, projection: ReadonlySignal<unknown>) {
    this.store = store;
    this.unsubscribe = projection.subscribe(() => {
      this.emitter.fire(undefined);
    });
  }

  /** Stop observing before releasing the emitter. */
  public dispose(): void {
    this.unsubscribe();
    this.emitter.dispose();
  }
}
