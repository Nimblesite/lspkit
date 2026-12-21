//! `#print axioms` audit: a Lean declaration is `Proved` only when it depends on nothing
//! beyond Lean's standard axioms. Implements [LSP-VERIFY-ADAPTER-LEAN-AXIOMS].

use crate::verify::wire::VerifyDiagnostic;

/// Lean's standard axioms. Any other dependency (a custom `axiom`, `Lean.ofReduceBool` from
/// `native_decide`) leaves a declaration `Unknown { AxiomDependency }`.
pub const STANDARD_AXIOMS: [&str; 3] = ["propext", "Classical.choice", "Quot.sound"];

/// The axiom Lean records for every `sorry`, including one hidden in an imported lemma.
const SORRY_AXIOM: &str = "sorryAx";

/// What `#print axioms` proved about one declaration.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AxiomAudit {
    /// False when Lean produced no readable audit: the declaration counts as axiom-dependent.
    pub audited: bool,
    /// Depends on `sorryAx`: a hole, possibly in another file.
    pub uses_sorry: bool,
    /// Non-standard axioms the declaration depends on, in Lean's order.
    pub custom: Vec<String>,
}

impl AxiomAudit {
    /// True when the declaration cannot be trusted as axiom-free.
    #[must_use]
    pub const fn depends_on_axiom(&self) -> bool {
        !self.audited || !self.custom.is_empty()
    }
}

/// Fully qualified name of a declaration declared as `name` inside `namespace`.
#[must_use]
pub fn qualified_name(namespace: &str, name: &str) -> String {
    match name.strip_prefix("_root_.") {
        Some(rooted) => rooted.to_owned(),
        None if namespace.is_empty() => name.to_owned(),
        None => format!("{namespace}.{name}"),
    }
}

/// The namespace open on each source line, tracking `namespace`/`section`/`mutual`/`end`.
#[must_use]
pub fn namespaces_by_line(source: &str) -> Vec<String> {
    let mut scopes: Vec<Option<&str>> = Vec::new();
    source
        .lines()
        .map(|line| {
            let current = join_scopes(&scopes);
            apply_scope_command(&mut scopes, line.trim());
            current
        })
        .collect()
}

/// Update the open scopes for one line's scope command, if it has one.
fn apply_scope_command<'a>(scopes: &mut Vec<Option<&'a str>>, line: &'a str) {
    let mut words = line.split_whitespace();
    match (words.next(), words.next()) {
        (Some("namespace"), Some(name)) => scopes.push(Some(name)),
        (Some("section" | "mutual"), _) | (Some("noncomputable"), Some("section")) => {
            scopes.push(None);
        }
        (Some("end"), _) => drop(scopes.pop()),
        _ => {}
    }
}

/// Dotted namespace of the open scopes; sections add nothing.
fn join_scopes(scopes: &[Option<&str>]) -> String {
    scopes
        .iter()
        .flatten()
        .copied()
        .collect::<Vec<_>>()
        .join(".")
}

/// The source followed by one `#print axioms` command per name, the first on line
/// `source.lines().count()` (zero-based).
#[must_use]
pub fn audited_source(source: &str, names: &[String]) -> String {
    let separator = if source.is_empty() || source.ends_with('\n') {
        ""
    } else {
        "\n"
    };
    let mut text = format!("{source}{separator}");
    for name in names {
        text.push_str("#print axioms ");
        text.push_str(name);
        text.push('\n');
    }
    text
}

/// Split Lean's diagnostics into the file's own and one audit per appended command.
#[must_use]
pub fn split_audit(
    diagnostics: Vec<VerifyDiagnostic>,
    first_audit_line: i64,
    count: usize,
) -> (Vec<VerifyDiagnostic>, Vec<AxiomAudit>) {
    let (own, audit): (Vec<_>, Vec<_>) = diagnostics
        .into_iter()
        .partition(|d| d.range.start_line < first_audit_line);
    let audits = (0..count)
        .map(|idx| {
            let line = first_audit_line.saturating_add(i64::try_from(idx).unwrap_or(i64::MAX));
            let mut on_line = audit.iter().filter(|d| d.range.start_line == line);
            match (on_line.next(), on_line.next()) {
                (Some(only), None) => parse_axioms_message(&only.message),
                _ => AxiomAudit::default(),
            }
        })
        .collect();
    (own, audits)
}

/// Read `'x' does not depend on any axioms` or `'x' depends on axioms: [a, b]`.
fn parse_axioms_message(message: &str) -> AxiomAudit {
    if message.ends_with("does not depend on any axioms") {
        return AxiomAudit {
            audited: true,
            ..AxiomAudit::default()
        };
    }
    let Some(list) = message
        .split_once("depends on axioms: [")
        .and_then(|(_, rest)| rest.strip_suffix(']'))
    else {
        return AxiomAudit::default();
    };
    let axioms: Vec<&str> = list.split(',').map(str::trim).collect();
    AxiomAudit {
        audited: true,
        uses_sorry: axioms.contains(&SORRY_AXIOM),
        custom: axioms
            .into_iter()
            .filter(|axiom| *axiom != SORRY_AXIOM && !STANDARD_AXIOMS.contains(axiom))
            .map(str::to_owned)
            .collect(),
    }
}
