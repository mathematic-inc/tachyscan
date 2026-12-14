//! Property tests: generated haystacks, fixed matchers, `regex` as the
//! oracle. Each backend family is covered by at least one pattern.

#[macro_use]
mod common;

use common::ranges;
use proptest::prelude::*;
use tachyscan::bytes::Regex as _;
use tachyscan::{Regex, RegexSet};

/// The text of each group, as `<text>` or `-` when it did not match.
fn render<'a>(groups: impl Iterator<Item = Option<&'a str>>) -> String {
    groups
        .map(|g| g.map_or_else(|| "-".to_owned(), |t| format!("<{t}>")))
        .collect()
}

/// `regex` with the options that change results: backend options do not.
fn upstream(pattern: &str, options: &[&str]) -> regex::Regex {
    if options.contains(&"case_insensitive") {
        regex::Regex::new(&format!("(?i:{pattern})")).unwrap()
    } else {
        regex::Regex::new(pattern).unwrap()
    }
}

macro_rules! patterns {
    ($($name:ident [$($g:tt)+] = $pat:literal $(, $opt:ident = $val:literal)*;)*) => {
        $(groups!($name = $pat $(, $opt = $val)*; $($g)+);)*

        fn text_matchers_agree_on(h: &str, n: usize) -> Result<(), TestCaseError> {
            $({
                let name = stringify!($name);
                let re = upstream($pat, &[$(stringify!($opt)),*]);
                let got: Vec<_> = $name::captures_iter(h).map(|c| c.ranges()).collect();
                let want: Vec<_> = re.captures_iter(h).map(|c| ranges(&c)).collect();
                prop_assert_eq!(got, want, "{} on {:?}", name, h);
                let got = $name::replace_all(h, |c| {
                    render(c.ranges().into_iter().map(|g| g.map(|r| &h[r])))
                });
                let want = re.replace_all(h, |c: &regex::Captures<'_>| {
                    render(c.iter().map(|g| g.map(|m| m.as_str())))
                });
                prop_assert_eq!(got, want, "{} replace_all on {:?}", name, h);
                prop_assert_eq!(
                    $name::replacen(h, n, |_| "$0"),
                    re.replacen(h, n, regex::NoExpand("$0")),
                    "{} replacen {} on {:?}", name, n, h
                );
                prop_assert_eq!(
                    $name::splitn(h, n).collect::<Vec<_>>(),
                    re.splitn(h, n).collect::<Vec<_>>(),
                    "{} splitn {} on {:?}", name, n, h
                );
            })*
            Ok(())
        }
    };
}

patterns! {
    Fixed[0] = r"[A-Z]{2}-[0-9]";
    Date[0 1 2] = r"(?<y>[0-9]{4})-(?<m>[0-9]{2})";
    Ambig[0 1 2 3] = r"(a*)(a*)(b|ab)?";
    Alt[0 1] = r"foo|foobar|ba(r)?";
    Words[0 1] = r"\b(\w+)\b";
    Lines[0 1] = r"(?m)^(.*)$";
    EmptyOrA[0] = r"|a";
    Lazy[0 1 2] = r"(a+?)(b*?)";
    Fold[0] = r"é+|k", case_insensitive = true;
    Bitset[0 1 2 3] = r"(a|ab)(c|bcd)(d*)", backend = "bitset";
    Table[0] = r"[a-z]+[0-9]*", backend = "dfa-table";
    UnmatchableOrAccent[0] = r"a$b|é";
    Unmatchable[0] = r"ab$c", codepoints = "always";
    UnmatchableTable[0] = r"ab$c", backend = "dfa-table";
    UnmatchableCodePointTable[0] = r"ab$c", backend = "dfa-table", codepoints = "always";
}

#[derive(tachyscan::bytes::Regex)]
#[regex(r"(?-u:\xFF)+|[a-z]+|(?-u:\b)")]
struct Raw;

#[derive(tachyscan::bytes::Regex)]
#[regex(r"\w+")]
struct UniBytes;

