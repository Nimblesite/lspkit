//! The memory half of the JSON-RPC surface. Implements [PROF-MEMORY-START],
//! [PROF-MEMORY-STEP], [PROF-MEMORY-INGEST] and [PROF-MEMORY-STOP].
//!
//! Every step but `stop` runs under its session's admission, so `stop` can end
//! the steps in flight before it releases the session.

use std::sync::Arc;

use super::{ProfilerService, pid_of};
use crate::error::ProfilerError;
use crate::memory::{MemoryAction, MemoryError};
use crate::runtime::{MemoryBackend, MemoryContext, Runtime, TypeQuery};
use crate::wire::{
    MemoryIngestParams, MemoryResult, MemorySessionParams, MemoryStartParams, MemoryStartResult,
    MemoryStep, MemoryTypeParams, methods,
};
use tracing::warn;

/// Default retention-graph node budget.
const DEFAULT_GRAPH_LIMIT: u32 = 200;
/// Default retention-graph depth.
const DEFAULT_GRAPH_DEPTH: u32 = 6;

impl ProfilerService {
    /// Begin memory tracking. Implements [PROF-MEMORY-START].
    ///
    /// # Errors
    ///
    /// Returns an error when no runtime with memory support recognises the process.
    pub async fn memory_start(
        &self,
        request: MemoryStartParams,
    ) -> Result<MemoryStartResult, ProfilerError> {
        let pid = pid_of(request.pid)?;
        // Refuse a PID no runtime recognises before any session exists, so a
        // refused start never leaves a session for a process that is not there.
        let _owner = self.recognise(pid).await?;
        let runtime = self.memory_runtime(request.runtime.as_deref(), pid).await?;
        let backend = memory_backend(runtime.as_ref())?;
        self.enforce_session_cap().await?;
        let context = self
            .open_session(&runtime, pid, request.traceback_depth)
            .await;
        let answer = self.start_step(backend, &context).await;
        if answer.is_err() {
            self.abandon(backend, &context).await;
        }
        answer.map(|step| start_result(&runtime, backend, &context, step))
    }

    /// Open the session this start will run its first step on.
    async fn open_session(
        &self,
        runtime: &Arc<dyn Runtime>,
        pid: u32,
        traceback_depth: Option<i64>,
    ) -> MemoryContext {
        let depth = traceback_depth.and_then(|d| u32::try_from(d).ok());
        self.inner
            .memory
            .open(Arc::clone(runtime), pid, depth)
            .await
    }

    /// Run the backend's first step on a just-opened session.
    async fn start_step(
        &self,
        backend: &dyn MemoryBackend,
        context: &MemoryContext,
    ) -> Result<MemoryStep, ProfilerError> {
        // A start may capture a baseline: one capture per process ([PROF-MEMORY-ONE-CAPTURE]).
        let _turn = self.inner.memory.capture(context.pid).await;
        let action = backend.start(context).await?;
        self.to_step(&context.session_id, action).await
    }

    /// Release a session whose start failed, the way `memory/stop` does: the
    /// backend may hold state from the failed start, and the client never
    /// received the id, so nothing else can stop it.
    async fn abandon(&self, backend: &dyn MemoryBackend, context: &MemoryContext) {
        if let Err(error) = backend.stop(context).await {
            warn!(
                session_id = %context.session_id,
                %error,
                "cannot stop a memory session whose start failed"
            );
        }
        self.inner.memory.close(&context.session_id).await;
    }

    /// Dispatch a parameter-free memory operation and normalize its next step.
    pub(super) async fn memory_step(
        &self,
        method: &str,
        request: MemorySessionParams,
    ) -> Result<MemoryStep, ProfilerError> {
        if method == methods::MEMORY_STOP {
            return self.memory_stop(&request.memory_session_id).await;
        }
        let (context, runtime, pass) = self.inner.memory.enter(&request.memory_session_id).await?;
        let backend = memory_backend(runtime.as_ref())?;
        pass.run(async {
            let _turn = self.inner.memory.capture(context.pid).await;
            let action = parameterless_step(backend, method, &context).await?;
            self.to_step(&context.session_id, action).await
        })
        .await
    }

    /// End every step in flight, then release the session. Implements
    /// [PROF-MEMORY-STOP].
    async fn memory_stop(&self, session_id: &str) -> Result<MemoryStep, ProfilerError> {
        self.inner.memory.stop_steps(session_id).await;
        let (context, runtime) = self.inner.memory.lookup(session_id).await?;
        let backend = memory_backend(runtime.as_ref())?;
        let step = self
            .to_step(session_id, backend.stop(&context).await?)
            .await?;
        if matches!(step, MemoryStep::Completed { .. }) {
            self.inner.memory.close(session_id).await;
            self.clear_diagnostics(session_id).await;
        }
        Ok(step)
    }

