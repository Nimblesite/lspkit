//! At most one heap capture per target process. Tests
//! [PROF-MEMORY-ONE-CAPTURE] (`SharpLsp` #664).

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use async_trait::async_trait;
use lsp_profiler::memory::{MemoryAction, MemoryError, MemoryPayload};
use lsp_profiler::wire::{MemoryCapabilities, MemoryMode, methods};
use lsp_profiler::{
    Classification, CpuBackend, FrameFilter, MemoryBackend, MemoryContext, ProcessCandidate,
    ProfilerConfig, ProfilerEvents, ProfilerService, Runtime, TypeQuery,
};
use serde_json::{Value, json};
use tokio::sync::{Mutex, mpsc};

use crate::runtime::{HideScaffold, classified, direct, heap};
use crate::support::{Child, Recorder, at};

/// Virtual time a queued start waits; elapses only once every task is idle.
const IDLE: std::time::Duration = std::time::Duration::from_secs(3600);

/// Room for every signal one test sends.
const SIGNALS: usize = 8;

/// A heap reader that counts captures in flight and holds each until released.
#[derive(Debug)]
struct GatedHeap {
    /// Captures running right now.
    in_flight: AtomicUsize,
    /// The most captures that ever ran at once.
    most: AtomicUsize,
    /// Tells the test a capture has started.
    entered: mpsc::Sender<()>,
    /// One message per capture the test lets finish.
    release: Mutex<mpsc::Receiver<()>>,
    /// Whether starting a session captures a baseline, as a direct runtime may.
    capture_on_start: bool,
}

impl GatedHeap {
    /// Run one capture, held until the test releases it.
    async fn capture(&self) -> Result<MemoryAction, MemoryError> {
        let now = self.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
        let _most = self.most.fetch_max(now, Ordering::SeqCst);
        self.entered
            .send(())
            .await
            .map_err(|err| MemoryError::Payload(err.to_string()))?;
        let released = self.release.lock().await.recv().await;
        let _left = self.in_flight.fetch_sub(1, Ordering::SeqCst);
        released.ok_or_else(|| MemoryError::Payload("the test dropped its release".to_owned()))?;
        Ok(direct(MemoryPayload::Snapshot(heap(1))))
    }
}

#[async_trait]
impl MemoryBackend for GatedHeap {
    fn capabilities(&self) -> MemoryCapabilities {
        MemoryCapabilities {
            mode: MemoryMode::Direct,
            allocation_sites: true,
            references: false,
            objects_by_type: false,
            gc_collect: false,
        }
    }
    async fn start(&self, _context: &MemoryContext) -> Result<MemoryAction, MemoryError> {
        if self.capture_on_start {
            return self.capture().await;
        }
        Ok(direct(MemoryPayload::Snapshot(heap(1))))
    }
    async fn snapshot(&self, _context: &MemoryContext) -> Result<MemoryAction, MemoryError> {
        self.capture().await
    }
    async fn diff(&self, _context: &MemoryContext) -> Result<MemoryAction, MemoryError> {
        self.capture().await
    }
    async fn references(
        &self,
        _context: &MemoryContext,
        _query: &TypeQuery,
    ) -> Result<MemoryAction, MemoryError> {
        Err(MemoryError::Unsupported("references".to_owned()))
    }
    async fn objects_by_type(
        &self,
        _context: &MemoryContext,
        _query: &TypeQuery,
    ) -> Result<MemoryAction, MemoryError> {
        Err(MemoryError::Unsupported("objects".to_owned()))
    }
    async fn gc_collect(&self, _context: &MemoryContext) -> Result<MemoryAction, MemoryError> {
        Err(MemoryError::Unsupported("gc".to_owned()))
    }
    async fn stop(&self, _context: &MemoryContext) -> Result<MemoryAction, MemoryError> {
        Ok(direct(MemoryPayload::Ack))
    }
    async fn parse(
        &self,
        _context: &MemoryContext,
        _output: &str,
    ) -> Result<MemoryPayload, MemoryError> {
        Err(MemoryError::Payload(
            "a direct runtime parses nothing".to_owned(),
        ))
    }
}

/// A runtime claiming one PID whose heap is [`GatedHeap`].
#[derive(Debug)]
struct GatedMemoryRuntime {
    /// The one PID it recognises.
    claimed: u32,
    /// Its heap reader.
    heap: GatedHeap,
}

impl Runtime for GatedMemoryRuntime {
    fn id(&self) -> &'static str {
        "gated-memory"
    }
    fn display_name(&self) -> &'static str {
        "Gated memory"
    }
    fn classify(&self, candidates: &[ProcessCandidate]) -> Vec<(usize, Classification)> {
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
        Some(&self.heap)
    }
}

/// The runtime, the service over it, the start signal and the release.
fn gated(
    claimed: u32,
    capture_on_start: bool,
) -> (
    Arc<GatedMemoryRuntime>,
    ProfilerService,
    mpsc::Receiver<()>,
    mpsc::Sender<()>,
) {
    let (entered, started) = mpsc::channel(SIGNALS);
    let (release, released) = mpsc::channel(SIGNALS);
    let runtime = Arc::new(GatedMemoryRuntime {
        claimed,
        heap: GatedHeap {
            in_flight: AtomicUsize::new(0),
            most: AtomicUsize::new(0),
            entered,
            release: Mutex::new(released),
            capture_on_start,
        },
    });
    let events: Arc<dyn ProfilerEvents> = Arc::new(Recorder::default());
    let plugged: Arc<dyn Runtime> = Arc::<GatedMemoryRuntime>::clone(&runtime);
    let service = ProfilerService::new(vec![plugged], ProfilerConfig::default(), events);
    (runtime, service, started, release)
}

