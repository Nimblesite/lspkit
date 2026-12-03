//! Two minimal runtimes, the way a language server writes its own adapter
//! ([PROF-ADAPTERS-EXTERNAL]): `scripted` samples and reads the heap directly,
//! `courier` hands every memory step to a debuggee script.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use lsp_profiler::memory::{MemoryAction, MemoryError, MemoryPayload};
use lsp_profiler::wire::{
    AllocationSite, CpuCapabilities, GcResult, HeapSnapshot, MemoryCapabilities, MemoryMode,
    ObjectList, ObjectSample, RefEdge, RefGraph, RefNode, StackFrame, ThreadSample, TraceFrame,
    TypeStat,
};
use lsp_profiler::{
    Classification, CpuBackend, FrameFilter, MemoryBackend, MemoryContext, ProcessCandidate,
    Runtime, SampleBatch, SamplerConfig, SamplerError, SamplerHandle, SamplerSink, TypeQuery,
};
use tokio::sync::oneshot;

/// The runtime version every claimed process reports.
pub const VERSION: &str = "1.2.3";
/// The function every active sample is busy in.
pub const HOT: &str = "busy::hot";
/// Where `HOT` lives.
pub const HOT_FILE: &str = "/src/busy.rs";
/// The line `HOT` burns on.
pub const HOT_LINE: i64 = 10;
/// A plumbing frame the frame filter hides.
pub const SCAFFOLD: &str = "runtime::scaffold";
/// The type that leaks a fixed amount per snapshot.
pub const LEAKY: &str = "cache::Leaky";
/// Bytes `LEAKY` grows per snapshot.
pub const GROWTH: i64 = 4 * 1024 * 1024;
/// The type that never grows.
pub const STABLE: &str = "config::Stable";
/// The marker a courier script's output ends with.
pub const MARKER: &str = "__DONE__";
/// Bytes a forced collection frees.
pub const FREED: i64 = 4096;
/// Time between two sampling ticks.
const TICK: Duration = Duration::from_millis(5);
/// How long a session waits for the producer's last batch.
const FINISH: Duration = Duration::from_secs(5);

/// The classification of every claimed process.
pub fn classified(index: usize) -> (usize, Classification) {
    let classification = Classification {
        runtime_version: Some(VERSION.to_owned()),
        executable: Some("busy".to_owned()),
        entry: Some("busy.rs".to_owned()),
        launcher: None,
        requires_elevation: false,
        unattachable_reason: None,
    };
    (index, classification)
}

/// Claim the candidates whose PID is in `claimed`.
fn claim(claimed: &[u32], candidates: &[ProcessCandidate]) -> Vec<(usize, Classification)> {
    candidates
        .iter()
        .enumerate()
        .filter(|(_, candidate)| claimed.contains(&candidate.pid))
        .map(|(index, _)| classified(index))
        .collect()
}

/// Hides [`SCAFFOLD`].
#[derive(Debug)]
pub struct HideScaffold;

impl FrameFilter for HideScaffold {
    fn is_scaffolding(&self, frame: &StackFrame) -> bool {
        frame.name == SCAFFOLD
    }
}

/// One frame of user code.
fn frame(name: &str, line: i64) -> StackFrame {
    StackFrame {
        name: name.to_owned(),
        file: Some(HOT_FILE.to_owned()),
        line: Some(line),
        module: Some("busy".to_owned()),
    }
}

/// One tick: a busy thread in [`HOT`] under the scaffold, and an idle thread.
fn tick() -> SampleBatch {
    let scaffold = StackFrame {
        name: SCAFFOLD.to_owned(),
        file: None,
        line: None,
        module: None,
    };
    let busy = ThreadSample {
        thread_id: 1,
        thread_name: Some("main".to_owned()),
        active: true,
        frames: vec![frame(HOT, HOT_LINE), frame("busy::main", 3), scaffold],
    };
    let idle = ThreadSample {
        thread_id: 2,
        thread_name: None,
        active: false,
        frames: vec![frame("busy::wait", 20)],
    };
    SampleBatch::new(vec![busy, idle])
}

