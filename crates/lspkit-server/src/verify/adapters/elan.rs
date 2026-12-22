//! Which `lean` runs a check: the configured binary, the file's `lean-toolchain`, or the
//! newest installed elan toolchain. Implements [LSP-VERIFY-ADAPTER-LEAN].

use std::path::{Path, PathBuf};

/// Resolve `(binary_path, optional ELAN_TOOLCHAIN)` so invoking `lean` outside a
/// `lean-toolchain` directory works even when no global `elan default` is set. A
/// configured binary is always used as given.
#[must_use]
pub fn resolve_lean_invocation(
    bin: PathBuf,
    target: &Path,
    workspace_root: Option<&Path>,
    configured: bool,
) -> (PathBuf, Option<String>) {
    if configured || std::env::var_os("ELAN_TOOLCHAIN").is_some() {
        return (bin, None);
    }
    if let Some(tc) =
        read_toolchain_ancestor(target).or_else(|| workspace_root.and_then(read_toolchain_ancestor))
    {
        return (bin, Some(tc));
    }
    match latest_installed_elan_lean_binary() {
        Some(direct) => (direct, None),
        None => (bin, None),
    }
}

/// How to check one Lean file.
#[derive(Debug, PartialEq, Eq)]
pub struct LeanCommand {
    /// `lean`, or `lake` for a file in a Lake project.
    pub program: PathBuf,
    /// Its arguments.
    pub args: Vec<String>,
    /// The folder it runs in.
    pub cwd: Option<PathBuf>,
}

/// The command that checks `text_file`, which holds the text of `target`, with `lean`. A
/// file in a Lake project may import the project's modules, which only the `lake` beside
/// `lean` finds and builds.
#[must_use]
pub fn lean_command(lean: PathBuf, target: &Path, text_file: &str) -> LeanCommand {
    let json = "--json".to_owned();
    let folder = target.parent().map(Path::to_path_buf);
    let project = folder.as_deref().and_then(lake_project);
    let lake = lean.with_file_name(if cfg!(windows) { "lake.exe" } else { "lake" });
    match project.filter(|_| lake.is_file()) {
        Some(project) => LeanCommand {
            program: lake,
            args: ["--quiet", "lean", text_file, "--", &json]
                .map(str::to_owned)
                .into(),
            cwd: Some(project),
        },
        None => LeanCommand {
            program: lean,
            args: vec![json, text_file.to_owned()],
            cwd: folder,
        },
    }
}

/// The nearest folder at or above `folder` that a `lakefile` makes a Lake project.
fn lake_project(folder: &Path) -> Option<PathBuf> {
    ["lakefile.toml", "lakefile.lean"]
        .iter()
        .filter_map(|name| lspkit::path::find_ancestor(folder, name))
        .filter_map(|marker| marker.parent().map(Path::to_path_buf))
        .max_by_key(|project| project.components().count())
}

/// Read a `lean-toolchain` file in `start` or any ancestor directory.
fn read_toolchain_ancestor(start: &Path) -> Option<String> {
    let dir = if start.is_dir() {
        start
    } else {
        start.parent()?
    };
    let tc_file = lspkit::path::find_ancestor(dir, "lean-toolchain")?;
    let raw = std::fs::read_to_string(tc_file).ok()?;
    let trimmed = raw.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

/// Locate the direct `lean` executable inside the newest installed `~/.elan/toolchains/*`.
fn latest_installed_elan_lean_binary() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?;
    let dir = PathBuf::from(home).join(".elan").join("toolchains");
    let exe_name = if cfg!(windows) { "lean.exe" } else { "lean" };
    let names: Vec<String> = std::fs::read_dir(&dir)
        .ok()?
        .flatten()
        .filter(|entry| entry.path().join("bin").join(exe_name).is_file())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    let newest = newest_toolchain(names.iter().map(String::as_str))?;
    Some(dir.join(newest).join("bin").join(exe_name))
}

/// The newest toolchain directory name: stable releases (`…---v4.19.0`) beat nightlies,
/// and versions compare numerically, so `v4.19.0` beats `v4.9.0`.
#[must_use]
pub fn newest_toolchain<'a>(names: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    names.max_by_key(|name| toolchain_rank(name))
}

/// `(is a stable release, numeric version components)` of an elan toolchain name.
fn toolchain_rank(name: &str) -> (bool, Vec<u64>) {
    let version = name.rsplit("---").next().unwrap_or(name);
    let numbers = version
        .split(|c: char| !c.is_ascii_digit())
        .filter_map(|part| part.parse().ok())
        .collect();
    (version.starts_with('v'), numbers)
}
