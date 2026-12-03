//! The physical memory the OS charges a process, which is what its own tools
//! show.
//! Implements [PROF-PROCESSES-MEMORY].
//!
//! Resident set size understates a long-running process: pages the kernel has
//! compressed or swapped out leave it. Each platform reads its own accounting:
//! macOS the physical footprint (Activity Monitor's "Memory"), Linux resident
//! plus swapped, Windows the private commit.

use sysinfo::Process;

/// The physical memory the OS charges `process`, or `None` when the platform
/// figure cannot be read (the process exited, access is denied, or the
/// platform has none). Never the resident set.
#[cfg(windows)]
#[must_use]
pub fn physical_bytes(process: &Process) -> Option<u64> {
    // sysinfo reports zero when the process cannot be opened.
    Some(process.virtual_memory()).filter(|bytes| *bytes > 0)
}

/// The physical memory the OS charges `process`, or `None` when the platform
/// figure cannot be read (the process exited, access is denied, or the
/// platform has none). Never the resident set.
#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
#[must_use]
pub fn physical_bytes(_process: &Process) -> Option<u64> {
    None
}

/// macOS: `ri_phys_footprint` from `proc_pid_rusage`, or `None` when it
/// cannot be read.
#[cfg(target_os = "macos")]
#[must_use]
pub fn physical_bytes(process: &Process) -> Option<u64> {
    use libproc::libproc::pid_rusage::{RUsageInfoV2, pidrusage};
    let pid = i32::try_from(process.pid().as_u32()).ok()?;
    pidrusage::<RUsageInfoV2>(pid)
        .ok()
        .map(|usage| usage.ri_phys_footprint)
}

/// Linux: resident plus swapped (`VmRSS` + `VmSwap`, both in KiB), or `None`
/// when `/proc` cannot be read.
#[cfg(target_os = "linux")]
#[must_use]
pub fn physical_bytes(process: &Process) -> Option<u64> {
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
