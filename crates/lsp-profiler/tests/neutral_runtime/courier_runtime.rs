//! Courier-mode test runtime for the neutral profiler suite.

use async_trait::async_trait;
use lsp_profiler::memory::{MemoryAction, MemoryError, MemoryPayload};
use lsp_profiler::wire::{MemoryCapabilities, MemoryMode};
use lsp_profiler::{
    Classification, CpuBackend, FrameFilter, MemoryBackend, MemoryContext, ProcessCandidate,
    Runtime, TypeQuery,
};

use super::{HideScaffold, MARKER, claim, direct, heap};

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
