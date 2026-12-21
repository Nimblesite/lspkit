// Proof Explorer TreeDataProvider driven by VerifyStore signals.
// Implements [LSP-VERIFY-UI].

import { effect } from "@preact/signals-core";
import * as vscode from "vscode";
import { fileNameOf } from "./paths";
import type { VerifyStore } from "./store";
import { badgeForVerdict, formatObligationLabel } from "./store";
import type { VerificationFileReport, VerificationObligation } from "./wire-generated";

/** Node variants rendered in the Proof Explorer tree. */
export type ProofTreeNode =
  | { readonly kind: "verifier"; readonly verifierId: string; readonly files: readonly VerificationFileReport[] }
  | { readonly kind: "file"; readonly report: VerificationFileReport }
  | { readonly kind: "obligation"; readonly obligation: VerificationObligation };

/** Reactive Proof Explorer tree backed by `VerifyStore` signals. */
export class ProofExplorerProvider implements vscode.TreeDataProvider<ProofTreeNode>, vscode.Disposable {
  private readonly emitter = new vscode.EventEmitter<ProofTreeNode | undefined>();
  private readonly stopEffect: () => void;
  private readonly store: VerifyStore;

  /** Fires whenever verification signals update. */
  public readonly onDidChangeTreeData = this.emitter.event;

  /** Bind the tree provider to `store`. */
  public constructor(store: VerifyStore) {
    this.store = store;
    this.stopEffect = effect(() => {
      observeSignals(
        this.store.workspaceReport.value,
        this.store.filterVerifier.value,
        this.store.filterProblemsOnly.value,
      );
      this.emitter.fire(undefined);
    });
  }

  /** Render one tree node as a VS Code `TreeItem`. */
  public getTreeItem(element: ProofTreeNode): vscode.TreeItem {
    if (element.kind === "verifier") {
      return buildVerifierItem(element.verifierId, element.files.length);
    }
    if (element.kind === "file") {
      return buildFileItem(element.report);
    }
    return buildObligationItem(element.obligation);
  }

  /** Return root verifier groups or child nodes for `element`. */
  public getChildren(element?: ProofTreeNode): ProofTreeNode[] {
    if (element === undefined) {
      return buildRootVerifierNodes(this.store);
    }
    if (element.kind === "verifier") {
      return element.files.map((report) => ({ kind: "file", report }));
    }
    if (element.kind === "file") {
      return element.report.obligations.map((obligation) => ({ kind: "obligation", obligation }));
    }
    return [];
  }

  /** Release the reactive subscription and event emitter. */
  public dispose(): void {
    this.stopEffect();
    this.emitter.dispose();
  }
}

/** Subscribe to multiple signals inside one `effect()` callback. */
function observeSignals(...values: readonly unknown[]): number {
  return values.length;
}

/** Group visible workspace file reports by verifier ID. */
function buildRootVerifierNodes(store: VerifyStore): ProofTreeNode[] {
  const report = store.workspaceReport.value;
  if (report === undefined) {
    return [];
  }
  const wanted = store.filterVerifier.value;
  const visible = report.files.filter(
    (file) => wanted === undefined || file.verifier_id === wanted,
  );
  return groupFilesByVerifier(visible);
}

/** Partition `files` into verifier-grouped root nodes. */
function groupFilesByVerifier(files: readonly VerificationFileReport[]): ProofTreeNode[] {
  const groups = new Map<string, VerificationFileReport[]>();
  for (const file of files) {
    const existing = groups.get(file.verifier_id) ?? [];
    existing.push(file);
    groups.set(file.verifier_id, existing);
  }
  return [...groups.entries()].map(([verifierId, grouped]) => ({
    kind: "verifier",
    verifierId,
    files: grouped,
  }));
}

/** Create a TreeItem for a verifier root node. */
function buildVerifierItem(verifierId: string, fileCount: number): vscode.TreeItem {
  const item = new vscode.TreeItem(verifierId, vscode.TreeItemCollapsibleState.Expanded);
  item.description = `${String(fileCount)} file(s)`;
  item.iconPath = new vscode.ThemeIcon("shield");
  item.contextValue = "verifyVerifier";
  return item;
}

/** Create a TreeItem for a verified file report node. */
function buildFileItem(report: VerificationFileReport): vscode.TreeItem {
  const badge = badgeForVerdict(report.verdict, report.freshness);
  const item = new vscode.TreeItem(
    fileNameOf(report.file_path),
    vscode.TreeItemCollapsibleState.Expanded,
  );
  item.resourceUri = vscode.Uri.file(report.file_path);
  item.description = `${badge.glyph} ${badge.label}`;
  item.contextValue = "verifyFile";
  return item;
}

/** Create a TreeItem for one obligation with click-to-navigate range. */
function buildObligationItem(obl: VerificationObligation): vscode.TreeItem {
  const item = new vscode.TreeItem(obl.name, vscode.TreeItemCollapsibleState.None);
  item.description = formatObligationLabel(obl);
  item.tooltip = obl.reason ?? obl.doc ?? item.description;
  item.contextValue = "verifyObligation";
  item.command = {
    title: "Reveal Obligation",
    command: "vscode.open",
    arguments: [vscode.Uri.file(obl.file_path), { selection: toVscodeRange(obl) }],
  };
  return item;
}

/** Convert an obligation's zero-based wire range to a `vscode.Range`. */
function toVscodeRange(obl: VerificationObligation): vscode.Range {
  return new vscode.Range(
    obl.range.start_line,
    obl.range.start_col,
    obl.range.end_line,
    obl.range.end_col,
  );
}