/// Send ticks until the session stops or the duration runs out.
async fn produce(sink: SamplerSink, done: oneshot::Sender<()>, limit: Option<Duration>) {
    let started = Instant::now();
    let mut ticker = tokio::time::interval(TICK);
    while !sink.stop_requested() && limit.is_none_or(|limit| started.elapsed() < limit) {
        let _ = ticker.tick().await;
        if sink.sender.send(tick()).await.is_err() {
            break;
        }
    }
    let _requester_gone = done.send(()).is_err();
}

/// Samples a claimed process with synthetic stacks.
#[derive(Debug)]
struct ScriptedCpu {
    /// PIDs it may attach to.
    claimed: Vec<u32>,
}

#[async_trait]
impl CpuBackend for ScriptedCpu {
    fn capabilities(&self) -> CpuCapabilities {
        CpuCapabilities {
            live_progress: true,
            line_level: true,
            native_frames: false,
            cooperative: true,
        }
    }
    async fn attach(&self, config: &SamplerConfig) -> Result<SamplerHandle, SamplerError> {
        if !self.claimed.contains(&config.pid) {
            return Err(SamplerError::ProcessNotFound(config.pid));
        }
        let mut parts = SamplerHandle::channel(config.pid, VERSION.to_owned(), FINISH);
        let producer = tokio::spawn(produce(parts.sink, parts.done, config.duration));
        parts.handle.own_producer(&producer);
        Ok(parts.handle)
    }
    fn cooperative_script(
        &self,
        sample_file: &Path,
        rate: u64,
    ) -> Option<Result<String, SamplerError>> {
        Some(Ok(format!("sample({}, {rate})", sample_file.display())))
    }
}

/// A snapshot after `step` snapshots: [`LEAKY`] grows, [`STABLE`] does not.
pub fn heap(step: i64) -> HeapSnapshot {
    let leaky = site(LEAKY, GROWTH * step, 10 * step, Some(7));
    let stable = site(STABLE, 1000, 5, None);
    let current = leaky.size_bytes + stable.size_bytes;
    HeapSnapshot {
        snapshot_id: format!("snap-{step}"),
        current_bytes: current,
        peak_bytes: current,
        object_count: leaky.count + stable.count,
        gc_generations: vec![step, 0, 0],
        generation_sizes: None,
        sites: vec![leaky, stable],
    }
}

/// One allocation site of `type_name`, at `line` of [`HOT_FILE`] when known.
fn site(type_name: &str, size_bytes: i64, count: i64, line: Option<i64>) -> AllocationSite {
    let traceback = line
        .map(|line| TraceFrame {
            file: HOT_FILE.to_owned(),
            line,
        })
        .into_iter()
        .collect();
    AllocationSite {
        file: line.map(|_| HOT_FILE.to_owned()),
        line,
        type_name: Some(type_name.to_owned()),
        size_bytes,
        count,
        traceback,
    }
}

/// One retention-graph node.
fn node(id: &str, type_name: &str, depth: i64, root: bool) -> RefNode {
    RefNode {
        id: id.to_owned(),
        type_name: type_name.to_owned(),
        label: id.to_owned(),
        size_bytes: 64,
        retained_bytes: Some(GROWTH),
        depth,
        is_target: !root,
        is_root: root,
        root_kind: root.then(|| "static".to_owned()),
    }
}

/// Who keeps `query`'s type alive: one static cache.
fn graph(query: &TypeQuery) -> RefGraph {
    RefGraph {
        nodes: vec![
            node("obj-1", &query.type_name, 0, false),
            node("static CACHE", "Vec", 1, true),
        ],
        edges: vec![RefEdge {
            from: "static CACHE".to_owned(),
            to: "obj-1".to_owned(),
            label: Some("[0]".to_owned()),
        }],
        cycles: Vec::new(),
        truncated: query.limit < 2,
    }
}

