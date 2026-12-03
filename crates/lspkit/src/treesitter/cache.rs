//! Content-hash-keyed parse cache.
//!
//! Parse trees are cached by `(language_name, content_hash)`. Repeated parses
//! of identical source bytes return the cached tree directly. The cache keeps
//! at most [`MAX_TREES`] trees and evicts the oldest first, so editing a
//! document never leaves one tree per version behind. [MEM-LIFETIME-PARSE-CACHE]

use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, VecDeque};
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use tree_sitter::{Language, Parser, Tree};

use crate::treesitter::parser::ParserError;

/// FNV-1a-style content hash. Cheap to compute, sufficient for cache keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ContentHash(u64);

impl ContentHash {
    /// Compute a hash of `source`.
    #[must_use]
    pub fn of(source: &[u8]) -> Self {
        let mut hasher = DefaultHasher::new();
        source.hash(&mut hasher);
        Self(hasher.finish())
    }

    /// Raw value.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

/// Most trees one cache keeps; older trees are evicted first.
pub const MAX_TREES: usize = 128;

/// Cache key: language identity and exact source-content hash.
type Key = (String, ContentHash);

/// Trees and their eviction order, changed together under one lock.
#[derive(Default)]
struct Trees {
    /// Trees shared by language identity and exact source-content hash.
    entries: HashMap<Key, Arc<Tree>>,
    /// Keys in insertion order, oldest first; the eviction boundary.
    order: VecDeque<Key>,
}

impl Trees {
    /// Store `tree` as the newest entry and evict past [`MAX_TREES`]. Racing
    /// parsers may replace an equivalent tree; either tree remains valid.
    fn insert(&mut self, key: Key, tree: Arc<Tree>) {
        let _replaced = self.entries.insert(key.clone(), tree);
        self.order.retain(|queued| queued != &key);
        self.order.push_back(key);
        let excess = self.order.len().saturating_sub(MAX_TREES);
        for oldest in self.order.drain(..excess) {
            let _evicted = self.entries.remove(&oldest);
        }
    }
}

/// Concurrent parse cache.
#[derive(Default, Clone)]
pub struct ParseCache {
    /// Cached trees shared by cheap clones; no guard outlives one method.
    trees: Arc<Mutex<Trees>>,
}

impl ParseCache {
    /// New empty cache.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Parse `source` for `language`, returning a shared tree.
    ///
    /// # Errors
    /// Returns [`ParserError`] if tree-sitter rejects the language or yields no tree.
    pub fn parse(
        &self,
        language_name: &str,
        language: &Language,
        source: &[u8],
    ) -> Result<Arc<Tree>, ParserError> {
        let key = (language_name.to_owned(), ContentHash::of(source));
        if let Some(existing) = self.locked().entries.get(&key) {
            return Ok(Arc::clone(existing));
        }
        let mut parser = Parser::new();
        parser
            .set_language(language)
            .map_err(|source| ParserError::Language(language_name.to_owned(), source))?;
        self.store(key, parser.parse(source, None))
    }

    /// A native parse without a tree must never populate the shared cache.
    fn store(&self, key: Key, tree: Option<Tree>) -> Result<Arc<Tree>, ParserError> {
        let Some(tree) = tree else {
            return Err(ParserError::NoTree(key.0));
        };
        let arc = Arc::new(tree);
        self.locked().insert(key, Arc::clone(&arc));
        Ok(arc)
    }

    /// The cached trees; a panicked holder left them whole.
    fn locked(&self) -> MutexGuard<'_, Trees> {
        self.trees.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Drop all cached trees.
    pub fn clear(&self) {
        *self.locked() = Trees::default();
    }

    /// Number of cached trees.
    #[must_use]
    pub fn len(&self) -> usize {
        self.locked().entries.len()
    }

    /// `true` if the cache is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.locked().entries.is_empty()
    }
}

impl std::fmt::Debug for ParseCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ParseCache")
            .field("entries", &self.len())
            .finish_non_exhaustive()
    }
}

// The native parser's absent-result path cannot be forced through safe language handles.
#[cfg(test)]
mod tests {
    use super::{ContentHash, ParseCache, ParserError};

    #[test]
    fn a_missing_native_tree_never_enters_the_cache() {
        let cache = ParseCache::new();
        let key = ("rust".to_owned(), ContentHash::of(b"fn main() {}"));
        assert!(
            matches!(cache.store(key.clone(), None), Err(ParserError::NoTree(name)) if name == "rust")
        );
        let message = cache
            .store(key, None)
            .map(|_| ())
            .map_err(|e| e.to_string());
        assert_eq!(
            message,
            Err("tree-sitter produced no tree for language rust".to_owned())
        );
        assert!(cache.is_empty());
    }
}
