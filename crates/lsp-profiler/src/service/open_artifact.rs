//! Opening exported profiler artifacts via `window/showDocument`.
//! Implements [PROF-EXPORT] and [PROF-PATHS].

use std::path::Path;

use super::ProfilerService;
use crate::error::ProfilerError;
use crate::wire::{OpenArtifactParams, OpenArtifactResult};

impl ProfilerService {
    /// Ask the host to open an exported artifact through `window/showDocument`
    /// ([PROF-EXPORT]).
    ///
    /// # Errors
    ///
    /// Returns [`ProfilerError::InvalidParams`] if `path` cannot be represented
    /// as a `file://` URI, or [`ProfilerError::Other`] if the host rejects the
    /// request.
    pub async fn open_artifact(
        &self,
        request: OpenArtifactParams,
    ) -> Result<OpenArtifactResult, ProfilerError> {
        let path = Path::new(&request.path);
        let uri = lspkit::path::path_to_uri(path)
            .map_err(|err| ProfilerError::InvalidParams(err.to_string()))?;
        let external = request.external.unwrap_or_else(|| opens_externally(path));
        let opened = self
            .inner
            .events
            .show_document(&uri, external)
            .await
            .map_err(ProfilerError::Other)?;
        Ok(OpenArtifactResult { uri, opened })
    }
}

/// Browser-viewed artifacts open externally (`external: true`); editor-native
/// profiles (`.cpuprofile`, `.heapprofile`) open as file URIs ([PROF-EXPORT]).
fn opens_externally(path: &Path) -> bool {
    let ext_matches = path.extension().is_some_and(|ext| {
        ext.eq_ignore_ascii_case("svg")
            || ext.eq_ignore_ascii_case("html")
            || ext.eq_ignore_ascii_case("htm")
    });
    ext_matches
        || path
            .file_name()
            .and_then(std::ffi::OsStr::to_str)
            .is_some_and(|name| name.to_ascii_lowercase().ends_with(".speedscope.json"))
}