macro_rules! sets {
    ($($name:ident { $($member:ident = $p:literal,)* })*) => {
        $(
            #[expect(non_snake_case, reason = "one module for each set, with its name")]
            mod $name {
                use tachyscan::RegexSet;

                #[derive(RegexSet)]
                pub(crate) enum Auto { $(#[regex($p)] $member,)* }

                /// One DFA for the members.
                #[derive(RegexSet)]
                #[regex(split = "never")]
                pub(crate) enum Never { $(#[regex($p)] $member,)* }

                /// A search for each member.
                #[derive(RegexSet)]
                #[regex(split = "always")]
                pub(crate) enum Always { $(#[regex($p)] $member,)* }
            }
        )*

        fn sets_agree_on(h: &str, start: usize) -> Result<(), TestCaseError> {
            $({
                let up = regex::RegexSet::new([$($p),*]).unwrap();
                let want: Vec<usize> = up.matches_at(h, start).into_iter().collect();
                let got = [
                    ("auto", $name::Auto::matches_at(h, start).into_iter().map(|m| m as usize).collect::<Vec<_>>(), $name::Auto::is_match_at(h, start)),
                    ("never", $name::Never::matches_at(h, start).into_iter().map(|m| m as usize).collect(), $name::Never::is_match_at(h, start)),
                    ("always", $name::Always::matches_at(h, start).into_iter().map(|m| m as usize).collect(), $name::Always::is_match_at(h, start)),
                ];
                for (split, members, any) in got {
                    prop_assert_eq!(&members, &want, "{} with split {} at {}", stringify!($name), split, start);
                    prop_assert_eq!(any, up.is_match_at(h, start), "{} with split {} at {}", stringify!($name), split, start);
                }
            })*
            Ok(())
        }
    };
}

// Each set with `split` auto, never (one DFA) and always (a search for
// each member). Mixed members: a Unicode `\b` stops the set DFA at a
// non-ASCII byte, a non-ASCII literal is reachable only through such a
// byte, and anchors and empty members take the separate searches.
sets! {
    WordAndAccent {
        Foo = r"\bfoo\b",
        Accent = "é",
        Ab = "ab",
        Number = r"[0-9]+-",
    }
    Anchors {
        StartA = r"^a",
        EndZ = r"z$",
        LineB = r"(?m)^b",
        Empty = "",
        InnerO = r"\Bo",
    }
    Folds {
        K = r"(?i)k",
        WordAccent = r"\w+é",
        Rr = "rr",
        Space = r"\s",
    }
    // A set DFA over code points: Unicode classes and `\b`, and an empty
    // member that it covers too.
    CodePoints {
        LettersAccent = r"\pL+é",
        TwoLetters = r"\b\w{2}\b",
        LineEndAccent = r"(?m)É$",
        Empty = "",
        NonWordInside = r"\W\B",
    }
}

fn text() -> impl Strategy<Value = String> {
    proptest::collection::vec(
        prop::sample::select(vec![
            'a', 'b', 'c', 'f', 'o', 'r', 'A', 'Z', '0', '9', '-', ' ', '\n', 'é', 'É', 'K',
            '\u{212A}', '_',
        ]),
        0..40,
    )
    .prop_map(|v| v.into_iter().collect())
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 2000, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn text_matchers_agree(h in text(), n in 0usize..4) {
        text_matchers_agree_on(&h, n)?;
    }

    #[test]
    fn byte_matchers_agree(h in proptest::collection::vec(prop::sample::select(vec![0u8, b'a', b'z', b' ', 0x80, 0xC3, 0xA9, 0xFF]), 0..32)) {
        let raw = regex::bytes::Regex::new(r"(?-u:\xFF)+|[a-z]+|(?-u:\b)").unwrap();
        let uni = regex::bytes::Regex::new(r"\w+").unwrap();
        let ours: Vec<_> = Raw::find_iter(&h).map(|m| m.range()).collect();
        prop_assert_eq!(ours, raw.find_iter(&h).map(|m| m.range()).collect::<Vec<_>>());
        let ours: Vec<_> = UniBytes::find_iter(&h).map(|m| m.range()).collect();
        prop_assert_eq!(ours, uni.find_iter(&h).map(|m| m.range()).collect::<Vec<_>>());
        let ours: Vec<&[u8]> = Raw::split(&h).collect();
        prop_assert_eq!(ours, raw.split(&h).collect::<Vec<_>>());
    }

    #[test]
    fn start_offsets_agree(h in text(), pick in 0usize..41) {
        let start = (0..=h.len()).filter(|&i| h.is_char_boundary(i)).nth(pick).unwrap_or(h.len());
        let re = regex::Regex::new(r"\b(\w+)\b").unwrap();
        prop_assert_eq!(Words::find_at(&h, start).map(|m| m.range()), re.find_at(&h, start).map(|m| m.range()));
        prop_assert_eq!(Words::shortest_match_at(&h, start), re.shortest_match_at(&h, start));
    }

    #[test]
    fn sets_agree(h in text(), pick in 0usize..41) {
        // Every offset, inside a code point too.
        sets_agree_on(&h, pick.min(h.len()))?;
    }
}
