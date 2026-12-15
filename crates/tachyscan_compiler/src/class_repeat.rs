//! The search for a repetition of one class over code points: `C{m,n}`,
//! `C{m,}` and `C+`.
//!
//! The leftmost-first match starts at the first member of the first run of
//! at least `m` members, and holds at most `n` of them. The run gives the
//! start, so a span needs no reverse scan, and a count replaces the states
//! of a DFA that count members.

use regex_syntax::hir::{Class, Hir, HirKind};

use crate::cp::Alphabet;
use crate::options::Kind;
use crate::plan::Encoding;

/// A repetition of one class over code points.
#[derive(Clone, Debug)]
pub(crate) struct ClassRepeat {
    /// The alphabet of the class. A byte that does not start valid UTF-8
    /// is not a member.
    pub alphabet: Alphabet,
    /// The symbols of the members.
    pub members: Vec<u8>,
    /// The fewest members of a match; at least 1.
    pub min: u32,
    /// The most members of a match; `None` for no limit.
    pub max: Option<u32>,
}

impl ClassRepeat {
    /// The repetition that `hir` is, when it is one that this search
    /// serves better than the DFAs.
    pub(crate) fn analyze(hir: &Hir, kind: Kind) -> Result<Self, String> {
        let HirKind::Repetition(r) = hir.kind() else {
            return Err("the pattern is not one repetition".into());
        };
        let HirKind::Class(Class::Unicode(class)) = r.sub.kind() else {
            return Err("the repetition is not of one class of code points".into());
        };
        if r.min == 0 {
            return Err("the repetition can be empty".into());
        }
        let set: Vec<(u32, u32)> = class
            .ranges()
            .iter()
            .map(|r| (u32::from(r.start()), u32::from(r.end())))
            .collect();
        if set.iter().all(|&(_, hi)| hi < 0x80) {
            return Err("the class is ASCII: the DFAs step over bytes".into());
        }
        let alphabet = Alphabet::of_set(&set, matches!(kind, Kind::Bytes))?;
        let mut members: Vec<u8> = set.iter().map(|&(lo, _)| alphabet.sym(lo)).collect();
        members.sort_unstable();
        members.dedup();
        // As `codegen::accel`: a DFA jumps over a run of the code points
        // outside the class to the next byte that starts a member, or over
        // a run of members in a haystack of text, which costs less than a
        // decode for each code point.
        let first_bytes = |member: bool| -> Vec<u8> {
            alphabet
                .symbols()
                .filter(|s| members.contains(s) == member)
                .flat_map(|s| alphabet.first_bytes(s))
                .collect()
        };
        if crate::share::skips(first_bytes(true), Encoding::Code)
            || (alphabet.invalid.is_none()
                && crate::share::skips(first_bytes(false), Encoding::Code))
        {
            return Err("a DFA jumps over the runs of members or of other code points".into());
        }
        Ok(Self {
            alphabet,
            members,
            min: r.min,
            // A lazy repetition takes the fewest members that it can.
            max: if r.greedy { r.max } else { Some(r.min) },
        })
    }

    /// One-line description.
    pub(crate) fn describe(&self) -> String {
        match self.max {
            Some(n) if n == self.min => format!("{{{n}}}"),
            Some(n) => format!("{{{},{n}}}", self.min),
            None => format!("{{{},}}", self.min),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn analyze(p: &str, kind: Kind) -> Result<ClassRepeat, String> {
        let hir = regex_syntax::ParserBuilder::new()
            .utf8(matches!(kind, Kind::Text))
            .build()
            .parse(p)
            .unwrap();
        ClassRepeat::analyze(&hir, kind)
    }

    #[test]
    fn counts_come_from_the_repetition() {
        let r = analyze(r"\p{L}{8,13}", Kind::Text).unwrap();
        assert_eq!((r.min, r.max), (8, Some(13)));
        let r = analyze(r"\w+?", Kind::Text).unwrap();
        assert_eq!((r.min, r.max), (1, Some(1)));
        assert!(analyze(r"\w*", Kind::Text).is_err());
        assert!(analyze(r"(?:\w-)+", Kind::Text).is_err());
    }

    #[test]
    fn the_dfas_keep_ascii_classes_and_classes_that_they_jump_over() {
        assert!(analyze(r"[A-Za-z]{8,13}", Kind::Text).is_err());
        assert!(analyze(r".+", Kind::Text).is_err());
        assert!(analyze(r"\p{Greek}{2,}", Kind::Text).is_err());
        assert!(analyze(r"\p{Lu}{2,}", Kind::Text).is_ok());
        let r = analyze(r"\w+", Kind::Bytes).unwrap();
        assert_eq!(r.members, vec![r.alphabet.sym(u32::from('a'))]);
        assert_ne!(Some(r.members[0]), r.alphabet.invalid);
    }
}
