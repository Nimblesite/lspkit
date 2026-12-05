//! Service-side inlay hints, code lenses and code actions store.
//! Implements [PROF-LSP-HINTS], [PROF-LSP-LENSES] and [PROF-LSP-ACTIONS].
//!
//! Populated from CPU reports and memory outcomes, keyed by session and file
//! URI, and evicted whenever a session is cleared or the service shuts down
//! (memory-lifetime).

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde_json::json;

use crate::diagnostics::{DiagnosticStyle, codes};
use crate::memory::format_bytes;
use crate::service::ProfilerService;
use crate::wire::{
    AllocationSite, HotFunction, HotLine, MemoryOutcome, MemoryResult, ProfileReport,
    ProfilerCodeAction, ProfilerCodeLens, ProfilerInlayHint, SuspectedLeak, methods,
};

/// Per-URI annotations contributed by one session.
#[derive(Debug, Default, Clone)]
struct FileAnnotations {
    /// End-of-line inlay hints ([PROF-LSP-HINTS]).
    hints: Vec<ProfilerInlayHint>,
    /// Function/type summary lenses ([PROF-LSP-LENSES]).
    lenses: Vec<ProfilerCodeLens>,
    /// Follow-up diagnostic code actions ([PROF-LSP-ACTIONS]).
    actions: Vec<ProfilerCodeAction>,
}

/// URI → annotations for a single session.
type SessionAnnotations = HashMap<String, FileAnnotations>;

/// Service-side store of inlay hints, code lenses and code actions.
#[derive(Debug, Default)]
pub(crate) struct AnnotationsStore {
    /// Session ID → URI → annotations.
    by_session: Mutex<HashMap<String, SessionAnnotations>>,
}

impl AnnotationsStore {
    /// Lock the inner table, recovering cleanly from poison.
    fn lock(&self) -> MutexGuard<'_, HashMap<String, SessionAnnotations>> {
        self.by_session
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Replace `session_id`'s annotations with `files`.
    fn replace(&self, session_id: &str, files: SessionAnnotations) {
        let mut table = self.lock();
        if files.is_empty() {
            drop(table.remove(session_id));
        } else {
            drop(table.insert(session_id.to_owned(), files));
        }
    }

    /// Evict all annotations owned by `session_id` (memory-lifetime).
    pub(crate) fn clear_session(&self, session_id: &str) {
        drop(self.lock().remove(session_id));
    }

    /// Evict all annotations across every session (memory-lifetime).
    pub(crate) fn clear_all(&self) {
        self.lock().clear();
    }

    /// Collect merged annotations for `uri` using `pick`.
    fn collect<T: Clone>(&self, uri: &str, pick: impl Fn(&FileAnnotations) -> &[T]) -> Vec<T> {
        let table = self.lock();
        let mut out = Vec::new();
        for files in table.values() {
            if let Some(entry) = files.get(uri) {
                out.extend_from_slice(pick(entry));
            }
        }
        drop(table);
        out
    }
}

/// Convert a 1-based source line into a 0-based LSP line.
const fn zero_based(line: i64) -> i64 {
    if line > 0 { line - 1 } else { 0 }
}

/// Convert a file path to a canonical `file://` URI ([PROF-PATHS]).
fn file_uri(path: &str) -> Option<String> {
    lspkit::path::path_to_uri(Path::new(path)).ok()
}

/// Build annotations for a CPU report ([PROF-LSP-HINTS], [PROF-LSP-LENSES],
/// [PROF-LSP-ACTIONS]).
fn from_cpu_report(report: &ProfileReport, style: &DiagnosticStyle) -> SessionAnnotations {
    let mut files: SessionAnnotations = HashMap::new();
    let flame = report.artifacts.flamegraph_path.as_deref();
    let line_code = format!("{}{}", style.code_prefix, codes::PROF_LINE);
    for line in &report.hot_lines {
        add_hot_line(&mut files, line, report.total_samples, flame, &line_code);
    }
    for func in &report.hot_functions {
        add_hot_function(&mut files, func, flame);
    }
    files
}

/// Record one hot line's inlay hint and optional flamegraph code action.
fn add_hot_line(
    files: &mut SessionAnnotations,
    line: &HotLine,
    total_samples: i64,
    flamegraph_path: Option<&str>,
    code: &str,
) {
    let Some(uri) = file_uri(&line.file) else {
        return;
    };
    let entry = files.entry(uri).or_default();
    let zero = zero_based(line.line);
    entry.hints.push(ProfilerInlayHint {
        line: zero,
        label: format!("{:.1}% CPU", line.percentage),
        tooltip: format!(
            "Hot line: {:.1}% CPU ({}/{total_samples} samples)",
            line.percentage, line.samples
        ),
    });
    if let Some(path) = flamegraph_path {
        entry.actions.push(ProfilerCodeAction {
            line: zero,
            title: "Open flame graph".to_owned(),
            command: methods::OPEN_ARTIFACT.to_owned(),
            arguments: Some(json!({ "path": path }).to_string()),
            diagnostic_code: code.to_owned(),
        });
    }
}

