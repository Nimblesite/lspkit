//! Centralized path helpers wrapping `lspkit::path`.
//! Implements [LSP-VERIFY-PATHS].

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Directory names skipped during workspace proof-file scans: VCS, build output,
/// dependency and environment folders.
pub const SKIP_DIRS: [&str; 16] = [
    ".git",
    "node_modules",
    "target",
    "bin",
    "obj",
    ".lake",
    ".vscode-test",
    "dist",
    "out",
    "build",
    "vendor",
    ".venv",
    "venv",
    "__pycache__",
    ".gradle",
    ".deslop",
];

/// Maximum directory recursion depth when scanning a workspace for proof files.
const MAX_SCAN_DEPTH: usize = 8;

/// Maximum files returned by one workspace scan to bound memory and latency.
const MAX_SCAN_FILES: usize = 2000;

/// Maximum directories one workspace scan opens, however few files match.
pub const MAX_SCAN_DIRS: usize = 10_000;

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

/// Walk `root` (bounded by depth, directories visited and matches) returning normalized
/// paths matching `predicate`. Blocking: async callers run it in `spawn_blocking`.
#[must_use]
pub fn scan_workspace_files<F>(root: &Path, predicate: F) -> Vec<String>
where
    F: Fn(&Path) -> bool,
{
    let mut scan = Scan {
        found: BTreeSet::new(),
        dirs: 0,
    };
    scan.walk(root, 0, &predicate);
    scan.found.into_iter().collect()
}

/// Progress of one bounded scan.
struct Scan {
    /// Normalized matching paths.
    found: BTreeSet<String>,
    /// Directories opened so far.
    dirs: usize,
}

impl Scan {
    /// True once any bound is reached.
    fn exhausted(&self) -> bool {
        self.found.len() >= MAX_SCAN_FILES || self.dirs >= MAX_SCAN_DIRS
    }

    /// Recursive bounded traversal skipping [`SKIP_DIRS`] and symlinks.
    fn walk<F>(&mut self, dir: &Path, depth: usize, predicate: &F)
    where
        F: Fn(&Path) -> bool,
    {
        if depth > MAX_SCAN_DEPTH || self.exhausted() {
            return;
        }
        self.dirs = self.dirs.saturating_add(1);
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            if self.exhausted() {
                return;
            }
            let path = entry.path();
            match entry.file_type() {
                Ok(kind) if kind.is_dir() && !is_skipped_dir(&path) => {
                    self.walk(&path, depth.saturating_add(1), predicate);
                }
                Ok(kind) if kind.is_file() && predicate(&path) => {
                    let _ = self.found.insert(normalize_string(&path));
                }
                _ => {}
            }
        }
    }
}

/// Whether a directory is build output, a dependency cache or VCS metadata.
fn is_skipped_dir(path: &Path) -> bool {
    file_name_lower(path).is_some_and(|name| SKIP_DIRS.contains(&name.as_str()))
}
