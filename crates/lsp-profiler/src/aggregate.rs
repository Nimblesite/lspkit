//! Sample aggregation. Implements [PROF-AGGREGATION].
//!
//! Accumulates [`ThreadSample`]s into per-line hit counts, per-function
//! inclusive/self counts, and deduplicated per-thread stacks for flame-graph
//! exports. Runtime scaffolding is stripped at this single ingest point by the
//! runtime's [`FrameFilter`], so every export roots at user code.

use std::collections::{HashMap, HashSet};

use crate::runtime::FrameFilter;
use crate::sampler::SampleBatch;
use crate::wire::{HotFunction, HotLine, StackFrame, ThreadSample};

/// Accumulated profiling data for one session. Implements
/// [PROF-AGGREGATION-STRUCTS].
#[derive(Debug, Clone, Default)]
pub struct ProfileData {
    /// `file -> line -> samples touching the line`.
    pub line_hits: HashMap<String, HashMap<i64, Tally>>,
    /// Per-function inclusive and self counts.
    pub function_stats: HashMap<FunctionKey, FunctionStats>,
    /// Sampling ticks ingested.
    pub total_samples: u64,
    /// Ticks in which at least one thread's stack was kept.
    pub busy: Tally,
    /// Kept thread samples per thread.
    pub thread_samples: HashMap<i64, u64>,
    /// Frame deduplication index for exports.
    pub frame_index: HashMap<FrameKey, usize>,
    /// Deduplicated frames, indexed by `frame_index`.
    pub frames: Vec<FrameKey>,
    /// Per-thread stacks as root-first frame indices.
    pub thread_stacks: HashMap<i64, Vec<Vec<usize>>>,
    /// Per-thread sample weights in seconds, parallel to `thread_stacks`.
    pub thread_weights: HashMap<i64, Vec<f64>>,
    /// Thread names by thread ID.
    pub thread_names: HashMap<i64, String>,
}

/// Ticks credited to one thing, and the time those ticks stand for.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Tally {
    /// Ticks credited.
    pub samples: u64,
    /// Sum of those ticks' weights, in seconds.
    pub secs: f64,
}

impl Tally {
    /// Credit one tick standing for `weight` seconds.
    fn credit(&mut self, weight: f64) {
        self.samples += 1;
        self.secs += weight;
    }

    /// This tally's time as a percentage of `total`'s. A sampler that runs at
    /// half speed for a while still reports that while's true share, which a
    /// ratio of tick counts would halve. [PROF-AGGREGATION-LOGIC]
    fn share_of(self, total: Self) -> f64 {
        if total.secs > 0.0 {
            self.secs / total.secs * 100.0
        } else {
            0.0
        }
    }
}

/// Identity of a deduplicated frame.
#[derive(Debug, Clone, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub struct FrameKey {
    /// Function name.
    pub name: String,
    /// Source path, when known.
    pub file: Option<String>,
    /// 1-based line, when known.
    pub line: Option<i64>,
}

impl FrameKey {
    /// Capture the source identity used to deduplicate a sampled frame.
    fn of(frame: &StackFrame) -> Self {
        Self {
            name: frame.name.clone(),
            file: frame.file.clone(),
            line: frame.line,
        }
    }
}

/// Identity of a function: its name within its file.
#[derive(Debug, Clone, Hash, PartialEq, Eq)]
pub struct FunctionKey {
    /// Source path, when known.
    pub file: Option<String>,
    /// Function name.
    pub name: String,
}

/// Per-function statistics.
#[derive(Debug, Clone, PartialEq)]
pub struct FunctionStats {
    /// Function name.
    pub name: String,
    /// Source path, when known.
    pub file: Option<String>,
    /// First line seen for the function, when known.
    pub line: Option<i64>,
    /// Samples with the function anywhere on the stack.
    pub total: Tally,
    /// Samples with the function as the leaf.
    pub leaf: Tally,
}

