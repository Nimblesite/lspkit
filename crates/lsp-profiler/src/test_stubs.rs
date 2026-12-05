//! Shared test doubles for crate-internal lifetime regression tests.

use std::sync::Arc;

use async_trait::async_trait;
use serde_json::Value;

use crate::memory::{MemoryAction, MemoryPayload};
use crate::runtime::{
    Classification, CpuBackend, FrameFilter, KeepAllFrames, MemoryBackend, ProcessCandidate,
    Runtime,
};
use crate::service::{ProfilerConfig, ProfilerEvents};
use crate::wire::{MemoryCapabilities, MemoryMode};

/// Events sink that discards every notification.
#[derive(Debug)]
pub(crate) struct Discard;

#[async_trait]
impl ProfilerEvents for Discard {
    async fn notify(&self, _method: &'static str, _params: Value) {}
}

/// Minimal [`MemoryCapabilities`] for direct-mode stub backends.
pub(crate) fn direct_caps() -> MemoryCapabilities {
    MemoryCapabilities {
        mode: MemoryMode::Direct,
        allocation_sites: false,
        references: false,
        objects_by_type: false,
        gc_collect: false,
    }
}

/// The acknowledgement action returned by stub memory steps.
pub(crate) const fn ack() -> MemoryAction {
    MemoryAction::Payload(MemoryPayload::Ack)
}

/// A [`ProfilerConfig`] pointing at a named subdirectory under the temp dir.
pub(crate) fn temp_config(name: &str) -> ProfilerConfig {
    ProfilerConfig {
        output_dir: std::env::temp_dir().join(name),
        ..ProfilerConfig::default()
    }
}

/// Reusable test [`Runtime`] wiring optional CPU and memory backends.
#[derive(Debug)]
pub(crate) struct StubRuntime {
    /// Runtime ID and display name.
    id: &'static str,
    /// Optional single PID claimed by [`Runtime::classify`].
    claimed_pid: Option<u32>,
    /// Optional CPU backend.
    cpu: Option<Arc<dyn CpuBackend>>,
    /// Optional memory backend.
    memory: Option<Arc<dyn MemoryBackend>>,
}

impl StubRuntime {
    /// A runtime with no backends.
    pub(crate) fn bare(id: &'static str) -> Self {
        Self {
            id,
            claimed_pid: None,
            cpu: None,
            memory: None,
        }
    }

    /// A runtime exposing only a CPU backend.
    pub(crate) fn with_cpu(id: &'static str, cpu: Arc<dyn CpuBackend>) -> Self {
        Self {
            id,
            claimed_pid: None,
            cpu: Some(cpu),
            memory: None,
        }
    }

    /// A runtime exposing only a memory backend, optionally claiming one PID.
    pub(crate) fn with_memory(
        id: &'static str,
        claimed_pid: Option<u32>,
        memory: Arc<dyn MemoryBackend>,
    ) -> Self {
        Self {
            id,
            claimed_pid,
            cpu: None,
            memory: Some(memory),
        }
    }
}

impl Runtime for StubRuntime {
    fn id(&self) -> &'static str {
        self.id
    }
    fn display_name(&self) -> &'static str {
        self.id
    }
    fn classify(&self, candidates: &[ProcessCandidate]) -> Vec<(usize, Classification)> {
        self.claimed_pid
            .and_then(|pid| candidates.iter().position(|c| c.pid == pid))
            .map(|index| (index, Classification::default()))
            .into_iter()
            .collect()
    }
    fn frame_filter(&self) -> &dyn FrameFilter {
        &KeepAllFrames
    }
    fn cpu(&self) -> Option<&dyn CpuBackend> {
        self.cpu.as_deref()
    }
    fn memory(&self) -> Option<&dyn MemoryBackend> {
        self.memory.as_deref()
    }
}
