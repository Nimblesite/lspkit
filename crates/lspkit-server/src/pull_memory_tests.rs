//! Memory-lifetime tests for [`super::PullStore`] ([MEM-LIFETIME]).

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