/// Start a memory session on `pid` and return its ID.
async fn session(service: &ProfilerService, pid: u32) -> String {
    let started = service
        .handle(
            methods::MEMORY_START,
            json!({ "pid": pid, "runtime": "gated-memory" }),
        )
        .await
        .unwrap_or_default();
    at(&started, "/memory_session_id")
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

/// Send `method` on `session` from its own task.
fn step(
    service: &ProfilerService,
    method: &'static str,
    session: String,
) -> tokio::task::JoinHandle<Value> {
    let service = service.clone();
    tokio::spawn(async move {
        let answer = service
            .handle(method, json!({ "memory_session_id": session }))
            .await;
        assert!(answer.is_ok(), "{method} failed: {answer:?}");
        answer.unwrap_or_default()
    })
}

/// Let every runnable task reach its next wait.
async fn settle() {
    for _ in 0..SIGNALS {
        tokio::task::yield_now().await;
    }
}

#[tokio::test]
async fn two_captures_of_one_process_queue_and_each_answers() {
    let child = Child::spawn().expect("spawn an idle child");
    let (runtime, service, mut started, release) = gated(child.pid(), false);
    let first = session(&service, child.pid()).await;
    let second = session(&service, child.pid()).await;
    assert!(
        !first.is_empty() && !second.is_empty() && first != second,
        "two sessions: {first} {second}"
    );

    // A snapshot on one session and a diff on another, same process, at once.
    let snapshot = step(&service, methods::MEMORY_SNAPSHOT, first.clone());
    let diff = step(&service, methods::MEMORY_DIFF, second.clone());
    started.recv().await.expect("the first capture starts");
    settle().await;
    assert!(
        started.try_recv().is_err(),
        "a second capture of one process must queue"
    );
    assert_eq!(runtime.heap.in_flight.load(Ordering::SeqCst), 1);

    release.send(()).await.expect("release the first capture");
    started
        .recv()
        .await
        .expect("the queued capture starts once the first ends");
    release.send(()).await.expect("release the second capture");
    let answers = [
        snapshot.await.expect("snapshot task"),
        diff.await.expect("diff task"),
    ];
    assert!(
        answers.iter().all(|answer| !at(answer, "/kind").is_null()),
        "both answer: {answers:?}"
    );
    assert_eq!(
        runtime.heap.most.load(Ordering::SeqCst),
        1,
        "never two captures at once"
    );
    assert_eq!(runtime.heap.in_flight.load(Ordering::SeqCst), 0);

    // With the first two done, a third capture runs straight away.
    let third = step(&service, methods::MEMORY_SNAPSHOT, first);
    started
        .recv()
        .await
        .expect("a later capture starts at once");
    release.send(()).await.expect("release the third capture");
    assert!(!at(&third.await.expect("third task"), "/kind").is_null());
    assert_eq!(runtime.heap.most.load(Ordering::SeqCst), 1);
}

/// Start a memory session on `pid` from its own task.
fn start(service: &ProfilerService, pid: u32) -> tokio::task::JoinHandle<Value> {
    let service = service.clone();
    tokio::spawn(async move {
        let answer = service
            .handle(
                methods::MEMORY_START,
                json!({ "pid": pid, "runtime": "gated-memory" }),
            )
            .await;
        assert!(answer.is_ok(), "start failed: {answer:?}");
        answer.unwrap_or_default()
    })
}

// The paused clock only advances once every task is idle, blocking work
// included, so the wait below ends only if the start is stuck behind the lock.
#[tokio::test(start_paused = true)]
async fn a_start_that_captures_queues_behind_a_capture_of_the_same_process() {
    let child = Child::spawn().expect("spawn an idle child");
    let (runtime, service, mut started, release) = gated(child.pid(), true);
    let first = start(&service, child.pid());
    started.recv().await.expect("the first start captures");
    release.send(()).await.expect("release the first start");
    let first = first.await.expect("first start task");
    let session = at(&first, "/memory_session_id")
        .as_str()
        .unwrap_or_default()
        .to_owned();
    assert!(!session.is_empty(), "first session: {first}");

    // A snapshot holds the process; a second session's start must wait for it.
    let snapshot = step(&service, methods::MEMORY_SNAPSHOT, session);
    started.recv().await.expect("the snapshot starts");
    let second = start(&service, child.pid());
    let entered = tokio::time::timeout(IDLE, started.recv()).await;
    assert!(
        entered.is_err(),
        "a start's capture must queue behind the snapshot"
    );
    assert_eq!(runtime.heap.in_flight.load(Ordering::SeqCst), 1);

    release.send(()).await.expect("release the snapshot");
    started
        .recv()
        .await
        .expect("the queued start captures once the snapshot ends");
    release.send(()).await.expect("release the second start");
    let snapshot = snapshot.await.expect("snapshot task");
    let second = second.await.expect("second start task");
    assert!(
        !at(&snapshot, "/kind").is_null(),
        "snapshot answers: {snapshot}"
    );
    assert!(
        !at(&second, "/memory_session_id").is_null(),
        "second start answers: {second}"
    );
    assert_eq!(
        runtime.heap.most.load(Ordering::SeqCst),
        1,
        "never two captures at once"
    );
}