    /// Run a bounded type query for references or live-object inspection.
    pub(super) async fn memory_type_step(
        &self,
        method: &str,
        request: MemoryTypeParams,
    ) -> Result<MemoryStep, ProfilerError> {
        let (context, runtime, pass) = self.inner.memory.enter(&request.memory_session_id).await?;
        let backend = memory_backend(runtime.as_ref())?;
        let query = type_query(request);
        pass.run(async {
            let _turn = self.inner.memory.capture(context.pid).await;
            let action = if method == methods::MEMORY_REFERENCES {
                backend.references(&context, &query).await?
            } else {
                backend.objects_by_type(&context, &query).await?
            };
            self.to_step(&context.session_id, action).await
        })
        .await
    }

    /// Score courier output. Implements [PROF-MEMORY-INGEST].
    ///
    /// # Errors
    ///
    /// Returns an error for an unknown session or unrecognised output.
    pub async fn memory_ingest(
        &self,
        request: MemoryIngestParams,
    ) -> Result<MemoryResult, ProfilerError> {
        let result = self
            .inner
            .memory
            .ingest(&request.memory_session_id, &request.output)
            .await?;
        self.record_memory_annotations(&result);
        self.record_diagnostics(&result.memory_session_id, &result.diagnostics)
            .await;
        Ok(result)
    }

    /// Convert runtime instructions into evaluation or a scored completed result.
    async fn to_step(
        &self,
        session_id: &str,
        action: MemoryAction,
    ) -> Result<MemoryStep, ProfilerError> {
        Ok(match action {
            MemoryAction::Evaluate {
                script,
                output_marker,
            } => MemoryStep::Evaluate {
                script,
                output_marker,
            },
            MemoryAction::Payload(payload) => {
                let result = self.inner.memory.apply(session_id, payload).await?;
                self.record_memory_annotations(&result);
                self.record_diagnostics(&result.memory_session_id, &result.diagnostics)
                    .await;
                MemoryStep::Completed { result }
            }
        })
    }

    /// Select a runtime with memory support using the standard resolution order.
    async fn memory_runtime(
        &self,
        id: Option<&str>,
        pid: u32,
    ) -> Result<Arc<dyn Runtime>, ProfilerError> {
        self.pick(id, pid, |r| r.memory().is_some()).await
    }
}

/// Run the parameter-free step `method` on `backend`.
async fn parameterless_step(
    backend: &dyn MemoryBackend,
    method: &str,
    context: &MemoryContext,
) -> Result<MemoryAction, ProfilerError> {
    Ok(match method {
        methods::MEMORY_SNAPSHOT => backend.snapshot(context).await?,
        methods::MEMORY_DIFF => backend.diff(context).await?,
        methods::MEMORY_GC_COLLECT => backend.gc_collect(context).await?,
        other => {
            return Err(ProfilerError::InvalidParams(format!(
                "unknown method {other}"
            )));
        }
    })
}

/// The type query a references or objects request asks for, with the default budgets.
fn type_query(request: MemoryTypeParams) -> TypeQuery {
    TypeQuery {
        type_name: request.type_name,
        limit: request
            .limit
            .and_then(|l| u32::try_from(l).ok())
            .unwrap_or(DEFAULT_GRAPH_LIMIT),
        max_depth: request
            .max_depth
            .and_then(|d| u32::try_from(d).ok())
            .unwrap_or(DEFAULT_GRAPH_DEPTH),
    }
}

/// Require memory support after runtime selection, with a classified error.
fn memory_backend(runtime: &dyn Runtime) -> Result<&dyn MemoryBackend, ProfilerError> {
    runtime.memory().ok_or_else(|| {
        MemoryError::Unsupported(format!("memory profiling of {}", runtime.display_name())).into()
    })
}

/// The wire answer to a start whose first step produced `step`.
fn start_result(
    runtime: &Arc<dyn Runtime>,
    backend: &dyn MemoryBackend,
    context: &MemoryContext,
    step: MemoryStep,
) -> MemoryStartResult {
    MemoryStartResult {
        memory_session_id: context.session_id.clone(),
        runtime: runtime.id().to_owned(),
        mode: backend.capabilities().mode,
        step,
    }
}
