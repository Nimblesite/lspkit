//! Regenerates `src/verify/wire_generated.rs` from `docs/models/verify.td` via
//! `scripts/typediagram/generate.mjs --only verify` before rustc runs.
//! Implements [LSP-VERIFY-WIRE].

use std::path::{Path, PathBuf};
use std::process::Command;

/// The generator entry point, relative to the workspace root.
const GENERATOR: &str = "scripts/typediagram/generate.mjs";

/// The generated wire model, relative to this crate's manifest directory.
const GENERATED: &str = "src/verify/wire_generated.rs";

/// Generator inputs that trigger rerun when modified.
const INPUTS: [&str; 6] = [
    "docs/models/verify.td",
    "docs/models/verify-methods.json",
    GENERATOR,
    "scripts/typediagram/rust-emit.mjs",
    "scripts/typediagram/ts-emit.mjs",
    "scripts/typediagram/td-docs.mjs",
];

fn main() -> Result<(), String> {
    let manifest = manifest_dir()?;
    let root = workspace_root(&manifest)?;
    if root.join(GENERATOR).is_file() {
        generate(&root)
    } else {
        packaged_model(&manifest)
    }
}

/// Workspace build: run the typeDiagram generator for the verify model.
fn generate(root: &Path) -> Result<(), String> {
    for input in INPUTS {
        println!("cargo:rerun-if-changed={}", root.join(input).display());
    }
    let status = Command::new("node")
        .args([root.join(GENERATOR).to_string_lossy().as_ref(), "--only", "verify"])
        .current_dir(root)
        .status()
        .map_err(|error| {
            format!(
                "typediagram-gen: cannot spawn node ({error}); install Node.js >= 20 and `npm i -g typediagram`"
            )
        })?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("typediagram-gen (--only verify) failed ({status})"))
    }
}

/// Packaged build: the published tarball MUST carry the generated model.
fn packaged_model(manifest: &Path) -> Result<(), String> {
    let model = manifest.join(GENERATED);
    println!("cargo:rerun-if-changed={}", model.display());
    if model.is_file() {
        Ok(())
    } else {
        Err(format!(
            "lspkit-server: no workspace generator at {GENERATOR} and no packaged {GENERATED}"
        ))
    }
}

/// Crate manifest directory set by Cargo.
fn manifest_dir() -> Result<PathBuf, String> {
    std::env::var_os("CARGO_MANIFEST_DIR")
        .map(PathBuf::from)
        .ok_or_else(|| "CARGO_MANIFEST_DIR must be set by cargo".to_owned())
}

/// Workspace root: two parents above this crate's manifest directory.
fn workspace_root(manifest: &Path) -> Result<PathBuf, String> {
    manifest
        .parent()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .ok_or_else(|| "lspkit-server must live two levels below the workspace root".to_owned())
}
