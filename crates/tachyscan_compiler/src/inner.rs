//! Inner literals: a required literal inside the pattern, and the part of
//! the pattern before it. Also the required literal sets of `required`.
//!
//! A search finds the literal with `memchr`, finds the match start with a
//! reverse DFA of the prefix, and confirms the match with the forward DFA.
//! This follows `regex-automata` 0.4.19 (`meta::reverse_inner` and
//! `meta::prefix`): the same extraction and the same proofs that the first
//! confirmed candidate is the leftmost-first match.

use regex_syntax::hir::literal::{ExtractKind, Extractor};
use regex_syntax::hir::{self, Class, Hir, HirKind};

use crate::prefilter::Prefilter;

/// An inner literal set and the prefix before it.
#[derive(Clone, Debug)]
pub(crate) struct Inner {
    /// The concatenation before the literals, without capture groups.
    pub prefix: Hir,
    /// The literals, in preference order. Every match holds one of them
    /// directly after a match of `prefix`.
    pub literals: Vec<Vec<u8>>,
    /// The search for the literals.
    pub pre: Prefilter,
    /// The most bytes of a match from the start of its literal, or `None`
    /// without a limit.
    pub suffix_max_len: Option<usize>,
}

impl Inner {
    /// The inner literals of `hir`, when a fast search exists for them and
    /// the first confirmed candidate is provably the leftmost-first match.
    #[must_use]
    pub(crate) fn extract(hir: &Hir) -> Option<Self> {
        let mut concat = top_concat(hir)?;
        for i in 1..concat.len() {
            let Some(found) = fast_literals(&concat[i]) else {
                continue;
            };
            let suffix = Hir::concat(concat.split_off(i));
            let suffix_max_len = suffix.properties().maximum_len();
            let prefix = Hir::concat(concat);
            // The literals of the whole suffix are longer, but the proof can
            // fail for them and hold for the literals of the part alone.
            let (literals, pre) = fast_literals(&suffix)
                .into_iter()
                .chain([found])
                .find(|(l, _)| has_no_earlier_match(&prefix, l))?;
            return Some(Self {
                prefix,
                literals,
                pre,
                suffix_max_len,
            });
        }
        None
    }
}

/// The most literals in a set of `required`.
const REQUIRED_MAX_LITERALS: usize = 16;

/// A set of literals one of which every match holds: of a concatenation,
/// the best set among the prefix literals of each suffix and the sets of
/// each part; of an alternation, the union of the sets of its branches.
/// The bit-set span search skips to the next one (`bitset::find`).
pub(crate) fn required(hir: &Hir) -> Option<Vec<Vec<u8>>> {
    match hir.kind() {
        HirKind::Capture(hir::Capture { sub, .. }) => required(sub),
        HirKind::Repetition(r) if r.min > 0 => required(&r.sub),
        HirKind::Alternation(branches) => {
            let mut all: Vec<Vec<u8>> = Vec::new();
            for b in branches {
                for lit in required(b)? {
                    if !all.contains(&lit) {
                        all.push(lit);
                    }
                }
                if all.len() > REQUIRED_MAX_LITERALS {
                    return None;
                }
            }
            Some(all)
        }
        HirKind::Concat(parts) => (0..parts.len())
            .filter_map(|i| prefix_set(&Hir::concat(parts[i..].to_vec())))
            .chain(parts.iter().filter_map(required))
            .max_by_key(|set| {
                let min = set.iter().map(Vec::len).min().unwrap_or(0);
                (min.min(4), core::cmp::Reverse(set.len()))
            }),
        HirKind::Literal(_) | HirKind::Class(_) => prefix_set(hir),
        HirKind::Empty | HirKind::Look(_) | HirKind::Repetition(_) => None,
    }
}

/// The prefix literals of `hir`, when they fit a set of `required`.
fn prefix_set(hir: &Hir) -> Option<Vec<Vec<u8>>> {
    let mut seq = Extractor::new().kind(ExtractKind::Prefix).extract(hir);
    seq.make_inexact();
    seq.optimize_for_prefix_by_preference();
    let literals: Vec<Vec<u8>> = seq
        .literals()?
        .iter()
        .map(|l| l.as_bytes().to_vec())
        .collect();
    (!literals.is_empty() && literals.len() <= REQUIRED_MAX_LITERALS).then_some(literals)
}

