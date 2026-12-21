// Per-declaration gutter icons in every visible editor. Implements [LSP-VERIFY-UI].

import { effect } from "@preact/signals-core";
import * as vscode from "vscode";
import type { GutterMark, ProofBadge, VerifyStore } from "./store";
import { gutterMarksForFile } from "./store";
import type { VerificationWorkspaceReport } from "./wire-generated";

/** Gutter glyph colors, matching VS Code's testing and chart palette. */
const GLYPH_COLORS: Readonly<Record<string, string>> = {
  "✓": "#73c991",
  "✗": "#f14c4c",
  "?": "#cca700",
  "⏱": "#cca700",
  "⟳": "#3794ff",
  "◌": "#8b8b8b",
};

/** Reactive gutter icons: one decoration type per badge glyph, repainted on every report. */
export class VerifyGutterDecorations implements vscode.Disposable {
  private readonly types = new Map<string, vscode.TextEditorDecorationType>();
  private readonly stopEffect: () => void;
  private readonly editorsChanged: vscode.Disposable;

  /** Paint visible editors now and whenever the report or the visible editors change. */
  public constructor(store: VerifyStore) {
    this.stopEffect = effect(() => {
      this.paint(store.workspaceReport.value, vscode.window.visibleTextEditors);
    });
    this.editorsChanged = vscode.window.onDidChangeVisibleTextEditors((editors) => {
      this.paint(store.workspaceReport.peek(), editors);
    });
  }

  /** Release the decoration types and subscriptions. */
  public dispose(): void {
    this.stopEffect();
    this.editorsChanged.dispose();
    for (const type of this.types.values()) {
      type.dispose();
    }
    this.types.clear();
  }

  /** Set every glyph's ranges in each editor, clearing glyphs with no marks left. */
  private paint(
    report: VerificationWorkspaceReport | undefined,
    editors: readonly vscode.TextEditor[],
  ): void {
    for (const editor of editors) {
      const marks = gutterMarksForFile(report, editor.document.uri.fsPath);
      for (const mark of marks) {
        this.typeFor(mark.badge);
      }
      for (const [glyph, type] of this.types) {
        editor.setDecorations(type, optionsFor(marks.filter((mark) => mark.badge.glyph === glyph)));
      }
    }
  }

  /** The decoration type for `badge`'s glyph, created on first use. */
  private typeFor(badge: ProofBadge): vscode.TextEditorDecorationType {
    const existing = this.types.get(badge.glyph);
    if (existing !== undefined) {
      return existing;
    }
    const type = vscode.window.createTextEditorDecorationType({
      gutterIconPath: glyphIcon(badge.glyph),
      gutterIconSize: "contain",
      overviewRulerColor: new vscode.ThemeColor(badge.colorId),
      overviewRulerLane: vscode.OverviewRulerLane.Left,
    });
    this.types.set(badge.glyph, type);
    return type;
  }
}

/** Hoverable whole-line options for each mark. */
function optionsFor(marks: readonly GutterMark[]): vscode.DecorationOptions[] {
  return marks.map((mark) => ({
    range: new vscode.Range(mark.line, 0, mark.line, 0),
    hoverMessage: mark.badge.label,
  }));
}

/** An inline SVG icon drawing `glyph` in its verdict color. */
function glyphIcon(glyph: string): vscode.Uri {
  const color = GLYPH_COLORS[glyph] ?? "#8b8b8b";
  const svg =
    `<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16">` +
    `<text x="8" y="13" font-size="13" text-anchor="middle" fill="${color}">${glyph}</text></svg>`;
  return vscode.Uri.parse(`data:image/svg+xml;utf8,${encodeURIComponent(svg)}`);
}
