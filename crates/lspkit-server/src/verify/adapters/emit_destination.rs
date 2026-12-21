//! Where `generateTests` may write: inside the workspace, in a trusted workspace, and
//! never over a file the verifier did not generate. Implements [LSP-VERIFY-EMIT-CONFINEMENT].

use std::path::{Path, PathBuf};

use crate::verify::backend::VerifyContext;
use crate::verify::error::VerifyError;
use crate::verify::paths;

/// Resolve and vet the file `generateTests` writes for `src`.
///
/// `override_out` (resolved against the workspace root) wins over `<stem><suffix>` beside
/// `src`. An existing destination must contain `marker`, the verifier's own
/// generated-file signature.
///
/// # Errors
/// [`VerifyError::UntrustedWorkspace`] in an untrusted workspace; [`VerifyError::InvalidParams`]
/// when the destination's folder is missing, lies outside the workspace (or, without one,
/// outside `src`'s folder), or would overwrite a file the verifier did not generate.
pub fn emit_destination(
    src: &Path,
    override_out: Option<&str>,
    suffix: &str,
    marker: &str,
    ctx: &VerifyContext,
) -> Result<PathBuf, VerifyError> {
    if !ctx.config.trusted_workspace {
        return Err(VerifyError::UntrustedWorkspace(
            "writing generated tests".to_owned(),
        ));
    }
    let dest = canonical_destination(&requested_destination(src, override_out, suffix, ctx))?;
    // Canonical, so an empty or missing root never contains everything.
    let root = ctx
        .workspace_root
        .as_deref()
        .or_else(|| src.parent())
        .and_then(|root| lspkit::path::canonical(root).ok());
    if !root
        .as_deref()
        .is_some_and(|root| lspkit::path::is_within(&dest, root))
    {
        return Err(VerifyError::InvalidParams(format!(
            "generated tests must stay inside the workspace; refusing {}",
            dest.display()
        )));
    }
    refuse_hand_written(&dest, marker)?;
    Ok(dest)
}

/// The destination as requested, before any checks.
fn requested_destination(
    src: &Path,
    override_out: Option<&str>,
    suffix: &str,
    ctx: &VerifyContext,
) -> PathBuf {
    if let Some(raw) = override_out.map(str::trim).filter(|raw| !raw.is_empty()) {
        return paths::resolve_normalized(Path::new(raw), ctx.workspace_root.as_deref());
    }
    let stem = paths::file_stem(src).unwrap_or_else(|| "muro_generated".to_owned());
    src.parent()
        .unwrap_or_else(|| Path::new("."))
        .join(format!("{stem}{suffix}"))
}

/// Resolve `..` and links through the existing parent folder; the file may not exist yet.
fn canonical_destination(dest: &Path) -> Result<PathBuf, VerifyError> {
    let parent = dest
        .parent()
        .and_then(|dir| lspkit::path::canonical(dir).ok());
    match (parent, dest.file_name()) {
        (Some(dir), Some(name)) => Ok(dir.join(name)),
        _ => Err(VerifyError::InvalidParams(format!(
            "the folder for generated tests {} does not exist",
            dest.display()
        ))),
    }
}

/// An existing file is replaced only when it carries the verifier's generated marker.
fn refuse_hand_written(dest: &Path, marker: &str) -> Result<(), VerifyError> {
    if !dest.exists() || std::fs::read_to_string(dest).is_ok_and(|text| text.contains(marker)) {
        return Ok(());
    }
    Err(VerifyError::InvalidParams(format!(
        "refusing to overwrite {}: it was not generated (no {marker})",
        dest.display()
    )))
}
