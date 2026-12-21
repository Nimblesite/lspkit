// Reactive single-root state store and pure presentation helpers over wire-generated.ts.
// Implements [LSP-VERIFY-UI], [LSP-VERIFY-VERDICT], and [LSP-VERIFY-FRESHNESS].

import type { ReadonlySignal, Signal } from "@preact/signals-core";
import { computed, signal } from "@preact/signals-core";
import { comparablePath } from "../paths";
import type {
  Freshness,
  UnknownReason,
  Verdict,
  VerificationFileReport,
  VerificationObligation,
  VerificationWorkspaceReport,
  VerifyCapabilities,
} from "./wire-generated";

/** Human-readable labels for every `UnknownReason` variant. */
const UNKNOWN_REASON_LABELS: Readonly<Record<UnknownReason["kind"], string>> = {
  OutOfFuel: "out of fuel",
  Timeout: "timeout",
  Hole: "unsolved hole",
  AxiomDependency: "axiom dependency",
  MissingEvidence: "missing evidence",
  Unsupported: "unsupported",
  ToolError: "tool error",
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
  /** Capabilities advertised by the connected language server. */
  readonly capabilities: Signal<VerifyCapabilities | undefined>;
  /** Latest workspace verification report received from the host. */
  readonly workspaceReport: Signal<VerificationWorkspaceReport | undefined>;
  /** Active verifier ID filter, or `undefined` to show all verifiers. */
  readonly filterVerifier: Signal<string | undefined>;
  /** When true, only `Failed`, `Unknown`, and `Stale` obligations appear. */
  readonly filterProblemsOnly: Signal<boolean>;
  /** Filtered obligations across all files in the workspace. */
  readonly filteredObligations: ReadonlySignal<readonly VerificationObligation[]>;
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
    return { glyph: "◌", label: "Stale (re-verify required)", colorId: "disabledForeground" };
  }
  return currentVerdictBadge(verdict);
}

/** Badge for a `Freshness::Current` verdict (`OutOfFuel`/`Timeout` show clock icon). */
function currentVerdictBadge(verdict: Verdict): ProofBadge {
  if (verdict.kind === "Proved") {
    return { glyph: "✓", label: "Proved", colorId: "testing.iconPassed" };
  }
  if (verdict.kind === "Failed") {
    return { glyph: "✗", label: "Failed", colorId: "testing.iconFailed" };
  }
  const timed = verdict.reason.kind === "OutOfFuel" || verdict.reason.kind === "Timeout";
  const label = `Unknown (${formatUnknownReason(verdict.reason)})`;
  return { glyph: timed ? "⏱" : "?", label, colorId: "charts.yellow" };
}

/** Full obligation label, explicitly marking model-only proofs and drifted bridges. */
export function formatObligationLabel(obl: VerificationObligation): string {
  const badge = badgeForVerdict(obl.verdict, obl.freshness);
  if (isEffectiveProved(obl.verdict, obl.freshness) && isModelOnlyObligation(obl)) {
    return `${badge.glyph} ${badge.label} · model only, not linked to code`;
  }
  if (obl.bridge?.drifted === true) {
    return `${badge.glyph} ${badge.label} · bridge drifted`;
  }
  return `${badge.glyph} ${badge.label}`;
}

/** Look up the badge for a given file path in `report`, if tracked. */
export function badgeForFilePath(
  report: VerificationWorkspaceReport | undefined,
  filePath: string,
  platform: NodeJS.Platform = process.platform,
): ProofBadge | undefined {
  const match = fileReportFor(report, filePath, platform);
  return match === undefined ? undefined : badgeForVerdict(match.verdict, match.freshness);
}

/** One Proof Explorer root: a verifier and its visible file reports. */
export interface VerifierGroup {
  /** Verifier ID (`muro`, `lean`, a host bridge). */
  readonly verifierId: string;
  /** Its file reports, in workspace report order. */
  readonly files: readonly VerificationFileReport[];
}

/** Group `report`'s files by verifier, keeping only `verifierFilter` when one is set. */
export function groupFilesByVerifier(
  report: VerificationWorkspaceReport | undefined,
  verifierFilter: string | undefined,
): readonly VerifierGroup[] {
  const groups = new Map<string, VerificationFileReport[]>();
  for (const file of report?.files ?? []) {
    if (verifierFilter === undefined || file.verifier_id === verifierFilter) {
      groups.set(file.verifier_id, [...(groups.get(file.verifier_id) ?? []), file]);
    }
  }
  return [...groups.entries()].map(([verifierId, files]) => ({ verifierId, files }));
}

/** One gutter mark: an obligation's declaration line and its badge. */
export interface GutterMark {
  /** Zero-based declaration line. */
  readonly line: number;
  /** Verdict and freshness badge for the obligation. */
  readonly badge: ProofBadge;
}