/// `query`'s live objects, ranked under the per-type summary.
fn objects(query: &TypeQuery) -> ObjectList {
    let sample = ObjectSample {
        id: "obj-1".to_owned(),
        type_name: query.type_name.clone(),
        size_bytes: 1024,
        refcount: None,
        label: "obj-1".to_owned(),
    };
    let stat = TypeStat {
        type_name: query.type_name.clone(),
        count: 1,
        size_bytes: 1024,
    };
    ObjectList {
        type_name: query.type_name.clone(),
        total_count: 1,
        total_bytes: 1024,
        objects: vec![sample],
        type_summary: vec![stat],
    }
}

/// A collection that freed [`FREED`] bytes.
fn collection() -> GcResult {
    GcResult {
        collected: 3,
        uncollectable_count: 0,
        freed_bytes: FREED,
        uncollectable: Vec::new(),
    }
}

/// Reads the heap directly and counts snapshots per session.
#[derive(Debug, Default)]
struct DirectHeap {
    /// Snapshots taken per session.
    steps: Mutex<HashMap<String, i64>>,
}

impl DirectHeap {
    /// The next snapshot of `context`'s session.
    fn next(&self, context: &MemoryContext) -> HeapSnapshot {
        heap(advance(
            self.steps
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .entry(context.session_id.clone())
                .or_insert(0),
        ))
    }
}

/// Count one more step and return the new count.
const fn advance(step: &mut i64) -> i64 {
    *step += 1;
    *step
}

/// A direct answer.
pub const fn direct(payload: MemoryPayload) -> MemoryAction {
    MemoryAction::Payload(payload)
}

#[async_trait]
impl MemoryBackend for DirectHeap {
    fn capabilities(&self) -> MemoryCapabilities {
        MemoryCapabilities {
            mode: MemoryMode::Direct,
            allocation_sites: true,
            references: true,
            objects_by_type: true,
            gc_collect: true,
        }
    }
    async fn start(&self, context: &MemoryContext) -> Result<MemoryAction, MemoryError> {
        Ok(direct(MemoryPayload::Snapshot(self.next(context))))
    }
    async fn snapshot(&self, context: &MemoryContext) -> Result<MemoryAction, MemoryError> {
        Ok(direct(MemoryPayload::Snapshot(self.next(context))))
    }
    async fn diff(&self, context: &MemoryContext) -> Result<MemoryAction, MemoryError> {
        Ok(direct(MemoryPayload::Compare(self.next(context))))
    }
    async fn references(
        &self,
        _context: &MemoryContext,
        query: &TypeQuery,
    ) -> Result<MemoryAction, MemoryError> {
        Ok(direct(MemoryPayload::Refs(graph(query))))
    }
    async fn objects_by_type(
        &self,
        _context: &MemoryContext,
        query: &TypeQuery,
    ) -> Result<MemoryAction, MemoryError> {
        Ok(direct(MemoryPayload::Objects(objects(query))))
    }
    async fn gc_collect(&self, _context: &MemoryContext) -> Result<MemoryAction, MemoryError> {
        Ok(direct(MemoryPayload::Gc(collection())))
    }
    async fn stop(&self, context: &MemoryContext) -> Result<MemoryAction, MemoryError> {
        let _ = self
            .steps
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&context.session_id);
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

/// The runtime that samples and reads the heap itself.
#[derive(Debug)]
pub struct ScriptedRuntime {
    /// PIDs it recognises.
    claimed: Vec<u32>,
    /// CPU backend.
    cpu: ScriptedCpu,
    /// Memory backend.
    heap: DirectHeap,
}

impl ScriptedRuntime {
    /// A runtime claiming `claimed`.
    pub fn new(claimed: Vec<u32>) -> Self {
        Self {
            cpu: ScriptedCpu {
                claimed: claimed.clone(),
            },
            claimed,
            heap: DirectHeap::default(),
        }
    }
}

impl Runtime for ScriptedRuntime {
    fn id(&self) -> &'static str {
        "scripted"
    }
    fn display_name(&self) -> &'static str {
        "Scripted"
    }
    fn classify(&self, candidates: &[ProcessCandidate]) -> Vec<(usize, Classification)> {
        claim(&self.claimed, candidates)
    }
    fn frame_filter(&self) -> &dyn FrameFilter {
        &HideScaffold
    }
    fn cpu(&self) -> Option<&dyn CpuBackend> {
        Some(&self.cpu)
    }
    fn memory(&self) -> Option<&dyn MemoryBackend> {
        Some(&self.heap)
    }
    fn source_entries(&self) -> bool {
        true
    }
}