/// Thresholds for what counts as hot. Implements [PROF-AGGREGATION-THRESHOLD].
#[derive(Debug, Clone, PartialEq)]
pub struct HotspotConfig {
    /// Minimum share of samples for a hot line.
    pub line_threshold_pct: f64,
    /// Minimum share of samples for a hot function.
    pub function_threshold_pct: f64,
    /// Maximum hot lines (and diagnostics) per file.
    pub max_diagnostics_per_file: usize,
}

impl Default for HotspotConfig {
    fn default() -> Self {
        Self {
            line_threshold_pct: 1.0,
            function_threshold_pct: 2.0,
            max_diagnostics_per_file: 20,
        }
    }
}

/// Per-tick dedup sets: a counter credits each distinct line or function once
/// per tick, across every thread's stack, so neither recursion nor a frame
/// every thread shares can push a share above 100%.
#[derive(Default)]
struct SampleSeen {
    /// Source lines already credited during the current sampling tick.
    lines: HashSet<(String, i64)>,
    /// Functions already credited with inclusive time during this tick.
    functions: HashSet<FunctionKey>,
    /// Functions already credited with self time during this tick.
    leaves: HashSet<FunctionKey>,
}

impl ProfileData {
    /// Ingest one sampling tick. Implements [PROF-AGGREGATION-LOGIC].
    ///
    /// Idle threads are skipped unless `include_idle`; scaffolding frames are
    /// stripped first and a thread left with nothing is dropped as pure
    /// machinery ([PROF-AGGREGATION-SCAFFOLD]). The tick counts once in
    /// `total_samples` whatever its thread count, and once in `busy`
    /// when any thread's stack is kept.
    pub fn ingest(
        &mut self,
        batch: &SampleBatch,
        default_weight: f64,
        include_idle: bool,
        filter: &dyn FrameFilter,
    ) {
        let weight = batch
            .weight_secs
            .filter(|secs| secs.is_finite() && *secs > 0.0)
            .unwrap_or(default_weight);
        let mut seen = SampleSeen::default();
        let mut busy = false;
        for sample in batch.samples.iter().filter(|s| s.active || include_idle) {
            let kept: Vec<&StackFrame> = sample
                .frames
                .iter()
                .filter(|frame| !filter.is_scaffolding(frame))
                .collect();
            if !kept.is_empty() {
                self.ingest_thread(sample, &kept, weight, &mut seen);
                busy = true;
            }
        }
        if busy {
            self.busy.credit(weight);
        }
        self.total_samples += 1;
    }

    /// Record one kept thread stack (frames leaf first).
    fn ingest_thread(
        &mut self,
        sample: &ThreadSample,
        kept: &[&StackFrame],
        weight: f64,
        seen: &mut SampleSeen,
    ) {
        let thread_id = sample.thread_id;
        if let Some(name) = &sample.thread_name {
            let _ = self
                .thread_names
                .entry(thread_id)
                .or_insert_with(|| name.clone());
        }
        *self.thread_samples.entry(thread_id).or_insert(0) += 1;
        let mut stack: Vec<usize> = kept
            .iter()
            .enumerate()
            .map(|(depth, frame)| self.ingest_frame(frame, depth == 0, weight, seen))
            .collect();
        // Samplers report leaf first; exports want root first.
        stack.reverse();
        self.thread_stacks.entry(thread_id).or_default().push(stack);
        self.thread_weights
            .entry(thread_id)
            .or_default()
            .push(weight);
    }

