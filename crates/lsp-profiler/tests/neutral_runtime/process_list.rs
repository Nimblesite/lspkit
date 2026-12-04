//! Concurrent process lists share one OS enumeration. Tests
//! [PROF-PROCESSES-SINGLE-FLIGHT] (`SharpLsp` #666).

use std::error::Error;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError, mpsc};

use lsp_profiler::wire::methods;
use lsp_profiler::{
    Classification, CpuBackend, FrameFilter, MemoryBackend, ProcessCandidate, ProfilerConfig,
    ProfilerEvents, ProfilerService, Runtime,
};
use serde_json::{Value, json};

use crate::runtime::{HideScaffold, classified};
use crate::support::{Child, Recorder, at};

/// The burst `SharpLsp`'s log showed: fifteen requests within 2 ms.
const BURST: usize = 15;

/// Counts its enumerations and holds each one until the test releases it.
#[derive(Debug)]
struct GatedRuntime {
    /// How many times the OS table was offered for classification.
    calls: AtomicUsize,
    /// Tells the test an enumeration has started.
    entered: Mutex<mpsc::Sender<()>>,
    /// One message per enumeration the test lets finish.
    release: Mutex<mpsc::Receiver<()>>,
    /// The one PID it recognises.
    claimed: u32,
}

impl Runtime for GatedRuntime {
    fn id(&self) -> &'static str {
        "gated"
    }
    fn display_name(&self) -> &'static str {
        "Gated"
    }
    fn classify(&self, candidates: &[ProcessCandidate]) -> Vec<(usize, Classification)> {
        let _count = self.calls.fetch_add(1, Ordering::SeqCst);
        let told = self
            .entered
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .send(());
        assert!(told.is_ok(), "the test stopped listening");
        let released = self
            .release
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .recv();
        assert!(released.is_ok(), "the test dropped its release");
        candidates
            .iter()
            .position(|candidate| candidate.pid == self.claimed)
            .map(classified)
            .into_iter()
            .collect()
    }
    fn frame_filter(&self) -> &dyn FrameFilter {
        &HideScaffold
    }
    fn cpu(&self) -> Option<&dyn CpuBackend> {
        None
    }
    fn memory(&self) -> Option<&dyn MemoryBackend> {
        None
    }
}

/// The test's ends of the gate: the start signal and the release.
struct Gate {
    /// Receives one message as each enumeration starts.
    started: mpsc::Receiver<()>,
    /// Lets one enumeration finish per message.
    release: mpsc::Sender<()>,
}

/// The gated runtime claiming `claimed`, the service over it, and its gate.
fn gated(claimed: u32) -> (Arc<GatedRuntime>, ProfilerService, Gate) {
    let (entered, started) = mpsc::channel();
    let (release, released) = mpsc::channel();
    let runtime = Arc::new(GatedRuntime {
        calls: AtomicUsize::new(0),
        entered: Mutex::new(entered),
        release: Mutex::new(released),
        claimed,
    });
    let events: Arc<dyn ProfilerEvents> = Arc::new(Recorder::default());
    let plugged: Arc<dyn Runtime> = Arc::<GatedRuntime>::clone(&runtime);
    let service = ProfilerService::new(vec![plugged], ProfilerConfig::default(), events);
    (runtime, service, Gate { started, release })
}

/// Send `BURST` process-list requests at once; each task owns a service clone.
fn burst(service: &ProfilerService) -> Vec<tokio::task::JoinHandle<Value>> {
    (0..BURST)
        .map(|_| {
            let service = service.clone();
            tokio::spawn(async move {
                let answer = service
                    .handle(methods::PROCESSES, json!({ "workspace_roots": [] }))
                    .await;
                assert!(answer.is_ok(), "processes failed: {answer:?}");
                answer.unwrap_or_default()
            })
        })
        .collect()
}

/// Fire a burst, wait until its enumeration is in flight and every request has
/// queued behind it, then let exactly one enumeration finish.
async fn gated_burst(
    service: &ProfilerService,
    gate: Gate,
) -> Result<(Vec<Value>, Gate), Box<dyn Error>> {
    let handles = burst(service);
    let Gate { started, release } = gate;
    let started = tokio::task::spawn_blocking(move || started.recv().map(|()| started)).await??;
    tokio::task::yield_now().await;
    release.send(())?;
    let mut answers = Vec::with_capacity(handles.len());
    for handle in handles {
        answers.push(handle.await?);
    }
    Ok((answers, Gate { started, release }))
}

/// Every answer is the same list, and it holds the claimed process.
fn assert_one_list(answers: &[Value], own: u32) {
    assert_eq!(answers.len(), BURST);
    let first = answers.first().cloned().unwrap_or_default();
    let listed = at(&first, "/processes")
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert!(
        listed.iter().any(|p| at(p, "/pid") == own),
        "own process listed: {first}"
    );
    assert!(
        answers.iter().all(|answer| *answer == first),
        "every joined request gets one list"
    );
}

#[tokio::test]
async fn a_burst_of_process_lists_shares_one_enumeration_and_a_later_burst_reads_afresh() {
    let child = Child::spawn().expect("spawn an idle child");
    let (runtime, service, gate) = gated(child.pid());
    let (first, gate) = gated_burst(&service, gate).await.expect("first burst");
    assert_one_list(&first, child.pid());
    assert_eq!(
        runtime.calls.load(Ordering::SeqCst),
        1,
        "one enumeration per burst"
    );

    // A burst after the first has settled must not be served the stale list.
    let (later, _gate) = gated_burst(&service, gate).await.expect("later burst");
    assert_one_list(&later, child.pid());
    assert_eq!(
        runtime.calls.load(Ordering::SeqCst),
        2,
        "a later burst reads the OS again"
    );

    // The shared list, its enumeration tasks and every joined request keep
    // nothing of the runtime once the service is gone ([PROF-PROCESSES-SINGLE-FLIGHT]).
    let released = Arc::downgrade(&runtime);
    drop(runtime);
    drop(service);
    assert_eq!(
        released.strong_count(),
        0,
        "the process list retains its runtime after teardown"
    );
}
