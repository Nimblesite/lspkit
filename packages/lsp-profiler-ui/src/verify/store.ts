// Reactive single-root state store and pure presentation helpers over wire-generated.ts.
// Implements [LSP-VERIFY-UI], [LSP-VERIFY-VERDICT], and [LSP-VERIFY-FRESHNESS].

import type { ReadonlySignal, Signal } from "@preact/signals-core";
import { computed, signal } from "@preact/signals-core";
import type { VerifyHost } from "./host";
import type { ProofTreeNode } from "./tree";
import { proofTree } from "./tree";
import { comparablePath } from "../paths";
import type {
  Freshness,
  UnknownReason,
  Verdict,
  VerificationFileReport,
  VerificationObligation,
  VerificationWorkspaceReport,
} from "./wire-generated";

/** Human-readable labels for every `UnknownReason` variant. */
const UNKNOWN_REASON_LABELS: Readonly<Record<UnknownReason["kind"], string>> = {
  OutOfFuel: "reached the check limit",
  Timeout: "timed out",
  Hole: "unfinished proof",
  AxiomDependency: "rests on an assumption",
  MissingEvidence: "not proved yet",
  Unsupported: "not checked",
  ToolError: "the tool failed",
};

/** Badge glyph, theme color ID, and tooltip for one file or obligation. */
export interface ProofBadge {
  /** Single-character or short glyph shown in trees and file decorations. */
  readonly glyph: string;
  /** Human-readable status text. */
  readonly label: string;
  /** VS Code ThemeColor identifier. */
  readonly colorId: string;
}

/** Reactive verification state root owned by one extension instance. */
export interface VerifyStore {
  /** Latest server state. */
  readonly workspaceReport: Signal<VerificationWorkspaceReport | undefined>;
  /** Apply a server snapshot without accepting older generations. */
  readonly applyReport: (report: VerificationWorkspaceReport) => void;
  /** One shared badge index for every visible editor and file. */
  readonly marks: ReadonlySignal<ProofMarks>;
  /** Code-first tree derived from this root. */
  readonly tree: ReadonlySignal<ProofTreeNode[]>;
  /** Compact status bar summary text, or `undefined` when no verifiers are active. */
  readonly statusText: ReadonlySignal<string | undefined>;
  /** Mark a file's cached obligations `Stale` immediately on editor edit. */
  readonly markFileStale: (filePath: string) => void;
  /** Reset all reactive state on extension disposal. */
  readonly reset: () => void;
}

/** True iff `verdict` is `Proved` AND `freshness` is `Current`. */
export function isEffectiveProved(verdict: Verdict, freshness: Freshness): boolean {
  return verdict.kind === "Proved" && freshness.kind === "Current";
}

/** True when an obligation is a standalone model proof with no code bridge. */
export function isModelOnlyObligation(obl: VerificationObligation): boolean {
  return obl.bridge === undefined;
}

/** Human label for one `UnknownReason` variant. */
export function formatUnknownReason(reason: UnknownReason): string {
  return UNKNOWN_REASON_LABELS[reason.kind];
}

/** Derive icon glyph, text label, and color strictly from `(Verdict, Freshness)`. */
export function badgeForVerdict(verdict: Verdict, freshness: Freshness): ProofBadge {
  if (freshness.kind === "Running") {
    return { glyph: "⟳", label: "Checking…", colorId: "charts.blue" };
  }
  if (freshness.kind === "Stale") {
    return { glyph: "◌", label: "Code changed since last check", colorId: "disabledForeground" };
  }
  return currentVerdictBadge(verdict);
}

const CURRENT_BADGES = {
  Proved: { glyph: "✓", label: "Proved", colorId: "testing.iconPassed" },
  Failed: { glyph: "✗", label: "Failed", colorId: "testing.iconFailed" },
} as const;

/** Badge for a `Freshness::Current` verdict (`OutOfFuel`/`Timeout` show clock icon). */
function currentVerdictBadge(verdict: Verdict): ProofBadge {
  if (verdict.kind !== "Unknown") {
    return CURRENT_BADGES[verdict.kind];
  }
  const timed = verdict.reason.kind === "OutOfFuel" || verdict.reason.kind === "Timeout";
  const label = `Unknown (${formatUnknownReason(verdict.reason)})`;
  return { glyph: timed ? "⏱" : "?", label, colorId: "charts.yellow" };
}

/** A proof about a different source revision cannot mark the current code green. */
export function obligationBadge(row: VerificationObligation): ProofBadge {
  const link = row.bridge;
  if (link && (link.drifted || !link.revision_matches) && isEffectiveProved(row.verdict, row.freshness)) {
    return { glyph: "?", label: "Unknown (source changed)", colorId: "charts.yellow" };
  }
  return badgeForVerdict(row.verdict, row.freshness);
}

/** Plain text for the statement tooltip. */
export function formatObligationLabel(row: VerificationObligation): string {
  const badge = obligationBadge(row);
  const scope = isModelOnlyObligation(row) ? " · model only, not linked to code" : "";
  return badge.label + scope;
}

/** One mark per declaration line, even with several checks at the same location. */
export interface GutterMark {
  readonly line: number;
  readonly badge: ProofBadge;
}

const PRIORITY: Readonly<Record<string, number>> = { "✗": 6, "⏱": 5, "?": 4, "◌": 3, "⟳": 2, "✓": 1 };

function worst(left: ProofBadge | undefined, right: ProofBadge): ProofBadge {
  return left && PRIORITY[left.glyph] >= PRIORITY[right.glyph] ? left : right;
}

