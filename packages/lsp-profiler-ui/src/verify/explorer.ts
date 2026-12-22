// [LSP-VERIFY-UI] Render the current tree without retaining a second copy.
import { VerificationView } from "./view";
import * as vscode from "vscode";
import type { VerifyStore } from "./store";
import { formatObligationLabel, obligationBadge } from "./store";
import type { ProofTreeNode } from "./tree";
import { nodeLabel } from "./tree";

const ICONS: Readonly<Record<string, string>> = {
  "✓": "pass",
  "✗": "error",
  "⏱": "watch",
  "?": "question",
  "⟳": "sync",
  "◌": "history",
};

/** Reactive Proof Explorer. */
export class ProofExplorerProvider extends VerificationView implements vscode.TreeDataProvider<ProofTreeNode> {
  /** Fires on report, project and capability changes. */
  public readonly onDidChangeTreeData = this.change;

  public constructor(store: VerifyStore) {
    super(store, store.tree);
  }

  /** Folders contain projects and methods, leaves open proof statements. */
  public getTreeItem(node: ProofTreeNode): vscode.TreeItem {
    if (node.kind === "obligation") {
      return statementItem(node);
    }
    const item = new vscode.TreeItem(node.label, vscode.TreeItemCollapsibleState.Expanded);
    if (node.kind === "method") {
      item.iconPath = new vscode.ThemeIcon("symbol-method");
    }
    return item;
  }

  /** Return one level of the projected tree. */
  public getChildren(node?: ProofTreeNode): ProofTreeNode[] {
    if (node === undefined) {
      return this.store.tree.value;
    }
    return node.kind === "obligation" ? [] : node.children;
  }
}

function statementItem(node: Extract<ProofTreeNode, { kind: "obligation" }>): vscode.TreeItem {
  const row = node.obligation;
  const badge = obligationBadge(row);
  const item = new vscode.TreeItem(nodeLabel(node), vscode.TreeItemCollapsibleState.None);
  item.iconPath = new vscode.ThemeIcon(ICONS[badge.glyph], new vscode.ThemeColor(badge.colorId));
  item.description = node.system;
  const reason = row.freshness.kind === "Current" ? (row.reason ?? row.bridge?.drift_reason ?? row.doc) : undefined;
  item.tooltip = [formatObligationLabel(row), reason].filter(Boolean).join("\n");
  item.contextValue = "verifyObligation";
  item.command = openStatement(row);
  return item;
}

function openStatement(row: Extract<ProofTreeNode, { kind: "obligation" }>["obligation"]): vscode.Command {
  const range = row.bridge?.proof_range ?? row.range;
  const selection = new vscode.Range(range.start_line, range.start_col, range.end_line, range.end_col);
  const uri = vscode.Uri.file(row.bridge?.proof_file ?? row.file_path);
  return { title: "Open Proof", command: "vscode.open", arguments: [uri, { selection }] };
}
