//! Unit tests for [`super::AnnotationsStore`] ([PROF-LSP-HINTS],
//! [PROF-LSP-LENSES], [PROF-LSP-ACTIONS]).

use super::*;
use crate::wire::{
    AllocationSite, HeapDiff, HeapSnapshot, LeakConfidence, MemoryOutcome, MemoryResult,
    ProfileArtifacts, ProfileReport, SuspectedLeak,
};

fn abs(name: &str) -> String {
    std::env::temp_dir().join(name).display().to_string()
}

#[test]
fn leak_with_type_name_produces_lens_and_both_code_actions() {
    let file = abs("cache.cs");
    let uri = file_uri(&file).expect("absolute path produces file URI");
    let leak = SuspectedLeak {
        file: Some(file),
        line: Some(12),
        type_name: Some("CacheEntry".to_owned()),
        size_growth: 4096,
        count_growth: 4,
        current_size: 8192,
        current_count: 8,
        confidence: LeakConfidence::High,
        reason: "grew".to_owned(),
        traceback: vec![],
    };
    let result = MemoryResult {
        memory_session_id: "mem-1".to_owned(),
        outcome: MemoryOutcome::Diff {
            diff: HeapDiff {
                total_growth: 4096,
                total_freed: 0,
                net_growth: 4096,
                grown: vec![],
                freed: vec![],
            },
            leaks: vec![leak],
        },
        diagnostics: vec![],
    };
    let store = AnnotationsStore::default();
    store.replace(
        "mem-1",
        from_memory_result(&result, &DiagnosticStyle::default()),
    );

    let lenses = store.collect(&uri, |a| &a.lenses);
    assert_eq!(lenses.len(), 1);
    assert_eq!(lenses.first().map(|l| l.line), Some(11));

    let actions = store.collect(&uri, |a| &a.actions);
    let titles: Vec<&str> = actions.iter().map(|a| a.title.as_str()).collect();
    assert_eq!(
        titles,
        vec![
            "Show what keeps CacheEntry alive",
            "List objects of CacheEntry",
        ]
    );
    store.clear_all();
    assert_eq!(store.collect(&uri, |a| &a.actions), Vec::new());
}

#[test]
fn unlocated_and_relative_entries_and_ack_outcomes_produce_no_annotations() {
    let style = DiagnosticStyle::default();
    let report = ProfileReport {
        session_id: "cpu-1".to_owned(),
        pid: 1,
        runtime: "test".to_owned(),
        duration_secs: 1.0,
        total_samples: 10,
        user_samples: 10,
        sample_rate: 100,
        hot_lines: vec![HotLine {
            file: "relative.rs".to_owned(),
            line: 0,
            samples: 5,
            percentage: 50.0,
        }],
        hot_functions: vec![
            HotFunction {
                name: "no_loc".to_owned(),
                file: None,
                line: None,
                samples: 5,
                percentage: 50.0,
                self_samples: 5,
                self_percentage: 50.0,
            },
            HotFunction {
                name: "rel_loc".to_owned(),
                file: Some("relative.rs".to_owned()),
                line: Some(1),
                samples: 5,
                percentage: 50.0,
                self_samples: 5,
                self_percentage: 50.0,
            },
        ],
        diagnostics: vec![],
        artifacts: ProfileArtifacts {
            speedscope_path: None,
            flamegraph_path: None,
            cpuprofile_path: None,
            export_error: None,
        },
    };
    assert!(from_cpu_report(&report, &style).is_empty());

    let ack = MemoryResult {
        memory_session_id: "mem-2".to_owned(),
        outcome: MemoryOutcome::Ack,
        diagnostics: vec![],
    };
    assert!(from_memory_result(&ack, &style).is_empty());

    let unlocated_snap = MemoryResult {
        memory_session_id: "mem-3".to_owned(),
        outcome: MemoryOutcome::Snapshot {
            snapshot: HeapSnapshot {
                snapshot_id: "s1".to_owned(),
                current_bytes: 0,
                peak_bytes: 0,
                object_count: 0,
                gc_generations: vec![],
                generation_sizes: None,
                sites: vec![
                    AllocationSite {
                        file: None,
                        line: None,
                        type_name: Some("String".to_owned()),
                        size_bytes: 100,
                        count: 1,
                        traceback: vec![],
                    },
                    AllocationSite {
                        file: Some("relative.py".to_owned()),
                        line: Some(2),
                        type_name: None,
                        size_bytes: 100,
                        count: 1,
                        traceback: vec![],
                    },
                ],
            },
            timeline: vec![],
            trending_upward: false,
            heapprofile_path: None,
        },
        diagnostics: vec![],
    };
    assert!(from_memory_result(&unlocated_snap, &style).is_empty());
    assert_eq!(zero_based(0), 0);
}
