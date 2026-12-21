//! Centralized path helpers wrapping `lspkit::path`.
//! Implements [LSP-VERIFY-PATHS].

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Directory names skipped during workspace proof-file scans.
const SKIP_DIRS: [&str; 10] = [
    ".git",
    "node_modules",
    "target",
    "bin",
    "obj",
    ".lake",
    ".vscode-test",
    "dist",
    "out",
    ".deslop",
];

/// Maximum directory recursion depth when scanning a workspace for proof files.
const MAX_SCAN_DEPTH: usize = 8;

/// Maximum files returned by one workspace scan to bound memory and latency.
const MAX_SCAN_FILES: usize = 2000;

/// Normalize a path via `lspkit::path::normalize_path` into a UTF-8 string.
#[must_use]
pub fn normalize_string(path: &Path) -> String {
    lspkit::path::normalize_path(path)
        .to_string_lossy()
        .into_owned()
}

/// Normalize a path relative to an optional workspace root.
#[must_use]
pub fn resolve_normalized(raw: &Path, base: Option<&Path>) -> PathBuf {
    let resolved = lspkit::path::resolve_against(raw, base);
    lspkit::path::normalize_path(&resolved)
}

/// Lowercased file extension including a leading dot (e.g. `.muro`, `.lean`).
#[must_use]
pub fn dotted_extension_lower(path: &Path) -> Option<String> {
    let ext = path.extension()?.to_str()?;
    Some(format!(".{}", ext.to_ascii_lowercase()))
}

/// Lowercased file name (e.g. `leantesting.json`).
#[must_use]
pub fn file_name_lower(path: &Path) -> Option<String> {
    Some(path.file_name()?.to_str()?.to_ascii_lowercase())
}

/// File stem as owned UTF-8 text.
#[must_use]
pub fn file_stem(path: &Path) -> Option<String> {
    Some(path.file_stem()?.to_str()?.to_owned())
}

/// Locate an executable on `PATH` or in `extra_dirs` (handling `.exe`/`.cmd` on Windows).
#[must_use]
pub fn find_command(binary: &str, extra_dirs: &[PathBuf]) -> Option<PathBuf> {
    let direct = Path::new(binary);
    if direct.components().count() > 1 {
        return direct
            .is_file()
            .then(|| lspkit::path::normalize_path(direct));
    }
    let path_dirs = std::env::var_os("PATH")
        .map_or_default(|val| std::env::split_paths(&val).collect::<Vec<_>>());
    let search_dirs = path_dirs.into_iter().chain(extra_dirs.iter().cloned());
    for dir in search_dirs {
        if let Some(found) = check_binary_in_dir(&dir, binary) {
            return Some(found);
        }
    }
    None
}

/// Check whether `binary` exists inside `dir`.
fn check_binary_in_dir(dir: &Path, binary: &str) -> Option<PathBuf> {
    let exact = dir.join(binary);
    if exact.is_file() {
        return Some(lspkit::path::normalize_path(&exact));
    }
    if cfg!(windows) {
        for suffix in [".exe", ".cmd", ".bat"] {
            let candidate = dir.join(format!("{binary}{suffix}"));
            if candidate.is_file() {
                return Some(lspkit::path::normalize_path(&candidate));
            }
        }
    }
    None
}

/// Home-relative well-known toolchain bin directories (`~/.elan/bin`, `~/.local/share/mise/shims`).
#[must_use]
pub fn default_tool_dirs() -> Vec<PathBuf> {
    let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) else {
        return Vec::new();
    };
    let home_path = PathBuf::from(home);
    vec![
        home_path.join(".elan").join("bin"),
        home_path
            .join(".local")
            .join("share")
            .join("mise")
            .join("shims"),
        home_path.join(".dotnet").join("tools"),
    ]
}

/// Walk `root` (bounded by depth and count) returning normalized paths matching `predicate`.
#[must_use]
pub fn scan_workspace_files<F>(root: &Path, predicate: F) -> Vec<String>
where
    F: Fn(&Path) -> bool,
{
    let mut found = BTreeSet::new();
    walk_bounded(root, 0, &predicate, &mut found);
    found.into_iter().collect()
}

/// Recursive bounded directory traversal skipping build/VCS directories.
fn walk_bounded<F>(dir: &Path, depth: usize, predicate: &F, out: &mut BTreeSet<String>)
where
    F: Fn(&Path) -> bool,
{
    if depth > MAX_SCAN_DEPTH || out.len() >= MAX_SCAN_FILES {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if out.len() >= MAX_SCAN_FILES {
            return;
        }
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() {
            let skip = file_name_lower(&path)
                .is_some_and(|name| SKIP_DIRS.iter().any(|ignored| *ignored == name));
            if !skip {
                walk_bounded(&path, depth.saturating_add(1), predicate, out);
            }
        } else if file_type.is_file() && predicate(&path) {
            let _ = out.insert(normalize_string(&path));
        }
    }
}
