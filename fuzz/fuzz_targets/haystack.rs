//! Arbitrary haystacks against fixed pattern types; `regex` is the oracle.
#![no_main]
use libfuzzer_sys::fuzz_target;
use std::sync::LazyLock;
use tachyscan::bytes::Regex as _;
use tachyscan::{bytes, Regex, RegexSet};

type Groups = Vec<Vec<Option<(usize, usize)>>>;

/// `Name [groups] = pattern`: a type whose tuple field `i` holds group `i`.
/// List every group of the pattern.
macro_rules! matchers {
    ($($name:ident [$($g:tt)+] = $p:literal;)*) => {
        $(
            #[derive(Regex)]
            #[regex($p)]
            struct $name<'h>($(#[group($g)] Option<tachyscan::Match<'h>>),+);
        )*

        fn check(h: &str) {
            $({
                static UP: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new($p).unwrap());
                let ours: Groups = $name::captures_iter(h)
                    .map(|c| vec![$(c.$g.map(|m| (m.start(), m.end()))),+])
                    .collect();
                let want: Groups = UP
                    .captures_iter(h)
                    .map(|c| c.iter().map(|g| g.map(|m| (m.start(), m.end()))).collect())
                    .collect();
                assert_eq!(ours, want, "{}", $p);
                // `shortest_match` may end anywhere up to the leftmost-first end.
                match ($name::shortest_match(h), UP.find(h)) {
                    (None, None) => {}
                    (Some(e), Some(m)) => assert!(e <= m.end(), "{}", $p),
                    (a, b) => panic!("{}: shortest {a:?}, find {b:?}", $p),
                }
            })*
        }
    };
}

matchers! {
    Date[0 1 2 3] = r"(?<y>[0-9]{4})-(?<m>[0-9]{2})(?:-(?<d>[0-9]{2}))?";
    Ambig[0 1 2 3 4] = r"(a*)(a*)(b|ab)?|\b(\w+)\b";
    Lines[0 1] = r"(?mR)^(.*?)$";
    Fixed[0] = r"\A[A-Z]{2}[0-9]{4}\z";
    Lit[0] = "needle|haystack";
    Word[0 1] = r"\b(\w+)\b";
    // Tagged DFA captures: bytes, Unicode classes over code points, ASCII
    // looks.
    TdCode[0 1 2 3 4 5] = r"(a|ab)(c|bcd)(d*)|(?m)^([a-z_]+)\s*=\s*(.*?)\s*$";
    TdUnicode[0 1 2 3] = r"(\w+)@(\w+)\.(\w+)";
    TdLook[0 1 2 3] = r"(?-u:\b)(a*)(a*?)(?-u:\B)(b|ab)?";
    // DFAs over code points with Unicode and line assertions.
    CpLook[0 1 2] = r"(?m)\b{start}(\pL+)\b{end}\s*(\d*)$";
    CpCrlf[0 1 2] = r"(?mR)^(\w*)\B(é|\W)?$";
    // Inner literal searches: one literal, a forward part that runs over
    // later literals, several literals, and a class repetition that holds
    // the literal.
    InnerLong[0 1 2] = r"(\w+)@([\w@]+)\.com";
    InnerMany[0 1 2] = r"[a-z]([0-9]+)(Holmes|Watson)";
    InnerIng[0 1] = r"\s([A-Za-z]{0,12})ing";
    InnerWord[0 1] = r"(?-u)\b([a-z]+)ing\b";
    // Every match ends at the end of the haystack.
    Ends[0 1 2] = r"(\w+)(\.txt)?\z";
}

#[derive(bytes::Regex)]
#[regex(r"(?-u:[\x80-\xFF]+)|\w+|(?-u:\b)")]
struct Raw;

#[derive(RegexSet, Clone, Copy, PartialEq)]
enum Member {
    #[regex(r"\bfoo\b")]
    Foo,
    #[regex("é")]
    Accent,
    #[regex(r"[0-9]+-")]
    Number,
    #[regex(r"(?m)^b")]
    LineB,
    #[regex("")]
    Empty,
}

fuzz_target!(|data: &[u8]| {
    static UP_RAW: LazyLock<regex::bytes::Regex> =
        LazyLock::new(|| regex::bytes::Regex::new(r"(?-u:[\x80-\xFF]+)|\w+|(?-u:\b)").unwrap());
    static UP_SET: LazyLock<regex::RegexSet> = LazyLock::new(|| {
        regex::RegexSet::new([r"\bfoo\b", "é", r"[0-9]+-", r"(?m)^b", ""]).unwrap()
    });
    assert_eq!(
        Raw::find_iter(data).map(|m| m.range()).collect::<Vec<_>>(),
        UP_RAW
            .find_iter(data)
            .map(|m| m.range())
            .collect::<Vec<_>>()
    );
    let Ok(h) = std::str::from_utf8(data) else {
        return;
    };
    check(h);
    let members = [
        Member::Foo,
        Member::Accent,
        Member::Number,
        Member::LineB,
        Member::Empty,
    ];
    let a: Vec<usize> = Member::matches(h)
        .into_iter()
        .map(|m| members.iter().position(|x| *x == m).unwrap())
        .collect();
    let b: Vec<usize> = UP_SET.matches(h).into_iter().collect();
    assert_eq!(a, b);
});
