//! Formally proved verification state machine and single-root store.
//! Implements [LSP-VERIFY-VERDICT], [LSP-VERIFY-FRESHNESS], [LSP-VERIFY-PROOFS],
//! and [LSP-VERIFY-LIFETIMES].
//!
//! Every pure state transition in this module is proved in
//! `proofs/VerificationState.lean` and checked exhaustively against
//! `docs/models/verification-state-conformance.json` in `tests/lean_conformance.rs`.

use std::collections::BTreeMap;

use crate::verify::wire::{
    Freshness, ProofCoverageSummary, UnknownReason, Verdict, VerificationFileReport,
    VerificationWorkspaceReport,
};

/// Axiom status of one obligation (`has_axiom_dep` and `is_axiom` in Lean).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AxiomUsage {
    /// Neither an axiom declaration nor dependent on a custom axiom.
    Clean,
    /// Depends on one or more custom axioms.
    DependsOnAxiom,
    /// Declaration itself is an unproved `axiom`.
    AxiomDeclaration,
    /// Both an axiom declaration and dependent on another axiom.
    AxiomWithDep,
}

impl AxiomUsage {
    /// Construct from the two Lean booleans `(has_axiom_dep, is_axiom)`.
    #[must_use]
    pub const fn from_flags(has_axiom_dep: bool, is_axiom: bool) -> Self {
        match (has_axiom_dep, is_axiom) {
            (false, false) => Self::Clean,
            (true, false) => Self::DependsOnAxiom,
            (false, true) => Self::AxiomDeclaration,
            (true, true) => Self::AxiomWithDep,
        }
    }

    /// True when the declaration is an axiom or depends on one.
    #[must_use]
    pub const fn has_axiom(self) -> bool {
        !matches!(self, Self::Clean)
    }
}

/// Five checker facts passed into [`classify_obligation`], matching Lean's `Bool^5`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ObligationFacts {
    /// True when the checker accepted the declaration.
    pub accepted: bool,
    /// True when an unsolved hole (`?`, `sorry`, `admit`) is present.
    pub has_hole: bool,
    /// True when fuel or solver resource budget was exhausted.
    pub out_of_fuel: bool,
    /// Axiom declaration / dependency status.
    pub axiom_usage: AxiomUsage,
}

/// Classify one obligation from 5 checker facts (32 combinations).
/// Mirrors `LspVerify.VerificationState.classifyObligation` exactly.
#[must_use]
pub const fn classify_obligation(facts: ObligationFacts) -> Verdict {
    if !facts.accepted {
        if facts.out_of_fuel {
            Verdict::Unknown {
                reason: UnknownReason::OutOfFuel,
            }
        } else if facts.has_hole {
            Verdict::Unknown {
                reason: UnknownReason::Hole,
            }
        } else {
            Verdict::Failed
        }
    } else if facts.has_hole {
        Verdict::Unknown {
            reason: UnknownReason::Hole,
        }
    } else if facts.axiom_usage.has_axiom() {
        Verdict::Unknown {
            reason: UnknownReason::AxiomDependency,
        }
    } else {
        Verdict::Proved
    }
}

/// Deterministic total priority over [`UnknownReason`] (smaller number wins).
#[must_use]
pub const fn unknown_priority(reason: &UnknownReason) -> u8 {
    match reason {
        UnknownReason::Timeout => 0,
        UnknownReason::OutOfFuel => 1,
        UnknownReason::Hole => 2,
        UnknownReason::AxiomDependency => 3,
        UnknownReason::MissingEvidence => 4,
        UnknownReason::ToolError => 5,
        UnknownReason::Unsupported => 6,
    }
}

/// Combine two [`UnknownReason`]s by deterministic priority.
#[must_use]
pub fn pick_unknown_reason(a: &UnknownReason, b: &UnknownReason) -> UnknownReason {
    if unknown_priority(a) <= unknown_priority(b) {
        a.clone()
    } else {
        b.clone()
    }
}

/// Soundness-first commutative, associative semilattice join over two verdicts.
#[must_use]
pub fn combine_verdict(a: &Verdict, b: &Verdict) -> Verdict {
    match (a, b) {
        (Verdict::Failed, _) | (_, Verdict::Failed) => Verdict::Failed,
        (Verdict::Unknown { reason: ra }, Verdict::Unknown { reason: rb }) => Verdict::Unknown {
            reason: pick_unknown_reason(ra, rb),
        },
        (Verdict::Unknown { reason }, Verdict::Proved)
        | (Verdict::Proved, Verdict::Unknown { reason }) => Verdict::Unknown {
            reason: reason.clone(),
        },
        (Verdict::Proved, Verdict::Proved) => Verdict::Proved,
    }
}