function declarations(row: VerificationObligation): [string, number][] {
  const lines: [string, number][] = [[row.file_path, row.range.start_line]];
  const link = row.bridge;
  if (link) {
    lines.push([link.source_file, link.source_range.start_line], [link.proof_file, link.proof_range.start_line]);
  }
  return lines;
}

/** File and line badges indexed once per workspace signal update. */
export interface ProofMarks {
  readonly badge: (path: string) => ProofBadge | undefined;
  readonly gutter: (path: string) => readonly GutterMark[];
}

interface MarkEntry {
  readonly badge: ProofBadge;
  readonly lines: Map<number, ProofBadge>;
}

function addMark(index: Map<string, MarkEntry>, key: string, mark: { badge: ProofBadge; line?: number }): void {
  const old = index.get(key);
  const lines = old?.lines ?? new Map<number, ProofBadge>();
  if (mark.line !== undefined) {
    lines.set(mark.line, worst(lines.get(mark.line), mark.badge));
  }
  index.set(key, { badge: worst(old?.badge, mark.badge), lines });
}

/** One bounded projection, discarded together with the source report. */
function marksFor(report: VerificationWorkspaceReport | undefined, platform: NodeJS.Platform): ProofMarks {
  const index = new Map<string, MarkEntry>();
  const key = (path: string): string => comparablePath(path, platform);
  for (const file of report?.files ?? []) {
    addMark(index, key(file.file_path), { badge: badgeForVerdict(file.verdict, file.freshness) });
    for (const row of file.obligations) {
      const badge = obligationBadge(row);
      for (const [path, line] of declarations(row)) {
        addMark(index, key(path), { line, badge });
      }
    }
  }
  return {
    badge: (path) => index.get(key(path))?.badge,
    gutter: (path) => Array.from(index.get(key(path))?.lines ?? [], ([line, badge]) => ({ line, badge })),
  };
}

/** Declaration marks for a standalone report. */
export function gutterMarksForFile(
  report: VerificationWorkspaceReport | undefined,
  filePath: string,
  platform: NodeJS.Platform = process.platform,
): readonly GutterMark[] {
  return marksFor(report, platform).gutter(filePath);
}

/** File badge for a standalone report. */
export function badgeForFilePath(
  report: VerificationWorkspaceReport | undefined,
  filePath: string,
  platform: NodeJS.Platform = process.platform,
): ProofBadge | undefined {
  return marksFor(report, platform).badge(filePath);
}

function formatStatusText(report: VerificationWorkspaceReport | undefined): string | undefined {
  if (report === undefined || report.files.length === 0) {
    return undefined;
  }
  const parts: string[] = [];
  if (report.proved_count > 0) {
    parts.push(`${String(report.proved_count)} proved`);
  }
  if (report.failed_count > 0) {
    parts.push(`${String(report.failed_count)} failed`);
  }
  if (report.unknown_count > 0) {
    parts.push(`${String(report.unknown_count)} unknown`);
  }
  return parts.length === 0 ? undefined : parts.join(" · ");
}

function retire(file: VerificationFileReport, wanted: string): VerificationFileReport {
  const matches = (path: string): boolean => comparablePath(path, process.platform) === wanted;
  const whole = matches(file.file_path);
  const freshness: Freshness = { kind: "Stale" };
  const obligations = file.obligations.map((row) =>
    whole || declarations(row).some(([path]) => matches(path)) ? { ...row, freshness } : row,
  );
  return whole || obligations.some((row, index) => row !== file.obligations[index])
    ? { ...file, freshness, obligations }
    : file;
}

function retireSource(report: VerificationWorkspaceReport, path: string): VerificationWorkspaceReport {
  const wanted = comparablePath(path, process.platform);
  const files = report.files.map((file) => retire(file, wanted));
  if (files.every((file, index) => file === report.files[index])) {
    return report;
  }
  const rows = files.flatMap((file) => file.obligations);
  const count = (kind: Verdict["kind"]): number => rows.filter((row) => row.verdict.kind === kind).length;
  return {
    ...report,
    files,
    freshness: { kind: "Stale" },
    // Counted as the server does: a failure stands until a check says otherwise.
    proved_count: rows.filter((row) => isEffectiveProved(row.verdict, row.freshness)).length,
    failed_count: count("Failed"),
    unknown_count: count("Unknown"),
    stale_count: rows.filter((row) => row.freshness.kind === "Stale").length,
  };
}

/** One reactive root per registration. Host metadata stays on the host's signal. */
export function createVerifyStore(host?: Pick<VerifyHost, "projectOf" | "verifiers">): VerifyStore {
  const workspaceReport = signal<VerificationWorkspaceReport | undefined>(undefined);
  const marks = computed(() => marksFor(workspaceReport.value, process.platform));
  const tree = computed(() => proofTree(workspaceReport.value, host));
  const statusText = computed(() => formatStatusText(workspaceReport.value));
  const markFileStale = (path: string): void => {
    const current = workspaceReport.peek();
    if (current && marks.peek().badge(path)) {
      workspaceReport.value = retireSource(current, path);
    }
  };
  const applyReport = receiveReports(workspaceReport);
  const reset = (): void => {
    workspaceReport.value = undefined;
  };
  return { workspaceReport, marks, tree, statusText, applyReport, markFileStale, reset };
}

function receiveReports(workspaceReport: VerifyStore["workspaceReport"]): VerifyStore["applyReport"] {
  return (report: VerificationWorkspaceReport): void => {
    const current = workspaceReport.peek();
    if (
      !current ||
      report.generation > current.generation ||
      (report.generation === current.generation && current.freshness.kind !== "Stale")
    ) {
      workspaceReport.value = report;
    }
  };
}
