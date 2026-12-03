//! At most one heap capture per target process. Implements
//! [PROF-MEMORY-ONE-CAPTURE].
//!
//! A capture reads the whole managed heap and can need gigabytes, so two at
//! once on one process double that cost and starve each other's event buffer.
//! Every memory step on a process holds that process's lock; a second step on
//! it, from the same session or another, queues until the first answers.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError, Weak};

use tokio::sync::{Mutex as AsyncMutex, OwnedMutexGuard};

/// The per-process locks, each removed once nothing holds or awaits it.
type Locks = Mutex<HashMap<u32, Weak<AsyncMutex<()>>>>;

/// The capture locks of every process with a step running or queued.
#[derive(Debug, Default)]
pub(crate) struct Captures {
    /// One lock per process; an entry lives only while a [`Capture`] does.
    locks: Arc<Locks>,
}

/// One step's turn on a process, from the moment it queues. Dropping it, held
/// or still queued, releases the turn and removes the process's entry when no
/// other step holds or awaits it.
#[derive(Debug)]
pub(crate) struct Capture {
    /// The process this turn is on.
    pid: u32,
    /// Keeps the process's lock alive while this step holds or awaits it.
    lock: Option<Arc<AsyncMutex<()>>>,
    /// The turn itself, once granted.
    turn: Option<OwnedMutexGuard<()>>,
    /// The map to remove the entry from.
    locks: Arc<Locks>,
}

impl Captures {
    /// Wait for `pid`'s turn. Cancelling the wait releases the place in line.
    pub(crate) async fn capture(&self, pid: u32) -> Capture {
        let mut capture = Capture {
            pid,
            lock: Some(self.lock_of(pid)),
            turn: None,
            locks: Arc::clone(&self.locks),
        };
        if let Some(lock) = capture.lock.as_ref().map(Arc::clone) {
            capture.turn = Some(lock.lock_owned().await);
        }
        capture
    }

    /// The live lock of `pid`, created if no step holds or awaits one.
    fn lock_of(&self, pid: u32) -> Arc<AsyncMutex<()>> {
        let mut locks = self.locks.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(live) = locks.get(&pid).and_then(Weak::upgrade) {
            return live;
        }
        let fresh = Arc::new(AsyncMutex::new(()));
        drop(locks.insert(pid, Arc::downgrade(&fresh)));
        fresh
    }

    /// How many processes have a step running or queued.
    #[cfg(test)]
    pub(crate) fn tracked(&self) -> usize {
        self.locks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        drop(self.turn.take());
        drop(self.lock.take());
        let mut locks = self.locks.lock().unwrap_or_else(PoisonError::into_inner);
        if locks
            .get(&self.pid)
            .is_some_and(|lock| lock.strong_count() == 0)
        {
            drop(locks.remove(&self.pid));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Captures;

    #[tokio::test]
    async fn a_released_or_abandoned_turn_leaves_no_entry() {
        let captures = Captures::default();
        let held = captures.capture(7).await;
        assert_eq!(captures.tracked(), 1);

        // A second step on the same process queues; abandoning it keeps the holder's entry.
        let queued = futures_poll_once(std::pin::pin!(captures.capture(7)))
            .await
            .is_none();
        assert!(queued, "the second step must queue");
        assert_eq!(captures.tracked(), 1, "the holder still owns the entry");

        // Another process runs at once, and every entry goes when its turn ends.
        let other = captures.capture(8).await;
        assert_eq!(captures.tracked(), 2);
        drop(held);
        drop(other);
        assert_eq!(captures.tracked(), 0, "no released turn leaves an entry");

        // The process can be captured again afterwards.
        drop(captures.capture(7).await);
        assert_eq!(captures.tracked(), 0);
    }

    /// Poll `future` once: `Some` when it is ready, `None` when it waits.
    async fn futures_poll_once<F: std::future::Future + Unpin>(future: F) -> Option<F::Output> {
        tokio::select! {
            biased;
            output = future => Some(output),
            () = std::future::ready(()) => None,
        }
    }
}
