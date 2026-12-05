//! E2E tests for `lspProfiler/openArtifact` via `window/showDocument`
//! ([PROF-EXPORT], [PROF-PATHS]).

use lsp_profiler::wire::{error_codes, methods};
use serde_json::json;

use crate::support::{at, call, refused, service};

#[tokio::test(flavor = "multi_thread")]
async fn open_artifact_infers_external_flag_and_forwards_file_uri() {
    let out = tempfile::tempdir().expect("temp dir");
    let (svc, recorder) = service(&[], out.path());

    let svg = out.path().join("lsp-profiler-1.flamegraph.svg");
    let cpu = out.path().join("lsp-profiler-1.cpuprofile");
    let heap = out.path().join("lsp-profiler-1.heapprofile");
    let speed = out.path().join("lsp-profiler-1.speedscope.json");

    for (path, expected_external) in [(&svg, true), (&speed, true), (&cpu, false), (&heap, false)] {
        let res = call(&svc, methods::OPEN_ARTIFACT, json!({ "path": path })).await;
        assert_eq!(at(&res, "/opened"), true, "{res}");
        let uri = at(&res, "/uri").as_str().unwrap_or_default().to_owned();
        assert!(uri.starts_with("file://"), "{res}");
        assert_eq!(
            recorder.shown_documents().last(),
            Some(&(uri, expected_external))
        );
    }

    let forced = call(
        &svc,
        methods::OPEN_ARTIFACT,
        json!({ "path": cpu, "external": true }),
    )
    .await;
    let forced_uri = at(&forced, "/uri").as_str().unwrap_or_default().to_owned();
    assert_eq!(recorder.shown_documents().last(), Some(&(forced_uri, true)));

    let (code, _) = refused(
        &svc,
        methods::OPEN_ARTIFACT,
        json!({ "path": "relative/a.svg" }),
    )
    .await;
    assert_eq!(code, error_codes::INVALID_PARAMS);
}