/** Gutter marks for the obligations declared in `filePath` (bridged ones live elsewhere). */
export function gutterMarksForFile(
  report: VerificationWorkspaceReport | undefined,
  filePath: string,
  platform: NodeJS.Platform = process.platform,
): readonly GutterMark[] {
  const wanted = comparablePath(filePath, platform);
  const obligations = fileReportFor(report, filePath, platform)?.obligations ?? [];
  return obligations
    .filter((obl) => comparablePath(obl.file_path, platform) === wanted)
    .map((obl) => ({ line: obl.range.start_line, badge: badgeForVerdict(obl.verdict, obl.freshness) }));
}

/** The tracked report for `filePath`, compared by platform path rules. */
function fileReportFor(
  report: VerificationWorkspaceReport | undefined,
  filePath: string,
  platform: NodeJS.Platform,
): VerificationFileReport | undefined {
  const wanted = comparablePath(filePath, platform);
  return report?.files.find((entry) => comparablePath(entry.file_path, platform) === wanted);
}

/** Apply verifier and problem-only filters to workspace obligations. */
function selectObligations(
  report: VerificationWorkspaceReport | undefined,
  verifierId: string | undefined,
  problemsOnly: boolean,
): readonly VerificationObligation[] {
  if (report === undefined) {
    return [];
  }
  const all = report.files.flatMap((file) => file.obligations);
  return all.filter((obl) => matchesFilter(obl, verifierId, problemsOnly));
}

/** Check whether one obligation satisfies the active UI filters. */
function matchesFilter(
  obl: VerificationObligation,
  verifierId: string | undefined,
  problemsOnly: boolean,
): boolean {
  if (verifierId !== undefined && obl.verifier_id !== verifierId) {
    return false;
  }
  return !problemsOnly || !isEffectiveProved(obl.verdict, obl.freshness);
}

/** Compute compact status bar text from the workspace report. */
function formatStatusText(report: VerificationWorkspaceReport | undefined): string | undefined {
  if (report === undefined || report.files.length === 0) {
    return undefined;
  }
  const parts = [
    `✓ ${String(report.proved_count)}`,
    `✗ ${String(report.failed_count)}`,
    `? ${String(report.unknown_count)}`,
  ];
  if (report.stale_count > 0) {
    parts.push(`◌ ${String(report.stale_count)} stale`);
  }
  return `Proofs: ${parts.join(" · ")}`;
}

/** Produce a copy of `file` with freshness retired to `Stale`. */
function retireFileReport(file: VerificationFileReport): VerificationFileReport {
  const stale: Freshness = { kind: "Stale" };
  return {
    ...file,
    freshness: stale,
    obligations: file.obligations.map((obl) => ({ ...obl, freshness: stale })),
  };
}

/** Recompute workspace counts after retiring one file to `Stale`. */
function recomputeRetiredWorkspace(
  report: VerificationWorkspaceReport,
  files: readonly VerificationFileReport[],
): VerificationWorkspaceReport {
  const obligations = files.flatMap((entry) => entry.obligations);
  const proved = obligations.filter((obl) => isEffectiveProved(obl.verdict, obl.freshness)).length;
  const failed = obligations.filter((obl) => obl.verdict.kind === "Failed").length;
  const unknown = obligations.filter((obl) => obl.verdict.kind === "Unknown").length;
  const stale = obligations.filter((obl) => obl.freshness.kind === "Stale").length;
  return {
    ...report,
    freshness: { kind: "Stale" },
    proved_count: proved,
    failed_count: failed,
    unknown_count: unknown,
    stale_count: stale,
    files: [...files],
  };
}

/** Build the handler that immediately retires a file report to `Stale` on edit. */
function makeMarkStaleHandler(
  workspaceReport: Signal<VerificationWorkspaceReport | undefined>,
): (filePath: string) => void {
  return (filePath: string): void => {
    const current = workspaceReport.value;
    if (current === undefined) {
      return;
    }
    const wanted = comparablePath(filePath, process.platform);
    const updated = current.files.map((entry) =>
      comparablePath(entry.file_path, process.platform) === wanted ? retireFileReport(entry) : entry,
    );
    workspaceReport.value = recomputeRetiredWorkspace(current, updated);
  };
}

/** Create a new reactive `VerifyStore` with zero module-level state. */
export function createVerifyStore(): VerifyStore {
  const capabilities = signal<VerifyCapabilities | undefined>(undefined);
  const workspaceReport = signal<VerificationWorkspaceReport | undefined>(undefined);
  const filterVerifier = signal<string | undefined>(undefined);
  const filterProblemsOnly = signal<boolean>(false);
  const filteredObligations = computed(() =>
    selectObligations(workspaceReport.value, filterVerifier.value, filterProblemsOnly.value),
  );
  const statusText = computed(() => formatStatusText(workspaceReport.value));
  const markFileStale = makeMarkStaleHandler(workspaceReport);
  const reset = (): void => {
    capabilities.value = undefined;
    workspaceReport.value = undefined;
    filterVerifier.value = undefined;
    filterProblemsOnly.value = false;
  };
  return { capabilities, workspaceReport, filterVerifier, filterProblemsOnly, filteredObligations, statusText, markFileStale, reset };
}
