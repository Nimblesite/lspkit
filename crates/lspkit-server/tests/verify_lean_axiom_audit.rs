//! A Lean theorem is `Proved` only when `#print axioms` shows it uses nothing beyond
//! Lean's standard axioms ([LSP-VERIFY-ADAPTER-LEAN], [LSP-VERIFY-VERDICT]).
#![expect(
    clippy::expect_used,
    reason = "tests fail loudly on fixture setup errors"
)]

#[path = "verify_common/lean_tool.rs"]
mod lean_tool;

use std::collections::BTreeMap;
use std::sync::Arc;

use lspkit_server::verify::wire::{
    UnknownReason, Verdict, VerificationFileReport, VerifyFileParams,
};
use lspkit_server::verify::{NoopEvents, VerificationService, VerifyConfig};

const AXIOM: Verdict = Verdict::Unknown {
    reason: UnknownReason::AxiomDependency,
};

const SOURCE: &str = "axiom Magic : 1 = 2

namespace Foo
theorem clean : 1 + 1 = 2 := rfl
theorem cheat : 1 = 2 := Magic
namespace Bar
theorem deep : 2 = 2 := rfl
end Bar
end Foo

section
theorem classical (p : Prop) : p ∨ ¬p := Classical.em p
end

private theorem priv : True := trivial
theorem native : 10 < 20 := by native_decide
theorem _root_.rooted : 3 = 3 := rfl
";

async fn verify(content: &str) -> VerificationFileReport {
    let _lean = lean_tool::require("lean");
    let tmp = tempfile::tempdir().expect("tempdir");
    let file = tmp.path().join("Audit.lean");
    std::fs::write(&file, content).expect("write lean fixture");
    let svc = VerificationService::with_default_backends(Arc::new(NoopEvents));
    svc.set_workspace_root(Some(tmp.path().to_path_buf()));
    svc.update_config(VerifyConfig {
        trusted_workspace: true,
        ..VerifyConfig::default()
    });
    let params = VerifyFileParams {
        file_path: file.to_string_lossy().into_owned(),
        verifier_id: Some("lean".to_owned()),
        content: None,
        fuel: None,
        timeout_secs: Some(60),
        generate_tests: None,
    };
    svc.verify_file(&params).await.expect("real lean verify")
}

fn by_name(report: &VerificationFileReport) -> BTreeMap<String, Verdict> {
    report
        .obligations
        .iter()
        .map(|o| (o.name.clone(), o.verdict.clone()))
        .collect()
}

#[tokio::test]
async fn custom_and_native_axioms_are_never_proved() {
    let report = verify(SOURCE).await;
    let verdicts = by_name(&report);
    assert_eq!(verdicts.get("Magic"), Some(&AXIOM), "{verdicts:?}");
    assert_eq!(
        verdicts.get("cheat"),
        Some(&AXIOM),
        "uses Magic: {verdicts:?}"
    );
    assert_eq!(
        verdicts.get("native"),
        Some(&AXIOM),
        "native_decide trusts the compiler"
    );
    assert_eq!(report.verdict, AXIOM, "{:?}", report.diagnostics);
    let cheat = report.obligations.iter().find(|o| o.name == "cheat");
    assert_eq!(
        cheat.map(|o| o.axioms.clone()),
        Some(vec!["Magic".to_owned()])
    );
}

#[tokio::test]
async fn standard_axioms_and_scoped_names_are_proved() {
    let report = verify(SOURCE).await;
    let verdicts = by_name(&report);
    for name in ["clean", "deep", "classical", "priv", "rooted"] {
        assert_eq!(
            verdicts.get(name),
            Some(&Verdict::Proved),
            "{name}: {verdicts:?}"
        );
    }
    assert_eq!(report.obligations.len(), 8, "{verdicts:?}");
    assert!(
        report.diagnostics.iter().all(|d| d.range.start_line < 18),
        "audit output never leaks into the file's diagnostics: {:?}",
        report.diagnostics
    );
}

#[tokio::test]
async fn audit_lines_never_mask_real_errors_or_holes() {
    let report = verify("theorem bad : 1 + 1 = 3 := rfl\ntheorem hole : 1 = 1 := sorry").await;
    let verdicts = by_name(&report);
    assert_eq!(verdicts.get("bad"), Some(&Verdict::Failed), "{verdicts:?}");
    assert_eq!(
        verdicts.get("hole"),
        Some(&Verdict::Unknown {
            reason: UnknownReason::Hole
        })
    );
    assert_eq!(report.verdict, Verdict::Failed);
}
