//! Incremental pull-diagnostic truth. Implements [LSP-PULL-SALSA] and
//! [LSP-PULL-CONCURRENCY].
//!
//! Only Salsa retains computed diagnostics. The store retains input handles and
//! lock-free supersession/generation counters; protocol-side invalidation never
//! waits behind a running compiler query.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, TryLockError};

use lsp_types::Diagnostic;
use salsa::Setter;
use tokio_util::sync::CancellationToken;

/// A backend failure must remain an error, never an empty clean report.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("diagnostic analysis unavailable: {0}")]
pub struct AnalysisError(pub String);

/// Diagnostics for one current compiler snapshot, or an honest failure.
pub type Analysis = Result<Arc<Vec<Diagnostic>>, AnalysisError>;

/// A stale snapshot can be retried without hiding an actual backend failure.
/// Implements [LSP-PULL-CONCURRENCY].
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PullError {
    /// The compiler or query state is unavailable.
    #[error(transparent)]
    Analysis(#[from] AnalysisError),
    /// The completed query belongs to an input revision that has been replaced.
    #[error("diagnostic computation superseded by a newer revision")]
    Superseded,
    /// The caller abandoned this query; it must never become successful absence.
    #[error("diagnostic request cancelled")]
    Cancelled,
}

/// The compiler callback, invoked only on a Salsa miss.
pub type Analyzer = Arc<dyn Fn(&str) -> Analysis + Send + Sync>;

/// Compiler callback carrying the actual request lifetime. [LSP-PULL-CANCELLATION]
pub type CancellableAnalyzer = Arc<dyn Fn(&str, &CancellationToken) -> Analysis + Send + Sync>;

/// One pull response: diagnostics paired with the identity of the exact
/// snapshot that produced them (`p:…|d:…|g:…`), per [LSP-PULL-SALSA].
#[derive(Debug, Clone)]
pub struct PullReport {
    /// Opaque identity of the snapshot that produced `items`.
    pub result_id: String,
    /// Diagnostics of that snapshot; empty only on genuine success.
    pub items: Arc<Vec<Diagnostic>>,
}

impl PullReport {
    /// Pair successful analysis with the exact input identity that produced it.
    fn computed(
        revision: u64,
        version: i32,
        generation: u64,
        result: Analysis,
    ) -> Result<Self, PullError> {
        Ok(Self {
            result_id: identity(revision, version, generation),
            items: result?,
        })
    }
}

/// Cancellation never becomes successful diagnostic absence.
fn uncancelled(cancel: &CancellationToken) -> Result<(), PullError> {
    if cancel.is_cancelled() {
        Err(PullError::Cancelled)
    } else {
        Ok(())
    }
}

#[salsa::db]
/// Minimal database surface exposing the consumer's compiler callback.
trait DiagnosticDb: salsa::Database {
    /// Runs real analysis for `uri` under the database's request lifetime.
    fn analyze(&self, uri: &str) -> Analysis;
}

#[salsa::db]
#[derive(Clone)]
/// Owns the sole diagnostic memo and its current execution context.
struct Database {
    /// Owns Salsa's memo storage; no parallel diagnostic map is retained.
    storage: salsa::Storage<Self>,
    /// Consumer compiler invoked only when tracked inputs invalidate the memo.
    analyzer: CancellableAnalyzer,
    /// Lifetime of the currently executing query.
    cancellation: CancellationToken,
}

#[salsa::db]
impl salsa::Database for Database {}

#[salsa::db]
impl DiagnosticDb for Database {
    fn analyze(&self, uri: &str) -> Analysis {
        (self.analyzer)(uri, &self.cancellation)
    }
}

#[salsa::input]
struct WorkspaceInput {
    generation: u64,
}

#[salsa::input]
struct DocumentInput {
    #[returns(ref)]
    uri: String,
    version: i32,
    retry_revision: u64,
    /// `false` once retired. A flag, not an empty URI, so a consumer's own
    /// `""` is still analyzed. [LSP-PULL-FORGET]
    open: bool,
}

#[salsa::tracked(returns(clone))]
fn analyze(db: &dyn DiagnosticDb, document: DocumentInput, workspace: WorkspaceInput) -> Analysis {
    let _generation = workspace.generation(db);
    let _version = document.version(db);
    let _retry = document.retry_revision(db);
    if *document.open(db) {
        db.analyze(document.uri(db))
    } else {
        // A retired slot holds no document: its memo releases the old report.
        Ok(Arc::default())
    }
}

/// Query state serialized behind one mutex. Diagnostics computation is the only
/// accessor; counter changes stay outside so they never queue behind it.
#[derive(Clone)]
struct QueryState {
    /// Single memo database serialized only for diagnostic computation.
    database: Database,
    /// Workspace-wide engine generation input for inter-file invalidation.
    workspace: WorkspaceInput,
    /// Reusable per-document Salsa inputs keyed by canonical URI.
    documents: HashMap<String, DocumentInput>,
    /// Forgotten inputs, emptied and reused by the next opened document, so
    /// slots never outnumber the documents open at once. [LSP-PULL-FORGET]
    retired: Vec<DocumentInput>,
}

impl QueryState {
    /// A fresh database releases both input slots and diagnostic memos on drop.
    fn new(analyzer: CancellableAnalyzer) -> Self {
        let database = Database {
            storage: salsa::Storage::default(),
            analyzer,
            cancellation: CancellationToken::new(),
        };
        let workspace = WorkspaceInput::new(&database, 1);
        Self {
            database,
            workspace,
            documents: HashMap::new(),
            retired: Vec::new(),
        }
    }

    /// The input for a newly opened `uri`: a retired slot when one exists.
    fn admit(&mut self, uri: &str) -> DocumentInput {
        let document = match self.retired.pop() {
            Some(retired) => {
                let _empty = retired.set_uri(&mut self.database).to(uri.to_owned());
                let _retired = retired.set_open(&mut self.database).to(true);
                retired
            }
            None => DocumentInput::new(&self.database, uri.to_owned(), 0, 0, true),
        };
        let _absent = self.documents.insert(uri.to_owned(), document);
        document
    }

    /// Retire each closed document: drop its URI and memo, keep its slot.
    fn forget(&mut self, uris: &HashSet<String>) {
        let closed: Vec<DocumentInput> = uris
            .iter()
            .filter_map(|uri| self.documents.remove(uri))
            .collect();
        for document in closed {
            let _closed_uri = document.set_uri(&mut self.database).to(String::new());
            let _open = document.set_open(&mut self.database).to(false);
            let _released = analyze(&self.database, document, self.workspace);
            // Salsa frees a replaced memo only when its next revision starts;
            // a write to this retired slot alone starts it.
            self.retry(document);
            self.retired.push(document);
        }
    }

    /// Retire every URI queued in `pending`.
    fn forget_pending(&mut self, pending: &Mutex<HashSet<String>>) -> Result<(), PullError> {
        let uris = std::mem::take(&mut *pending.lock().map_err(poisoned)?);
        self.forget(&uris);
        Ok(())
    }

    /// Get or create the document handle, then refresh its editor version.
    fn document(&mut self, uri: &str, version: i32) -> DocumentInput {
        let document = match self.documents.get(uri) {
            Some(open) => *open,
            None => self.admit(uri),
        };
        if *document.version(&self.database) != version {
            let _previous_version = document.set_version(&mut self.database).to(version);
        }
        document
    }

    /// Apply the pending engine generation to the workspace input only when changed,
    /// then return the refreshed document handle. [LSP-PULL-CONCURRENCY]
    fn sync(&mut self, generation: u64, uri: &str, version: i32) -> DocumentInput {
        let document = self.document(uri, version);
        if *self.workspace.generation(&self.database) != generation {
            let _previous_generation = self
                .workspace
                .set_generation(&mut self.database)
                .to(generation);
        }
        document
    }

    /// Failed attempts invalidate only their Salsa query, preserving unrelated truth.
    fn retry(&mut self, document: DocumentInput) {
        // This private counter need only change; wrapping cannot reuse the current input value.
        let next = document.retry_revision(&self.database).wrapping_add(1);
        let _previous_retry = document.set_retry_revision(&mut self.database).to(next);
    }

    /// Cancellation belongs to execution context, never a second diagnostic cache.
    fn compute(
        &mut self,
        uri: &str,
        version: i32,
        revision: u64,
        generation: u64,
        cancel: &CancellationToken,
    ) -> Result<PullReport, PullError> {
        uncancelled(cancel)?;
        let document = self.sync(generation, uri, version);
        self.database.cancellation = cancel.clone();
        let result = analyze(&self.database, document, self.workspace);
        if result.is_err() {
            self.retry(document);
        }
        uncancelled(cancel)?;
        PullReport::computed(revision, version, generation, result)
    }
}

/// An analysis memo and the input identities for a single LSP connection.
///
/// Cloning shares one Salsa database and both snapshot counters, so every clone
/// observes the same snapshot identity for the same connection state.
#[derive(Clone)]
pub struct PullStore {
    /// Replaces database ownership without waiting behind active compiler work.
    query: Arc<Mutex<Arc<Mutex<QueryState>>>>,
    /// Recreates Salsa storage at the explicit document-close boundary.
    analyzer: CancellableAnalyzer,
    /// Editor/input supersession revision, advanced without waiting for compiler work.
    revision: Arc<AtomicU64>,
    /// Engine generation feeding Salsa without superseding in-flight snapshots.
    generation: Arc<AtomicU64>,
    /// Closed URIs the next query retires, so a close never waits behind the
    /// compiler. Drained by every query. [LSP-PULL-FORGET]
    forgotten: Arc<Mutex<HashSet<String>>>,
}

impl PullStore {
    /// Create a session whose compiler is called only for invalidated documents.
    #[must_use]
    pub fn new(analyzer: Analyzer) -> Self {
        Self::new_cancellable(Arc::new(move |uri, _cancel| analyzer(uri)))
    }

    /// Create a session that propagates cancellation through actual compiler work.
    #[must_use]
    pub fn new_cancellable(analyzer: CancellableAnalyzer) -> Self {
        Self {
            query: Arc::new(Mutex::new(Arc::new(Mutex::new(QueryState::new(
                Arc::clone(&analyzer),
            ))))),
            analyzer,
            revision: Arc::new(AtomicU64::new(1)),
            generation: Arc::new(AtomicU64::new(1)),
            forgotten: Arc::default(),
        }
    }

    /// Release all document inputs and diagnostic memos after a document closes.
    ///
    /// Salsa input slots cannot be deleted individually. Replacing the database
    /// releases idle storage immediately; active queries own old storage only
    /// until they complete and return superseded. No compiler lock is acquired.
    /// Other documents recompute under the advanced workspace identity.
    ///
    /// # Errors
    /// Returns an error if the database ownership lock was poisoned.
    pub fn clear(&self) -> Result<(), PullError> {
        let replacement = Arc::new(Mutex::new(QueryState::new(Arc::clone(&self.analyzer))));
        let previous = {
            let mut slot = self.query.lock().map_err(poisoned)?;
            self.invalidate();
            std::mem::replace(&mut *slot, replacement)
        };
        drop(previous);
        Ok(())
    }

    /// Release one closed document's input and memos; every other memo stays
    /// warm and no snapshot is superseded. [LSP-PULL-FORGET]
    ///
    /// When no query holds the lock, the document's diagnostics are freed
    /// before this returns. It never waits behind compiler work: while a query
    /// runs, the release is queued and the next query retires the document
    /// first. A later pull of `uri` recomputes. Forgetting an unknown or
    /// already forgotten URI is `Ok`.
    ///
    /// # Errors
    /// Returns an error if a store lock was poisoned.
    pub fn forget(&self, uri: &str) -> Result<(), PullError> {
        let _queued = self
            .forgotten
            .lock()
            .map_err(poisoned)?
            .insert(uri.to_owned());
        self.retire_forgotten()
    }

    /// Retire every queued close now, unless a query holds the state: that
    /// query calls this again once it releases the state, so none waits for a
    /// later pull. Lock order: database owner, query state, then the queue.
    fn retire_forgotten(&self) -> Result<(), PullError> {
        let shared = Arc::clone(&*self.query.lock().map_err(poisoned)?);

        match shared.try_lock() {
            Ok(mut query) => query.forget_pending(&self.forgotten),
            Err(TryLockError::WouldBlock) => Ok(()),
            Err(TryLockError::Poisoned(source)) => Err(poisoned(source).into()),
        }
    }

    /// Supersede in-flight work and invalidate inter-file dependencies.
    ///
    /// Editor/input changes advance both counters. The pending Salsa generation
    /// is applied lazily by the next query, so invalidation never blocks behind
    /// a running computation. [LSP-PULL-CONCURRENCY]
    pub fn invalidate(&self) {
        let _previous_generation = self.generation.fetch_add(1, Ordering::AcqRel);
        let _previous_revision = self.revision.fetch_add(1, Ordering::AcqRel);
    }

    /// Recompute future pulls without superseding work already in flight.
    ///
    /// Engine changes advance only the Salsa generation and result identity.
    /// [LSP-PULL-CONCURRENCY]
    pub fn engine_changed(&self) {
        let _previous_generation = self.generation.fetch_add(1, Ordering::AcqRel);
    }

    /// Current snapshot revision; never touches the query mutex. [LSP-PULL-CONCURRENCY]
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    /// Opaque identity of the snapshot at `version`. Lock-free: inspection
    /// never computes diagnostics nor waits on the query mutex. [LSP-PULL-SALSA]
    #[must_use]
    pub fn result_id(&self, version: i32) -> String {
        identity(
            self.revision(),
            version,
            self.generation.load(Ordering::Acquire),
        )
    }

    /// Analyze the current snapshot through the single Salsa query. [LSP-PULL-SALSA]
    ///
    /// Locks the query state, captures both counters *after* the lock, applies
    /// that exact generation and document version, and runs the tracked query.
    /// The returned identity and items come from the same captured snapshot;
    /// if the atomic revision moved while computing, the superseded report is
    /// discarded rather than paired with a newer identity. [LSP-PULL-CONCURRENCY]
    ///
    /// # Errors
    /// Returns the compiler failure without converting it into diagnostic
    /// absence; a backend error also invalidates the memo so a later revision
    /// retries the query instead of replaying the failure.
    pub fn diagnostics(&self, uri: &str, version: i32) -> Result<PullReport, PullError> {
        self.diagnostics_cancellable(uri, version, &CancellationToken::new())
    }

    /// Query with the caller's lifetime; a cancelled attempt is never memoized as clean.
    ///
    /// # Errors
    /// Returns cancellation, supersession, or the real backend failure.
    pub fn diagnostics_cancellable(
        &self,
        uri: &str,
        version: i32,
        cancel: &CancellationToken,
    ) -> Result<PullReport, PullError> {
        uncancelled(cancel)?;
        let pulled = self.pull_locked(uri, version, cancel);
        // Closes that arrived while this query held the state retire now.
        self.retire_forgotten()?;
        pulled
    }

    /// One pull under the query lock, retiring queued closes first.
    fn pull_locked(
        &self,
        uri: &str,
        version: i32,
        cancel: &CancellationToken,
    ) -> Result<PullReport, PullError> {
        let shared = Arc::clone(&*self.query.lock().map_err(poisoned)?);
        let mut query = shared.lock().map_err(poisoned)?;
        query.forget_pending(&self.forgotten)?;
        let revision = self.query_revision(&shared)?;
        let generation = self.generation.load(Ordering::Acquire);
        // The query lock covers the computation and the supersession check.
        let report = query
            .compute(uri, version, revision, generation, cancel)
            .and_then(|report| self.current(revision, report));
        drop(query);
        report
    }

    /// `report`, unless a clear replaced `revision` while it was computed.
    fn current(&self, revision: u64, report: PullReport) -> Result<PullReport, PullError> {
        if self.revision() == revision {
            Ok(report)
        } else {
            Err(PullError::Superseded)
        }
    }

    /// A queued query cannot use discarded inputs under a replacement identity.
    fn query_revision(&self, shared: &Arc<Mutex<QueryState>>) -> Result<u64, PullError> {
        let current = self.query.lock().map_err(poisoned)?;
        if !Arc::ptr_eq(&current, shared) {
            return Err(PullError::Superseded);
        }
        Ok(self.revision())
    }
}

/// Poisoned query lock: an honest failure, never a panic across the boundary.
fn poisoned(source: impl std::fmt::Display) -> AnalysisError {
    AnalysisError(format!("diagnostic query lock poisoned: {source}"))
}

impl std::fmt::Debug for PullStore {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PullStore")
            .field("revision", &self.revision())
            .finish_non_exhaustive()
    }
}

/// Snapshot identity in the wire-stable `p:…|d:…|g:…` form.
fn identity(revision: u64, version: i32, generation: u64) -> String {
    format!("p:{revision}|d:{version}|g:{generation}")
}

#[cfg(test)]
mod memory_tests {
    use super::{Arc, PullError, PullStore};

    #[test]
    fn cleared_database_cannot_publish_under_the_replacement_revision() {
        let store = PullStore::new(Arc::new(|_| Ok(Arc::new(Vec::new()))));
        let populated = store.diagnostics("file:///closed.json", 1);
        assert!(populated.is_ok(), "populate Salsa input: {populated:?}");
        let queued = store.query.lock().ok().map(|owner| Arc::clone(&*owner));
        assert!(queued.is_some(), "database owner lock");
        let Some(queued) = queued else {
            return;
        };
        let allocation = Arc::downgrade(&queued);
        assert_eq!(store.clear(), Ok(()), "discard closed inputs");
        assert_eq!(store.query_revision(&queued), Err(PullError::Superseded));
        drop(queued);
        assert_eq!(
            allocation.strong_count(),
            0,
            "queued ownership releases Salsa inputs and URI strings"
        );
    }
}
