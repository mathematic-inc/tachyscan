//! Structural analyses on HIR.

use regex_syntax::hir::{Hir, HirKind};

/// For each capture group index, whether every match sets it.
///
/// A group is unconditional when no enclosing alternation, optional
/// repetition (`min == 0`) or look-around condition can skip it. Group 0 is
/// always unconditional. The analysis is conservative: `false` is always
/// sound.
#[must_use]
pub(crate) fn always_participates(hir: &Hir, groups: usize) -> Vec<bool> {
    let mut out = vec![false; groups];
    if groups > 0 {
        out[0] = true;
    }
    walk(hir, true, &mut out);
    out
}

fn walk(hir: &Hir, sure: bool, out: &mut [bool]) {
    match hir.kind() {
        HirKind::Empty | HirKind::Literal(_) | HirKind::Class(_) | HirKind::Look(_) => {}
        HirKind::Repetition(r) => {
            // `max == Some(0)` never runs the body.
            let body_sure = sure && r.min >= 1 && r.max != Some(0);
            walk(&r.sub, body_sure, out);
        }
        HirKind::Capture(c) => {
            if let Some(slot) = out.get_mut(c.index as usize) {
                *slot = sure;
            }
            walk(&c.sub, sure, out);
        }
        HirKind::Concat(subs) => {
            for s in subs {
                walk(s, sure, out);
            }
        }
        HirKind::Alternation(subs) => {
            for s in subs {
                walk(s, false, out);
            }
        }
    }
}

/// The name of each capture group, by index. Group 0 has no name.
#[must_use]
pub(crate) fn group_names(hir: &Hir) -> Vec<Option<String>> {
    fn walk(hir: &Hir, out: &mut Vec<Option<String>>) {
        match hir.kind() {
            HirKind::Empty | HirKind::Literal(_) | HirKind::Class(_) | HirKind::Look(_) => {}
            HirKind::Repetition(r) => walk(&r.sub, out),
            HirKind::Capture(c) => {
                let i = c.index as usize;
                if out.len() <= i {
                    out.resize(i + 1, None);
                }
                out[i] = c.name.as_deref().map(str::to_string);
                walk(&c.sub, out);
            }
            HirKind::Concat(subs) | HirKind::Alternation(subs) => {
                for s in subs {
                    walk(s, out);
                }
            }
        }
    }
    let mut out = vec![None];
    walk(hir, &mut out);
    out
}

/// `hir` with only the groups in `keep` (indices above 0, ascending). The
/// other groups become non-capturing, and the kept ones are numbered from 1
/// in order. A group does not change which span matches, so the language
/// and the leftmost-first matches do not change.
#[must_use]
pub(crate) fn keep_groups(hir: &Hir, keep: &[u32]) -> Hir {
    use regex_syntax::hir::{Capture, Repetition};
    match hir.kind() {
        HirKind::Empty | HirKind::Literal(_) | HirKind::Class(_) | HirKind::Look(_) => hir.clone(),
        HirKind::Repetition(r) => Hir::repetition(Repetition {
            min: r.min,
            max: r.max,
            greedy: r.greedy,
            sub: Box::new(keep_groups(&r.sub, keep)),
        }),
        HirKind::Capture(c) => {
            let sub = keep_groups(&c.sub, keep);
            match keep.binary_search(&c.index) {
                Ok(i) => Hir::capture(Capture {
                    index: crate::num::narrow::<u32, _>(i) + 1,
                    name: c.name.clone(),
                    sub: Box::new(sub),
                }),
                Err(_) => sub,
            }
        }
        HirKind::Concat(subs) => Hir::concat(subs.iter().map(|s| keep_groups(s, keep)).collect()),
        HirKind::Alternation(subs) => {
            Hir::alternation(subs.iter().map(|s| keep_groups(s, keep)).collect())
        }
    }
}

/// `hir` with its groups numbered from 1 in the order in which they open,
/// and the old index of each: entry `k` is the old index of group `k + 1`.
#[must_use]
pub(crate) fn number_groups(hir: &Hir) -> (Hir, Vec<u32>) {
    fn walk(hir: &Hir, old: &mut Vec<u32>) -> Hir {
        use regex_syntax::hir::{Capture, Repetition};
        match hir.kind() {
            HirKind::Empty | HirKind::Literal(_) | HirKind::Class(_) | HirKind::Look(_) => {
                hir.clone()
            }
            HirKind::Repetition(r) => Hir::repetition(Repetition {
                min: r.min,
                max: r.max,
                greedy: r.greedy,
                sub: Box::new(walk(&r.sub, old)),
            }),
            HirKind::Capture(c) => {
                old.push(c.index);
                let index = crate::num::narrow::<u32, usize>(old.len());
                Hir::capture(Capture {
                    index,
                    name: c.name.clone(),
                    sub: Box::new(walk(&c.sub, old)),
                })
            }
            HirKind::Concat(subs) => Hir::concat(subs.iter().map(|s| walk(s, old)).collect()),
            HirKind::Alternation(subs) => {
                Hir::alternation(subs.iter().map(|s| walk(s, old)).collect())
            }
        }
    }
    let mut old = Vec::new();
    let hir = walk(hir, &mut old);
    (hir, old)
}