    /// Count one frame and return its deduplicated index.
    fn ingest_frame(
        &mut self,
        frame: &StackFrame,
        is_leaf: bool,
        weight: f64,
        seen: &mut SampleSeen,
    ) -> usize {
        if let (Some(file), Some(line)) = (&frame.file, frame.line)
            && seen.lines.insert((file.clone(), line))
        {
            self.line_hits
                .entry(file.clone())
                .or_default()
                .entry(line)
                .or_default()
                .credit(weight);
        }
        let key = FunctionKey {
            file: frame.file.clone(),
            name: frame.name.clone(),
        };
        let newly_seen = seen.functions.insert(key.clone());
        let newly_leaf = is_leaf && seen.leaves.insert(key.clone());
        let stats = self
            .function_stats
            .entry(key)
            .or_insert_with(|| FunctionStats {
                name: frame.name.clone(),
                file: frame.file.clone(),
                line: frame.line,
                total: Tally::default(),
                leaf: Tally::default(),
            });
        if newly_seen {
            stats.total.credit(weight);
        }
        if newly_leaf {
            stats.leaf.credit(weight);
        }
        self.frame_slot(FrameKey::of(frame))
    }

    /// Index of `key` in the deduplicated frame table, inserting it if new.
    fn frame_slot(&mut self, key: FrameKey) -> usize {
        if let Some(index) = self.frame_index.get(&key) {
            return *index;
        }
        let index = self.frames.len();
        self.frames.push(key.clone());
        let _ = self.frame_index.insert(key, index);
        index
    }

    /// Ticks that kept a thread stack. Their summed time is the single
    /// denominator of every percentage, so no share exceeds 100%.
    #[must_use]
    pub fn sample_count(&self) -> u64 {
        self.busy.samples
    }

    /// Lines at or above the line threshold, hottest first, capped per file.
    #[must_use]
    pub fn hot_lines(&self, config: &HotspotConfig) -> Vec<HotLine> {
        let mut result: Vec<HotLine> = self
            .line_hits
            .iter()
            .flat_map(|(file, lines)| hot_lines_in_file(file, lines, self.busy, config))
            .collect();
        result.sort_by(hottest_line_first);
        result
    }

    /// Functions at or above the function threshold, hottest first.
    #[must_use]
    pub fn hot_functions(&self, config: &HotspotConfig) -> Vec<HotFunction> {
        let mut result: Vec<HotFunction> = self
            .function_stats
            .values()
            .filter(|stats| {
                self.busy.samples > 0
                    && stats.total.share_of(self.busy) >= config.function_threshold_pct
            })
            .map(|stats| HotFunction {
                name: stats.name.clone(),
                file: stats.file.clone(),
                line: stats.line,
                samples: saturating_i64(stats.total.samples),
                percentage: stats.total.share_of(self.busy),
                self_samples: saturating_i64(stats.leaf.samples),
                self_percentage: stats.leaf.share_of(self.busy),
            })
            .collect();
        // Equal inclusive totals (a stack's root and its callees) put the one
        // with more time of its own first, then order by name: never by hash order.
        result.sort_by(|a, b| {
            b.percentage
                .total_cmp(&a.percentage)
                .then_with(|| b.self_percentage.total_cmp(&a.self_percentage))
                .then_with(|| a.name.cmp(&b.name))
        });
        result
    }
}

/// Order hot lines by share of time, then by position.
fn hottest_line_first(a: &HotLine, b: &HotLine) -> std::cmp::Ordering {
    b.percentage
        .total_cmp(&a.percentage)
        .then_with(|| a.file.cmp(&b.file))
        .then_with(|| a.line.cmp(&b.line))
}

/// Hot lines of one file, hottest first, truncated to the per-file cap.
fn hot_lines_in_file(
    file: &str,
    lines: &HashMap<i64, Tally>,
    total: Tally,
    config: &HotspotConfig,
) -> Vec<HotLine> {
    let mut hot: Vec<HotLine> = lines
        .iter()
        .filter(|(_, hits)| total.samples > 0 && hits.share_of(total) >= config.line_threshold_pct)
        .map(|(line, hits)| HotLine {
            file: file.to_owned(),
            line: *line,
            samples: saturating_i64(hits.samples),
            percentage: hits.share_of(total),
        })
        .collect();
    hot.sort_by(hottest_line_first);
    hot.truncate(config.max_diagnostics_per_file);
    hot
}

/// Convert a count to the wire's signed integer, saturating.
#[must_use]
pub fn saturating_i64(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests;
