//! Host-boundary tests for [`DiagnosticMerger`] ([PROF-HOST-DIAGNOSTICS], [MEM-LIFETIME]).

use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use lspkit::Generation;
use lspkit::vfs::DocumentUri;
use lspkit_server::diagnostics::{
    Diagnostic, DiagnosticMerger, DiagnosticsBatch, DiagnosticsBus, DiagnosticsSink, Severity,
};

#[derive(Default)]
struct RecordingSink(Mutex<Vec<DiagnosticsBatch>>);

impl RecordingSink {
    fn batches(&self) -> Vec<DiagnosticsBatch> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

#[async_trait]
impl DiagnosticsSink for RecordingSink {
    async fn publish(&self, batch: DiagnosticsBatch) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(batch);
    }
}

fn diag(source: &str, message: &str, line: u32) -> Diagnostic {
    Diagnostic::new(Severity::Hint, message, (line, 0, line, 1)).with_source(source)
}

#[tokio::test]
async fn merger_combines_analysis_and_profiler_sources_without_clobbering() {
    let merger = DiagnosticMerger::new();
    let bus = DiagnosticsBus::new();
    let sink = Arc::new(RecordingSink::default());
    let _reg = bus.attach_owned(Arc::<RecordingSink>::clone(&sink));

    let shared = DocumentUri::new("file:///src/app.cs");
    let prof_only = DocumentUri::new("file:///src/hot.cs");

    merger
        .publish_merged(
            &bus,
            "analysis",
            shared.clone(),
            Generation::new(1),
            vec![diag("analysis", "unused variable", 3)],
        )
        .await;
    merger
        .publish_merged(
            &bus,
            "profiler",
            shared.clone(),
            Generation::new(1),
            vec![diag("profiler", "Hot line: 42% CPU", 10)],
        )
        .await;
    merger
        .publish_merged(
            &bus,
            "profiler",
            prof_only.clone(),
            Generation::new(1),
            vec![diag("profiler", "Hot line: 12% CPU", 2)],
        )
        .await;

    let merged_shared = merger.merged(&shared);
    assert_eq!(merged_shared.len(), 2);
    assert_eq!(
        merged_shared
            .iter()
            .map(|d| d.message.as_str())
            .collect::<Vec<_>>(),
        vec!["unused variable", "Hot line: 42% CPU"]
    );
    assert_eq!(merger.tracked_uris(), 2);

    let cleared = merger.clear_source("profiler");
    assert_eq!(cleared.len(), 2);
    assert_eq!(
        merger.merged(&shared).len(),
        1,
        "clearing profiler keeps analysis diagnostics intact"
    );
    assert!(
        merger.merged(&prof_only).is_empty(),
        "profiler-only URI becomes empty and is evicted"
    );
    assert_eq!(merger.tracked_uris(), 1);
    assert!(format!("{merger:?}").contains("tracked_uris: 1"));
    assert!(merger.update("analysis", &shared, vec![]).is_empty());
    assert_eq!(merger.tracked_uris(), 0);

    merger.forget_uri(&shared);
    assert_eq!(merger.tracked_uris(), 0);
    assert_eq!(sink.batches().len(), 3);
}