/// Aggregate a slice of verdicts into one file or workspace verdict.
/// Empty slices never aggregate to `Proved`.
#[must_use]
pub fn aggregate_verdicts(verdicts: &[Verdict]) -> Verdict {
    let Some((first, rest)) = verdicts.split_first() else {
        return Verdict::Unknown {
            reason: UnknownReason::MissingEvidence,
        };
    };
    rest.iter()
        .fold(first.clone(), |acc, next| combine_verdict(&acc, next))
}

/// Soundness-first freshness join (`Running > Stale > Current`).
#[must_use]
pub fn combine_freshness(a: &Freshness, b: &Freshness) -> Freshness {
    match (a, b) {
        (Freshness::Running, _) | (_, Freshness::Running) => Freshness::Running,
        (Freshness::Stale, _) | (_, Freshness::Stale) => Freshness::Stale,
        (Freshness::Current, Freshness::Current) => Freshness::Current,
    }
}

/// Aggregate freshness across obligations or files (`[]` is `Stale`, never `Current`).
#[must_use]
pub fn aggregate_freshness(items: &[Freshness]) -> Freshness {
    let Some((first, rest)) = items.split_first() else {
        return Freshness::Stale;
    };
    rest.iter()
        .fold(first.clone(), |acc, next| combine_freshness(&acc, next))
}

/// True iff `verdict` is `Proved` AND `freshness` is `Current`.
/// A `Stale` or `Running` proof is NEVER effectively proved.
#[must_use]
pub fn is_effective_proved(verdict: &Verdict, freshness: &Freshness) -> bool {
    *verdict == Verdict::Proved && *freshness == Freshness::Current
}

/// Give `report` and every obligation in it the same `freshness`.
pub(crate) fn refresh(report: &mut VerificationFileReport, freshness: &Freshness) {
    report.freshness = freshness.clone();
    for obligation in &mut report.obligations {
        obligation.freshness = freshness.clone();
    }
}

/// Single-root mutable store owned by [`crate::verify::VerificationService`].
/// Every keyed map evicts per-URI state on [`Self::forget_document`] and resets
/// completely on [`Self::clear`] ([LSP-VERIFY-LIFETIMES]).
#[derive(Debug, Default)]
pub struct VerifyStore {
    /// Monotonic per-document generations keyed by normalized file path.
    generations: BTreeMap<String, u64>,
    /// Latest per-file verification reports keyed by normalized file path.
    reports: BTreeMap<String, VerificationFileReport>,
    /// Monotonic workspace report generation.
    workspace_generation: u64,
}

impl VerifyStore {
    /// Create an empty store.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The next generation. Drawn from the one workspace clock, so none is ever handed out
    /// twice, even for a document that was forgotten and verified again.
    const fn advance(&mut self) -> u64 {
        self.workspace_generation = self.workspace_generation.saturating_add(1);
        self.workspace_generation
    }

    /// Start a run of `file_path`: track it, show any stored report as `Running`, and return
    /// the generation the run's result must be recorded with.
    pub fn begin_run(&mut self, file_path: &str) -> u64 {
        self.set_freshness(file_path, &Freshness::Running);
        if let Some(generation) = self.generations.get(file_path) {
            return *generation;
        }
        let generation = self.advance();
        let _ = self.generations.insert(file_path.to_owned(), generation);
        generation
    }

    /// Advance a tracked document's generation and mark its report `Stale`. A document nobody
    /// verified stores nothing and returns `None` ([LSP-VERIFY-LIFETIMES]).
    pub fn mark_stale(&mut self, file_path: &str) -> Option<u64> {
        if !self.generations.contains_key(file_path) {
            return None;
        }
        let next = self.advance();
        let _ = self.generations.insert(file_path.to_owned(), next);
        if let Some(report) = self.reports.get_mut(file_path) {
            report.generation = i64::try_from(next).unwrap_or(i64::MAX);
        }
        self.set_freshness(file_path, &Freshness::Stale);
        Some(next)
    }

    /// Show a stored report as `Stale` after a run of it failed. The document did not change,
    /// so another run of it still counts.
    pub fn fail_run(&mut self, file_path: &str) {
        self.set_freshness(file_path, &Freshness::Stale);
        let _ = self.advance();
    }

    /// Show a stored report, and every obligation in it, with `freshness`.
    fn set_freshness(&mut self, file_path: &str, freshness: &Freshness) {
        if let Some(report) = self.reports.get_mut(file_path) {
            refresh(report, freshness);
        }
    }

