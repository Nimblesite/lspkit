//! The language-neutral profiler end to end. Tests [PROF-ADAPTERS-EXTERNAL],
//! [PROF-SERVICE], [PROF-CPU], [PROF-MEMORY] and [PROF-PROCESSES].
//!
//! lspkit ships no language runtime, so these suites plug in the smallest
//! runtimes a consumer could write: one samples a real child process and reads
//! its heap directly, the other answers every memory step through a courier
//! script. Everything above the runtime is the real `ProfilerService`, driven
//! over its wire methods exactly as a language server host drives it.

mod annotations;
mod cpu;
mod diagnostics_store;
mod footprint;
mod memory;
mod memory_capture;
mod open_artifact;
mod output_dir;
mod process_list;
mod progress_lifecycle;
mod runtime;
mod session_cap;
mod support;
