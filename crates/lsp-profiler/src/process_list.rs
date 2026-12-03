//! One OS enumeration per burst of process-list requests. Implements
//! [PROF-PROCESSES-SINGLE-FLIGHT].
//!
//! Reading the process table takes most of a second, so a request that
//! arrives while one is in flight joins it instead of reading the table again.
//! A request never takes a list that finished before it arrived.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use tokio::sync::Mutex;

use crate::error::ProfilerError;
use crate::process;
use crate::runtime::Runtime;
use crate::wire::ProcessInfo;

/// The newest enumeration and the request roots it answered.
#[derive(Debug)]
struct Listed {
    /// Which enumeration this is; numbers only grow.
    generation: u64,
    /// The `workspace_roots` the request sent, as wire strings.
    roots: Vec<String>,
    /// The processes it found.
    processes: Vec<ProcessInfo>,
}

/// Process lists shared by concurrent requests. A single slot: each
/// enumeration replaces the last, so it never holds more than one list.
#[derive(Debug, Default)]
pub struct SharedProcessList {
    /// How many enumerations have finished.
    finished: AtomicU64,
    /// The newest list, locked for the whole enumeration so callers queue.
    newest: Mutex<Option<Listed>>,
}

impl SharedProcessList {
    /// The processes `runtimes` recognise under `roots`, read once per burst.
    ///
    /// # Errors
    ///
    /// Returns an error when the enumeration task fails.
    pub async fn list(
        &self,
        runtimes: &[Arc<dyn Runtime>],
        roots: Vec<String>,
    ) -> Result<Vec<ProcessInfo>, ProfilerError> {
        let asked = self.finished.load(Ordering::SeqCst);
        let mut newest = self.newest.lock().await;
        if let Some(joined) = newest
            .as_ref()
            .filter(|listed| listed.generation > asked && listed.roots == roots)
        {
            return Ok(joined.processes.clone());
        }
        let processes = enumerate(runtimes.to_vec(), &roots).await?;
        let generation = self.finished.fetch_add(1, Ordering::SeqCst) + 1;
        *newest = Some(Listed {
            generation,
            roots,
            processes: processes.clone(),
        });
        drop(newest);
        Ok(processes)
    }
}

/// Read the OS table on a blocking thread.
async fn enumerate(
    runtimes: Vec<Arc<dyn Runtime>>,
    roots: &[String],
) -> Result<Vec<ProcessInfo>, ProfilerError> {
    let roots: Vec<PathBuf> = roots.iter().map(PathBuf::from).collect();
    tokio::task::spawn_blocking(move || {
        process::enumerate(&runtimes, &roots)
            .into_iter()
            .map(|found| found.info)
            .collect()
    })
    .await
    .map_err(|err| ProfilerError::Other(format!("process enumeration failed: {err}")))
}