/// Record one located hot function's code lens ([PROF-LSP-LENSES]).
fn add_hot_function(
    files: &mut SessionAnnotations,
    func: &HotFunction,
    flamegraph_path: Option<&str>,
) {
    let (Some(file), Some(line)) = (func.file.as_deref(), func.line) else {
        return;
    };
    let Some(uri) = file_uri(file) else {
        return;
    };
    let arguments = flamegraph_path.map(|path| json!({ "path": path }).to_string());
    files.entry(uri).or_default().lenses.push(ProfilerCodeLens {
        line: zero_based(line),
        title: format!(
            "{:.1}% CPU ({:.1}% self, {} samples)",
            func.percentage, func.self_percentage, func.samples
        ),
        command: methods::OPEN_ARTIFACT.to_owned(),
        arguments,
    });
}

/// Build annotations for a memory result ([PROF-LSP-HINTS], [PROF-LSP-LENSES],
/// [PROF-LSP-ACTIONS]).
fn from_memory_result(result: &MemoryResult, style: &DiagnosticStyle) -> SessionAnnotations {
    let mut files: SessionAnnotations = HashMap::new();
    match &result.outcome {
        MemoryOutcome::Snapshot { snapshot, .. } => {
            for site in &snapshot.sites {
                add_allocation_hint(&mut files, site);
            }
        }
        MemoryOutcome::Diff { leaks, .. } => {
            let code = format!("{}{}", style.code_prefix, codes::MEM_LEAK);
            for leak in leaks {
                add_leak_annotations(&mut files, &result.memory_session_id, leak, &code);
            }
        }
        MemoryOutcome::Ack
        | MemoryOutcome::Gc { .. }
        | MemoryOutcome::Refs { .. }
        | MemoryOutcome::Objects { .. } => {}
    }
    files
}

/// Record one located allocation site's end-of-line inlay hint.
fn add_allocation_hint(files: &mut SessionAnnotations, site: &AllocationSite) {
    let (Some(file), Some(line)) = (site.file.as_deref(), site.line) else {
        return;
    };
    let Some(uri) = file_uri(file) else {
        return;
    };
    let formatted = format_bytes(u64::try_from(site.size_bytes).unwrap_or(0));
    files.entry(uri).or_default().hints.push(ProfilerInlayHint {
        line: zero_based(line),
        label: formatted.clone(),
        tooltip: format!("Allocation site: {formatted} ({} objects)", site.count),
    });
}

/// Record a suspected leak's code lens and follow-up code actions.
fn add_leak_annotations(
    files: &mut SessionAnnotations,
    session_id: &str,
    leak: &SuspectedLeak,
    code: &str,
) {
    let (Some(file), Some(line)) = (leak.file.as_deref(), leak.line) else {
        return;
    };
    let Some(uri) = file_uri(file) else {
        return;
    };
    let entry = files.entry(uri).or_default();
    let zero = zero_based(line);
    let growth = format_bytes(u64::try_from(leak.size_growth).unwrap_or(0));
    let label = leak.type_name.as_deref().unwrap_or("allocation");
    let args = Some(json!({ "memory_session_id": session_id, "type_name": label }).to_string());
    entry.lenses.push(ProfilerCodeLens {
        line: zero,
        title: format!("+{growth} ({:?} leak)", leak.confidence),
        command: methods::MEMORY_REFERENCES.to_owned(),
        arguments: args.clone(),
    });
    if let Some(type_name) = leak.type_name.as_deref() {
        entry.actions.push(ProfilerCodeAction {
            line: zero,
            title: format!("Show what keeps {type_name} alive"),
            command: methods::MEMORY_REFERENCES.to_owned(),
            arguments: args.clone(),
            diagnostic_code: code.to_owned(),
        });
        entry.actions.push(ProfilerCodeAction {
            line: zero,
            title: format!("List objects of {type_name}"),
            command: methods::MEMORY_OBJECTS_BY_TYPE.to_owned(),
            arguments: args,
            diagnostic_code: code.to_owned(),
        });
    }
}

impl ProfilerService {
    /// Current end-of-line inlay hints for `uri` ([PROF-LSP-HINTS]).
    #[must_use]
    pub fn inlay_hints(&self, uri: &str) -> Vec<ProfilerInlayHint> {
        self.inner.annotations.collect(uri, |a| &a.hints)
    }

    /// Current code lenses for `uri` ([PROF-LSP-LENSES]).
    #[must_use]
    pub fn code_lenses(&self, uri: &str) -> Vec<ProfilerCodeLens> {
        self.inner.annotations.collect(uri, |a| &a.lenses)
    }

    /// Current follow-up code actions for `uri` ([PROF-LSP-ACTIONS]).
    #[must_use]
    pub fn code_actions(&self, uri: &str) -> Vec<ProfilerCodeAction> {
        self.inner.annotations.collect(uri, |a| &a.actions)
    }

    /// Record annotations from a CPU report.
    pub(crate) fn record_cpu_annotations(&self, report: &ProfileReport) {
        let files = from_cpu_report(report, &self.inner.config.style);
        self.inner.annotations.replace(&report.session_id, files);
    }

    /// Record annotations from a memory result.
    pub(crate) fn record_memory_annotations(&self, result: &MemoryResult) {
        let files = from_memory_result(result, &self.inner.config.style);
        self.inner
            .annotations
            .replace(&result.memory_session_id, files);
    }
}

#[cfg(test)]
#[path = "annotations_tests.rs"]
mod tests;
