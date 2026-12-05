//! Service-side per-URI diagnostics store. Implements [PROF-DIAGNOSTICS] and
//! [PROF-HOST-DIAGNOSTICS].
//!
//! Keeps the current profiler diagnostics keyed by session and URI so hosts
//! can merge them into `textDocument/publishDiagnostics` or pull diagnostics
//! whenever [`crate::ProfilerEvents::diagnostics_changed`] fires. Clearing a
//! session or shutting down evicts every entry (memory-lifetime).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::service::ProfilerService;
use crate::wire::{FileDiagnostics, ProfilerDiagnostic};

/// Per-URI diagnostics owned by one session.
type SessionFiles = HashMap<String, Vec<ProfilerDiagnostic>>;

/// Current profiler diagnostics across all active/reported sessions.
#[derive(Debug, Default)]
pub(crate) struct DiagnosticsStore {
    /// Session ID → URI → diagnostics.
    by_session: Mutex<HashMap<String, SessionFiles>>,
}

impl DiagnosticsStore {
    /// Lock the inner table, recovering cleanly from poison.
    fn lock(&self) -> MutexGuard<'_, HashMap<String, SessionFiles>> {
        self.by_session
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Replace `session_id`'s diagnostics with `files` and return every URI
    /// whose set changed, sorted deterministically.
    pub(crate) fn replace(&self, session_id: &str, files: &[FileDiagnostics]) -> Vec<String> {
        let mut next: SessionFiles = HashMap::new();
        for file in files {
            if !file.diagnostics.is_empty() {
                drop(next.insert(file.uri.clone(), file.diagnostics.clone()));
            }
        }
        let mut table = self.lock();
        let prev = table.remove(session_id).unwrap_or_default();
        let changed = diff_uris(&prev, &next);
        if !next.is_empty() {
            drop(table.insert(session_id.to_owned(), next));
        }
        changed
    }

    /// Remove all diagnostics belonging to `session_id`; returns affected URIs.
    pub(crate) fn clear_session(&self, session_id: &str) -> Vec<String> {
        let removed = self.lock().remove(session_id).unwrap_or_default();
        sorted_uris(removed.into_keys())
    }

    /// Remove every stored diagnostic across all sessions; returns affected URIs.
    pub(crate) fn clear_all(&self) -> Vec<String> {
        let drained: HashMap<String, SessionFiles> = std::mem::take(&mut *self.lock());
        let uris = drained.into_values().flat_map(HashMap::into_keys);
        sorted_uris(uris)
    }

    /// Merged diagnostics currently held for `uri` across all sessions.
    pub(crate) fn for_uri(&self, uri: &str) -> Vec<ProfilerDiagnostic> {
        let table = self.lock();
        let mut out = Vec::new();
        for files in table.values() {
            if let Some(items) = files.get(uri) {
                out.extend(items.iter().cloned());
            }
        }
        drop(table);
        out
    }

    /// All currently held diagnostics grouped by URI in sorted URI order.
    pub(crate) fn all(&self) -> Vec<FileDiagnostics> {
        let table = self.lock();
        let mut merged: BTreeMap<String, Vec<ProfilerDiagnostic>> = BTreeMap::new();
        for files in table.values() {
            for (uri, items) in files {
                merged
                    .entry(uri.clone())
                    .or_default()
                    .extend(items.iter().cloned());
            }
        }
        drop(table);
        merged
            .into_iter()
            .map(|(uri, diagnostics)| FileDiagnostics { uri, diagnostics })
            .collect()
    }
}

/// Sorted URIs whose diagnostic list differs between `prev` and `next`.
fn diff_uris(prev: &SessionFiles, next: &SessionFiles) -> Vec<String> {
    let all: BTreeSet<&str> = prev.keys().chain(next.keys()).map(String::as_str).collect();
    all.into_iter()
        .filter(|uri| prev.get(*uri) != next.get(*uri))
        .map(str::to_owned)
        .collect()
}

/// Deduplicate and sort a stream of URI strings.
fn sorted_uris(uris: impl Iterator<Item = String>) -> Vec<String> {
    let set: BTreeSet<String> = uris.collect();
    set.into_iter().collect()
}

impl ProfilerService {
    /// Current profiler diagnostics for `uri`, ready to merge into
    /// `textDocument/publishDiagnostics` ([PROF-DIAGNOSTICS], [PROF-HOST-DIAGNOSTICS]).
    #[must_use]
    pub fn diagnostics_for(&self, uri: &str) -> Vec<ProfilerDiagnostic> {
        self.inner.diagnostics.for_uri(uri)
    }

    /// Every file that currently carries profiler diagnostics, sorted by URI
    /// ([PROF-DIAGNOSTICS]).
    #[must_use]
    pub fn all_diagnostics(&self) -> Vec<FileDiagnostics> {
        self.inner.diagnostics.all()
    }

    /// Clear all stored diagnostics for `session_id` and notify the host of
    /// every affected URI ([PROF-DIAGNOSTICS]).
    pub async fn clear_diagnostics(&self, session_id: &str) {
        self.inner.annotations.clear_session(session_id);
        let changed = self.inner.diagnostics.clear_session(session_id);
        self.notify_diagnostics_changed(changed).await;
    }

    /// Clear every stored diagnostic across all sessions and notify the host
    /// ([PROF-DIAGNOSTICS], memory-lifetime).
    pub async fn clear_all_diagnostics(&self) {
        self.inner.annotations.clear_all();
        let changed = self.inner.diagnostics.clear_all();
        self.notify_diagnostics_changed(changed).await;
    }

    /// Update stored diagnostics for `session_id` and notify if any URI changed.
    pub(crate) async fn record_diagnostics(&self, session_id: &str, files: &[FileDiagnostics]) {
        let changed = self.inner.diagnostics.replace(session_id, files);
        self.notify_diagnostics_changed(changed).await;
    }

    /// Deliver a `diagnostics_changed` callback only when at least one URI changed.
    async fn notify_diagnostics_changed(&self, changed: Vec<String>) {
        if !changed.is_empty() {
            self.inner.events.diagnostics_changed(changed).await;
        }
    }
}

#[cfg(test)]
#[path = "diagnostics_store_tests.rs"]
mod tests;
