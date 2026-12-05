//! Per-URI diagnostics merger across independent sources (e.g. language
//! analysis + profiler). Implements [PROF-HOST-DIAGNOSTICS] and [MEM-LIFETIME].
//!
//! LSP `textDocument/publishDiagnostics` replaces a URI's entire diagnostic
//! set. [`DiagnosticMerger`] keeps each source's slice separate and produces
//! the combined list per URI whenever any source updates or clears.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, MutexGuard, PoisonError};

use lspkit::Generation;
use lspkit::vfs::DocumentUri;

use super::{Diagnostic, DiagnosticsBatch, DiagnosticsBus};

/// Per-source slices for a single URI, ordered deterministically by source key.
type SourceSlices = BTreeMap<String, Vec<Diagnostic>>;

/// Merges diagnostics from independent sources per URI without clobbering.
#[derive(Default)]
pub struct DiagnosticMerger {
    /// URI → source key → diagnostics.
    by_uri: Mutex<HashMap<DocumentUri, SourceSlices>>,
}

impl DiagnosticMerger {
    /// New empty merger.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Lock the inner table, recovering cleanly from poison.
    fn lock(&self) -> MutexGuard<'_, HashMap<DocumentUri, SourceSlices>> {
        self.by_uri.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Replace `source`'s diagnostics for `uri` and return the merged list for
    /// `uri` across all sources. Evicts empty sources and empty URIs.
    #[must_use]
    pub fn update(
        &self,
        source: &str,
        uri: &DocumentUri,
        diagnostics: Vec<Diagnostic>,
    ) -> Vec<Diagnostic> {
        let mut table = self.lock();
        if diagnostics.is_empty() {
            remove_source_for_uri(&mut table, source, uri);
        } else {
            let entry = table.entry(uri.clone()).or_default();
            drop(entry.insert(source.to_owned(), diagnostics));
        }
        let merged = collect_uri(&table, uri);
        drop(table);
        merged
    }

    /// Remove `source` from every URI that carried it, returning `(uri, merged)`
    /// for each affected URI in deterministic URI order.
    #[must_use]
    pub fn clear_source(&self, source: &str) -> Vec<(DocumentUri, Vec<Diagnostic>)> {
        let mut table = self.lock();
        let affected: Vec<DocumentUri> = table
            .iter()
            .filter(|(_, slices)| slices.contains_key(source))
            .map(|(uri, _)| uri.clone())
            .collect();
        let mut updates = Vec::with_capacity(affected.len());
        for uri in affected {
            remove_source_for_uri(&mut table, source, &uri);
            let merged = collect_uri(&table, &uri);
            updates.push((uri, merged));
        }
        drop(table);
        updates.sort_by(|a, b| a.0.as_str().cmp(b.0.as_str()));
        updates
    }

    /// Current merged diagnostics for `uri` across all sources.
    #[must_use]
    pub fn merged(&self, uri: &DocumentUri) -> Vec<Diagnostic> {
        let table = self.lock();
        let out = collect_uri(&table, uri);
        drop(table);
        out
    }

    /// Evict every source's diagnostics for `uri` (e.g. on `didClose`).
    pub fn forget_uri(&self, uri: &DocumentUri) {
        drop(self.lock().remove(uri));
    }

    /// Number of URIs currently holding at least one diagnostic.
    #[must_use]
    pub fn tracked_uris(&self) -> usize {
        self.lock().len()
    }

    /// Update `source` for `uri` and publish the merged batch onto `bus`.
    pub async fn publish_merged(
        &self,
        bus: &DiagnosticsBus,
        source: &str,
        uri: DocumentUri,
        generation: Generation,
        diagnostics: Vec<Diagnostic>,
    ) {
        let merged = self.update(source, &uri, diagnostics);
        bus.publish(DiagnosticsBatch::new(uri, generation, merged))
            .await;
    }
}

/// Drop `source` from `uri`, evicting `uri` when no sources remain.
fn remove_source_for_uri(
    table: &mut HashMap<DocumentUri, SourceSlices>,
    source: &str,
    uri: &DocumentUri,
) {
    let empty = table.get_mut(uri).is_some_and(|slices| {
        drop(slices.remove(source));
        slices.is_empty()
    });
    if empty {
        drop(table.remove(uri));
    }
}

/// Concatenate all sources' diagnostics for `uri` in deterministic source order.
fn collect_uri(table: &HashMap<DocumentUri, SourceSlices>, uri: &DocumentUri) -> Vec<Diagnostic> {
    table.get(uri).map_or_default(|slices| {
        slices
            .values()
            .flat_map(|items| items.iter().cloned())
            .collect()
    })
}

impl std::fmt::Debug for DiagnosticMerger {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DiagnosticMerger")
            .field("tracked_uris", &self.tracked_uris())
            .finish_non_exhaustive()
    }
}
