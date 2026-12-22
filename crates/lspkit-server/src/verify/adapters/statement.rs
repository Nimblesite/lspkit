//! What a declaration promises, in the words of its author ([LSP-VERIFY-GENERIC-WORDS]).

use crate::verify::wire::{ObligationKind, Verdict, VerificationObligation};

/// The comment written directly above the zero-based `line` of `source`, as one line of
/// text: a run of `--` lines or one `/- … -/` block. A blank line in between, or no
/// comment, is no promise. Attribute lines (`@[…]`) between the two are skipped.
#[must_use]
pub fn comment_above(source: &str, line: i64) -> Option<String> {
    let above = source.lines().take(usize::try_from(line).ok()?);
    let above: Vec<&str> = above.map(str::trim).collect();
    let mut above = above.iter().rev().copied().peekable();
    let attribute = |text: &&str| text.starts_with("@[") && text.ends_with(']');
    while above.next_if(attribute).is_some() {}
    let mut lines: Vec<&str> = if above.peek()?.ends_with("-/") {
        block(above)
    } else {
        above
            .map_while(|text| text.strip_prefix("--"))
            .map(|text| {
                text.trim_start_matches('-')
                    .trim_start()
                    .trim_start_matches('|')
            })
            .collect()
    };
    lines.reverse();
    let words: Vec<&str> = lines.into_iter().flat_map(str::split_whitespace).collect();
    (!words.is_empty()).then(|| words.join(" "))
}

/// The text of the block comment whose lines come last first; empty if it never opens or
/// is a module's own `/-! … -/`.
fn block<'a>(last_first: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
    let mut lines = Vec::new();
    for text in last_first {
        let text = text.trim_end_matches("-/");
        if let Some(opening) = text.strip_prefix("/-") {
            if opening.starts_with('!') {
                break;
            }
            lines.push(opening.trim_start_matches('-'));
            return lines;
        }
        lines.push(text);
    }
    Vec::new()
}

/// Whether `row` is something to show the user: every promise is, and so is a definition
/// that fails, has a hole or rests on an axiom. A definition that merely checks promises
/// nothing, so listing it as proved would claim a guarantee nobody wrote.
#[must_use]
pub(super) fn is_guarantee(row: &VerificationObligation) -> bool {
    let definition = matches!(row.kind, ObligationKind::Run | ObligationKind::Spec);
    !(definition && row.verdict == Verdict::Proved)
}