/// The prefix literals of `hir` and their search, when the search is one
/// that `memchr` runs fast.
fn fast_literals(hir: &Hir) -> Option<(Vec<Vec<u8>>, Prefilter)> {
    let mut seq = Extractor::new().kind(ExtractKind::Prefix).extract(hir);
    // Inner literals never match on their own: marking them inexact keeps
    // the optimizer from preferring, for example, ASCII `\s` as six bytes.
    seq.make_inexact();
    seq.optimize_for_prefix_by_preference();
    let literals: Vec<Vec<u8>> = seq
        .literals()?
        .iter()
        .map(|l| l.as_bytes().to_vec())
        .collect();
    match Prefilter::from_literals(&literals)? {
        p @ (Prefilter::Bytes(_) | Prefilter::Literal { .. } | Prefilter::Packed { .. }) => {
            Some((literals, p))
        }
        Prefilter::Set(_) | Prefilter::Pair { .. } => None,
    }
}

/// The top-level concatenation of `hir`, through capture groups, with every
/// capture group removed.
fn top_concat(mut hir: &Hir) -> Option<Vec<Hir>> {
    loop {
        hir = match hir.kind() {
            HirKind::Capture(hir::Capture { sub, .. }) => sub,
            HirKind::Concat(subs) => {
                return match Hir::concat(subs.iter().map(flatten).collect()).into_kind() {
                    HirKind::Concat(xs) => Some(xs),
                    _ => None,
                };
            }
            _ => return None,
        };
    }
}

fn flatten(hir: &Hir) -> Hir {
    match hir.kind() {
        HirKind::Empty => Hir::empty(),
        HirKind::Literal(hir::Literal(x)) => Hir::literal(x.clone()),
        HirKind::Class(x) => Hir::class(x.clone()),
        HirKind::Look(x) => Hir::look(*x),
        HirKind::Repetition(x) => Hir::repetition(x.with(flatten(&x.sub))),
        HirKind::Capture(hir::Capture { sub, .. }) => flatten(sub),
        HirKind::Alternation(xs) => Hir::alternation(xs.iter().map(flatten).collect()),
        HirKind::Concat(xs) => Hir::concat(xs.iter().map(flatten).collect()),
    }
}

/// Whether the first candidate that the prefix and the forward DFA confirm
/// is the leftmost-first match: no match that starts earlier can hold a
/// later literal occurrence.
fn has_no_earlier_match(prefix: &Hir, literals: &[Vec<u8>]) -> bool {
    if literals.is_empty() || literals.iter().any(std::vec::Vec::is_empty) {
        return false;
    }
    // With one literal, an occurrence that crosses the prefix boundary must
    // overlap another occurrence of it, so the prefix must consume every
    // byte of the literal.
    if let [lit] = literals {
        if !lit.iter().all(|&b| can_consume_byte(prefix, b)) {
            return true;
        }
    }
    let props = prefix.properties();
    if props.minimum_len().is_some() && props.minimum_len() == props.maximum_len() {
        return true;
    }
    has_disjoint_class_separator(prefix, literals) || is_one_class_run_and_assertions(prefix)
}