/// A courier script for one step.
fn evaluate(step: &str) -> MemoryAction {
    MemoryAction::Evaluate {
        script: format!("courier.{step}()"),
        output_marker: MARKER.to_owned(),
    }
}

/// Answers every memory step with a script, then parses what it printed.
#[derive(Debug)]
struct CourierHeap;

#[async_trait]
impl MemoryBackend for CourierHeap {
    fn capabilities(&self) -> MemoryCapabilities {
        MemoryCapabilities {
            mode: MemoryMode::Courier,
            allocation_sites: true,
            references: false,
            objects_by_type: false,
            gc_collect: false,
        }
    }
    async fn start(&self, _context: &MemoryContext) -> Result<MemoryAction, MemoryError> {
        Ok(evaluate("start"))
    }
    async fn snapshot(&self, _context: &MemoryContext) -> Result<MemoryAction, MemoryError> {
        Ok(evaluate("snapshot"))
    }
    async fn diff(&self, _context: &MemoryContext) -> Result<MemoryAction, MemoryError> {
        Ok(evaluate("diff"))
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
        Err(MemoryError::Unsupported("objectsByType".to_owned()))
    }
    async fn gc_collect(&self, _context: &MemoryContext) -> Result<MemoryAction, MemoryError> {
        Err(MemoryError::Unsupported("gcCollect".to_owned()))
    }
    async fn stop(&self, _context: &MemoryContext) -> Result<MemoryAction, MemoryError> {
        Ok(direct(MemoryPayload::Ack))
    }
    async fn parse(
        &self,
        _context: &MemoryContext,
        output: &str,
    ) -> Result<MemoryPayload, MemoryError> {
        let body = output
            .strip_suffix(MARKER)
            .ok_or_else(|| MemoryError::Payload(format!("no {MARKER} in {output}")))?;
        match body.split_once(':') {
            Some(("snapshot", step)) => step
                .parse()
                .map(|step| MemoryPayload::Snapshot(heap(step)))
                .map_err(|e| MemoryError::Payload(e.to_string())),
            Some(("compare", step)) => step
                .parse()
                .map(|step| MemoryPayload::Compare(heap(step)))
                .map_err(|e| MemoryError::Payload(e.to_string())),
            _ if body == "ack" => Ok(MemoryPayload::Ack),
            _ => Err(MemoryError::Payload(format!("unrecognised output {body}"))),
        }
    }
}

/// The runtime whose heap is read by a debuggee courier, with no CPU backend.
#[derive(Debug)]
pub struct CourierRuntime {
    /// PIDs it recognises.
    claimed: Vec<u32>,
}

impl CourierRuntime {
    /// A runtime claiming `claimed`.
    pub const fn new(claimed: Vec<u32>) -> Self {
        Self { claimed }
    }
}

impl Runtime for CourierRuntime {
    fn id(&self) -> &'static str {
        "courier"
    }
    fn display_name(&self) -> &'static str {
        "Courier"
    }
    fn classify(&self, candidates: &[ProcessCandidate]) -> Vec<(usize, Classification)> {
        claim(&self.claimed, candidates)
    }
    fn frame_filter(&self) -> &dyn FrameFilter {
        &HideScaffold
    }
    fn cpu(&self) -> Option<&dyn CpuBackend> {
        None
    }
    fn memory(&self) -> Option<&dyn MemoryBackend> {
        Some(&CourierHeap)
    }
}