    /// Record a finished run's report iff its document was neither edited nor forgotten since
    /// the run began: `accepted_iff_not_superseded` in `proofs/VerificationState.lean`.
    /// Returns `true` when accepted.
    pub fn record_report(&mut self, mut report: VerificationFileReport, generation: u64) -> bool {
        if self.generations.get(&report.file_path) != Some(&generation) {
            return false;
        }
        report.generation = i64::try_from(generation).unwrap_or(i64::MAX);
        drop(self.reports.insert(report.file_path.clone(), report));
        let _ = self.advance();
        true
    }

    /// Evict every retained entry for a closed document (`didClose`) ([LSP-VERIFY-LIFETIMES]).
    pub fn forget_document(&mut self, file_path: &str) {
        let _ = self.generations.remove(file_path);
        drop(self.reports.remove(file_path));
        let _ = self.advance();
    }

    /// Drop every retained report and generation (e.g. solution switch or teardown).
    pub fn clear(&mut self) {
        self.generations.clear();
        self.reports.clear();
        let _ = self.advance();
    }

    /// Number of tracked documents currently stored (for lifecycle assertions).
    #[must_use]
    pub fn tracked_count(&self) -> usize {
        self.reports.len().max(self.generations.len())
    }

    /// Lookup one stored file report.
    #[must_use]
    pub fn file_report(&self, file_path: &str) -> Option<&VerificationFileReport> {
        self.reports.get(file_path)
    }

    /// Build the aggregated workspace summary from all stored file reports.
    #[must_use]
    pub fn workspace_report(&self) -> VerificationWorkspaceReport {
        let mut files: Vec<VerificationFileReport> = self.reports.values().cloned().collect();
        drop_repeats(&mut files);
        let file_verdicts: Vec<Verdict> = files.iter().map(|f| f.verdict.clone()).collect();
        let file_freshness: Vec<Freshness> = files.iter().map(|f| f.freshness.clone()).collect();
        let (proved, failed, unknown, stale) = count_obligations(&files);
        let coverage: Vec<ProofCoverageSummary> =
            files.iter().filter_map(|f| f.coverage.clone()).collect();
        VerificationWorkspaceReport {
            generation: i64::try_from(self.workspace_generation).unwrap_or(i64::MAX),
            verdict: aggregate_verdicts(&file_verdicts),
            freshness: aggregate_freshness(&file_freshness),
            proved_count: proved,
            failed_count: failed,
            unknown_count: unknown,
            stale_count: stale,
            files,
            coverage,
        }
    }
}

/// Where a row stands: its file and line.
type Place = (String, i64);

/// Show a promise once when both a project's check and its file's own check state it: the
/// project's row stays, which may link it to code. It accounts for one row of the file
/// that is the same or merely proved, since the project's says no more than that. Any
/// other row is news and stays (`repeats_lose_nothing` in `proofs/VerificationState.lean`).
/// Implements [LSP-VERIFY-GENERIC-ONCE].
fn drop_repeats(files: &mut [VerificationFileReport]) {
    let mut stated: BTreeMap<Place, Vec<(Verdict, Freshness)>> = BTreeMap::new();
    for file in files.iter() {
        for row in &file.obligations {
            if row.file_path != file.file_path {
                stated
                    .entry((row.file_path.clone(), row.range.start_line))
                    .or_default()
                    .push((row.verdict.clone(), row.freshness.clone()));
            }
        }
    }
    if stated.is_empty() {
        return;
    }
    for file in files {
        let own = file.file_path.clone();
        file.obligations.retain(|row| {
            let place = (row.file_path.clone(), row.range.start_line);
            let Some(said) = stated.get_mut(&place).filter(|_| row.file_path == own) else {
                return true;
            };
            let result = (row.verdict.clone(), row.freshness.clone());
            let proved = is_effective_proved(&row.verdict, &row.freshness);
            let repeat = said.iter().position(|other| proved || *other == result);
            repeat.map(|index| said.swap_remove(index)).is_none()
        });
    }
}

/// Tally workspace-wide obligation counts enforcing `is_effective_proved`.
fn count_obligations(files: &[VerificationFileReport]) -> (i64, i64, i64, i64) {
    let mut proved: i64 = 0;
    let mut failed: i64 = 0;
    let mut unknown: i64 = 0;
    let mut stale: i64 = 0;
    for file in files {
        for obl in &file.obligations {
            if obl.freshness == Freshness::Stale {
                stale = stale.saturating_add(1);
            }
            match obl.verdict {
                Verdict::Proved if is_effective_proved(&obl.verdict, &obl.freshness) => {
                    proved = proved.saturating_add(1);
                }
                Verdict::Proved => {}
                Verdict::Failed => {
                    failed = failed.saturating_add(1);
                }
                Verdict::Unknown { .. } => {
                    unknown = unknown.saturating_add(1);
                }
            }
        }
    }
    (proved, failed, unknown, stale)
}