/// Whether the prefix consumes text only through a run of one class, as in
/// `\b[a-z]+` or `.*.*`, with zero-width assertions before and after the
/// run. Each part of the run is the class or a repetition of it, so the run
/// matches the class repeated a range of times. Let the leftmost-first match
/// start at `s` and hold its literal at `p`, and let a prefix match run from
/// `t` to a candidate at `q`, with `s < t < q < p`. Only class characters
/// are between `s` and `p`. The text from `s` to `q` is longer than the
/// prefix match and shorter than the text from `s` to `p`, so the run takes
/// it. The assertions before the run hold at `s`, as for the whole match,
/// and those after it hold at `q`, as for the prefix match. So the reverse
/// scan from `q`, which finds the leftmost start, finds `s` or an earlier
/// start, and a confirmed start before `s` would be an earlier match. This
/// proof is not in `regex-automata`.
fn is_one_class_run_and_assertions(prefix: &Hir) -> bool {
    fn class_of(h: &Hir) -> Option<&Class> {
        match h.kind() {
            HirKind::Class(c) => Some(c),
            HirKind::Repetition(r) => match r.sub.kind() {
                HirKind::Class(c) => Some(c),
                _ => None,
            },
            _ => None,
        }
    }
    let parts = match prefix.kind() {
        HirKind::Concat(hirs) => hirs.as_slice(),
        _ => core::slice::from_ref(prefix),
    };
    let consumes = |h: &Hir| !matches!(h.kind(), HirKind::Look(_));
    let (Some(first), Some(last)) = (
        parts.iter().position(consumes),
        parts.iter().rposition(consumes),
    ) else {
        return false;
    };
    let class = class_of(&parts[first]);
    class.is_some() && parts[first..=last].iter().all(|h| class_of(h) == class)
}

/// Whether the first or last consuming part of the prefix is a required
/// class that is disjoint from the rest of the prefix and from every
/// literal: a reverse search cannot slide such a separator across either.
fn has_disjoint_class_separator(prefix: &Hir, literals: &[Vec<u8>]) -> bool {
    let hirs = match uncapture(prefix).kind() {
        HirKind::Concat(hirs) if hirs.len() >= 2 => hirs,
        _ => return false,
    };
    let consumes = |h: &Hir| h.properties().maximum_len() != Some(0);
    let Some(first) = hirs.iter().position(consumes) else {
        return false;
    };
    let last = hirs.iter().rposition(consumes).expect("a consuming part");
    separator_at(hirs, last, literals) || (first != last && separator_at(hirs, first, literals))
}

fn separator_at(hirs: &[Hir], at: usize, literals: &[Vec<u8>]) -> bool {
    let Some(sep) = required_class(&hirs[at]) else {
        return false;
    };
    literals
        .iter()
        .all(|l| class_is_disjoint_from_literal(sep, l))
        && hirs
            .iter()
            .enumerate()
            .all(|(i, h)| i == at || is_disjoint_from_class(h, sep))
}

fn required_class(hir: &Hir) -> Option<&Class> {
    match uncapture(hir).kind() {
        HirKind::Class(c) => Some(c),
        HirKind::Repetition(r) if r.min > 0 => match uncapture(&r.sub).kind() {
            HirKind::Class(c) => Some(c),
            _ => None,
        },
        _ => None,
    }
}

fn is_disjoint_from_class(hir: &Hir, sep: &Class) -> bool {
    match hir.kind() {
        HirKind::Empty | HirKind::Look(_) => true,
        HirKind::Literal(l) => class_is_disjoint_from_literal(sep, &l.0),
        HirKind::Class(c) => classes_are_disjoint(c, sep),
        HirKind::Repetition(r) => is_disjoint_from_class(&r.sub, sep),
        HirKind::Capture(c) => is_disjoint_from_class(&c.sub, sep),
        HirKind::Concat(hs) | HirKind::Alternation(hs) => {
            hs.iter().all(|h| is_disjoint_from_class(h, sep))
        }
    }
}

fn uncapture(mut hir: &Hir) -> &Hir {
    while let HirKind::Capture(c) = hir.kind() {
        hir = &c.sub;
    }
    hir
}

fn classes_are_disjoint(a: &Class, b: &Class) -> bool {
    match (a, b) {
        (Class::Bytes(a), Class::Bytes(b)) => {
            let mut i = a.clone();
            i.intersect(b);
            i.ranges().is_empty()
        }
        (Class::Unicode(a), Class::Unicode(b)) => {
            let mut i = a.clone();
            i.intersect(b);
            i.ranges().is_empty()
        }
        _ => false,
    }
}

fn class_is_disjoint_from_literal(cls: &Class, lit: &[u8]) -> bool {
    match cls {
        Class::Bytes(c) => lit
            .iter()
            .all(|&b| !c.ranges().iter().any(|r| r.start() <= b && b <= r.end())),
        Class::Unicode(c) => core::str::from_utf8(lit).is_ok_and(|s| {
            s.chars()
                .all(|ch| !c.ranges().iter().any(|r| r.start() <= ch && ch <= r.end()))
        }),
    }
}

