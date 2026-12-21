//! A host backend may spell the verified path its own way; the service still stores the
//! result under the document it ran for. Tests [LSP-VERIFY-FRESHNESS], [LSP-VERIFY-BOUNDARY].

use std::path::Path;
use std::sync::Arc;

use async_trait::async_trait;
use lspkit_server::verify::adapters::current_file_report;
use lspkit_server::verify::wire::{
    Freshness, Verdict, VerificationFileReport, VerifierCapabilities, VerifierInfo,
    VerifyFileParams,
};
use lspkit_server::verify::{
    NoopEvents, VerificationService, VerifierBackend, VerifyContext, VerifyError,
};

/// A bridge that reports every file under a different spelling of its path.
#[derive(Debug)]
struct RespellingBridge;

#[async_trait]
impl VerifierBackend for RespellingBridge {
    fn id(&self) -> &'static str {
        "bridge"
    }

    async fn info(&self, _ctx: &VerifyContext) -> VerifierInfo {
        VerifierInfo {
            id: "bridge".to_owned(),
            display_name: "Bridge".to_owned(),
            summary: String::new(),
            extensions: vec![".bridge".to_owned()],
            manifest_files: Vec::new(),
            available: true,
            version: None,
            install_hint: String::new(),
            homepage: String::new(),
            enabled: true,
            capabilities: VerifierCapabilities {
                batch_check: true,
                counterexamples: false,
                code_generation: false,
                code_bridge: true,
                axiom_audit: false,
            },
        }
    }

    fn handles_file(&self, file_path: &Path) -> bool {
        file_path.extension().is_some_and(|ext| ext == "bridge")
    }

    async fn verify_file(
        &self,
        _ctx: &VerifyContext,
        params: &VerifyFileParams,
    ) -> Result<VerificationFileReport, VerifyError> {
        let respelled = format!("{}/./", params.file_path);
        Ok(current_file_report(
            &respelled,
            "bridge",
            Verdict::Proved,
            1,
            Vec::new(),
            Vec::new(),
        ))
    }
}

#[tokio::test]
async fn results_are_stored_under_the_documents_own_key() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let file = tmp.path().join("Ledger.bridge");
    std::fs::write(&file, "law").expect("write");
    // A host registers its bridge after building the service. [LSP-VERIFY-BOUNDARY]
    let svc = VerificationService::new(Vec::new(), Arc::new(NoopEvents));
    svc.register_backend(Arc::new(RespellingBridge));
    let params = VerifyFileParams {
        file_path: file.to_string_lossy().into_owned(),
        verifier_id: None,
        content: None,
        fuel: None,
        timeout_secs: None,
        generate_tests: None,
    };
    let _ = svc.on_document_changed(&file);
    let first = svc.verify_file(&params).await.expect("first run");
    assert_eq!(first.freshness, Freshness::Current);
    let second = svc.verify_file(&params).await.expect("second run");
    assert_eq!(second.freshness, Freshness::Current, "never stuck Running");
    let stored = svc
        .file_report(&file)
        .expect("stored under the document's key");
    assert_eq!(stored.freshness, Freshness::Current);
    assert_eq!(svc.tracked_document_count(), 1, "one document, one entry");
    let files = svc.workspace_report().files;
    assert_eq!(files.len(), 1);
    assert_eq!(
        files.first().map(|f| f.verdict.clone()),
        Some(Verdict::Proved)
    );
}
