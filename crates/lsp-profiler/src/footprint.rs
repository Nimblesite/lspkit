//! The memory the OS charges a process, which is what its own tools show.
//! Implements [PROF-PROCESSES-MEMORY].
//!
//! Resident set size understates a long-running process: pages the kernel has
//! compressed or swapped out leave it. Each platform reads its own accounting:
//! macOS the physical footprint (Activity Monitor's "Memory"), Linux resident
//! plus swapped, Windows the private commit.

use sysinfo::Process;

/// The bytes the OS charges `process`, falling back to its resident set when
/// the platform figure cannot be read (the process exited, or access is denied).
#[cfg(any(target_os = "macos", target_os = "linux"))]
#[must_use]
pub fn charged_bytes(process: &Process) -> u64 {
    platform_bytes(process).unwrap_or_else(|| process.memory())
}

/// Windows: the private commit (`PrivateUsage`), which sysinfo reports as
/// virtual memory.
#[cfg(windows)]
#[must_use]
pub fn charged_bytes(process: &Process) -> u64 {
    process.virtual_memory()
}

/// Any other platform has only the resident set.
#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
#[must_use]
pub fn charged_bytes(process: &Process) -> u64 {
    process.memory()
}

/// macOS: `ri_phys_footprint` from `proc_pid_rusage`.
#[cfg(target_os = "macos")]
fn platform_bytes(process: &Process) -> Option<u64> {
    use libproc::libproc::pid_rusage::{pidrusage, RUsageInfoV2};
    let pid = i32::try_from(process.pid().as_u32()).ok()?;
    pidrusage::<RUsageInfoV2>(pid)
        .ok()
        .map(|usage| usage.ri_phys_footprint)
}

/// Linux: resident plus swapped (`VmRSS` + `VmSwap`), both in KiB.
#[cfg(target_os = "linux")]
fn platform_bytes(process: &Process) -> Option<u64> {
    const KIB: u64 = 1024;
    let pid = i32::try_from(process.pid().as_u32()).ok()?;
    let status = procfs::process::Process::new(pid).ok()?.status().ok()?;
    let resident = status.vmrss?;
    Some(
        resident
            .saturating_add(status.vmswap.unwrap_or(0))
            .saturating_mul(KIB),
    )
}