/// Whether some match of `hir` can hold `byte`. Low precision: a Unicode
/// class is taken to hold every non-ASCII byte.
fn can_consume_byte(hir: &Hir, byte: u8) -> bool {
    match hir.kind() {
        HirKind::Empty | HirKind::Look(_) => false,
        HirKind::Literal(l) => l.0.contains(&byte),
        HirKind::Class(Class::Bytes(c)) => c
            .ranges()
            .iter()
            .any(|r| r.start() <= byte && byte <= r.end()),
        HirKind::Class(Class::Unicode(c)) => {
            byte > 0x7F || {
                let ch = char::from(byte);
                c.ranges().iter().any(|r| r.start() <= ch && ch <= r.end())
            }
        }
        HirKind::Repetition(r) => can_consume_byte(&r.sub, byte),
        HirKind::Capture(c) => can_consume_byte(&c.sub, byte),
        HirKind::Concat(hs) | HirKind::Alternation(hs) => {
            hs.iter().any(|h| can_consume_byte(h, byte))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inner(p: &str) -> Option<Inner> {
        Inner::extract(&regex_syntax::parse(p).unwrap())
    }

    #[test]
    fn email_has_an_inner_at_sign() {
        let i = inner(r"(\w+)@(\w+)\.(\w+)").unwrap();
        assert_eq!(i.literals, vec![b"@".to_vec()]);
        assert_eq!(
            i.prefix.to_string(),
            regex_syntax::parse(r"\w+").unwrap().to_string()
        );
    }

    #[test]
    fn a_failed_proof_for_the_suffix_literals_falls_back_to_the_part() {
        // The suffix gives `.0` to `.9`, which the digits of the prefix can
        // hold, and no proof holds for them. The prefix cannot hold `.`.
        let i = inner(r"(?-u)\b[0-9]{1,3}[a-z]?\.[0-9]{1,3}\b").unwrap();
        assert_eq!(i.literals, vec![b".".to_vec()]);
    }

    #[test]
    fn a_prefix_of_one_class_run_and_assertions_can_hold_the_literal() {
        let i = inner(r"(?-u)\b[a-z]+ing\b").unwrap();
        assert_eq!(i.literals, vec![b"ing".to_vec()]);
        let i = inner(r"(?-u)\b[0-9]{1,3}\.[0-9]{1,3}\b").unwrap();
        assert!(i.literals.len() > 1, "{:?}", i.literals);
        assert!(inner(r"[a-z@]+@x").is_some());
        assert!(inner(r"[a-z@]+\B@x").is_some());
        assert!(inner(r"[a-z]{2,4}ab").is_some());
        assert!(inner(r"[a-z@][a-z@]+@x").is_some());
        assert!(inner(r".*.*=.*").is_some());
        // An assertion inside the run.
        assert!(inner(r"[a-z@]+\B[a-z@]+@x").is_none());
    }

    #[test]
    fn each_branch_gives_its_required_literals() {
        let req = |p: &str| required(&regex_syntax::parse(p).unwrap());
        let aws = r#"(['"])(?:ASIA|AKIA)[A-Z0-7]{16}['"].*?(\n.*?){0,4}|['"][a-z]{40}['"].*?(['"](?:ASIA|AKIA)[A-Z0-7]{16}['"])+"#;
        let mut set = req(aws).unwrap();
        set.sort();
        assert_eq!(set, vec![b"AKIA".to_vec(), b"ASIA".to_vec()]);
        assert_eq!(req(r"\w+Holmes|Watson\d").unwrap().len(), 2);
        // A branch without a literal, and an optional literal.
        for p in [r"\w+Holmes|\d+", r"\w+(Holmes)?"] {
            assert!(req(p).is_none(), "{p}");
        }
    }

    #[test]
    fn a_prefix_that_can_hold_the_literal_has_no_inner() {
        assert!(inner(r"\w+\s+Holmes\w*").is_some());
        assert!(inner(r"[a-z@]+[0-9]?@x").is_none());
        assert!(inner(r"abc").is_none());
    }
}
