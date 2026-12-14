//! Tests built to break the technique that each names. Upstream `regex`
//! 1.13.2 is the oracle.

#[macro_use]
mod common;

use common::{byte_ranges, ranges};
use tachyscan::{bytes, Regex};

/// 2^21 DFA states: over the DFA budget, so the bit-set automaton runs.
#[derive(Regex)]
#[regex(r"\A[ab]*a[ab]{20}\z")]
struct Exp;

// No forward DFA: which branch wins is known only at the end of a run.
groups!(ExpFar = r"([ab]*a[ab]{20})c|([ab]*)(d)", tdfa = false; 0 1 2 3);

/// Small enough for a DFA.
#[derive(Regex)]
#[regex(r"\A[ab]*a[ab]{4}\z")]
struct ExpSmall;

groups!(Ambig = r"(a*)(a*)(b|a*b)"; 0 1 2 3);
groups!(Nested = r"((a)|(b))+"; 0 1 2 3);

#[derive(Regex)]
#[regex(r"(?m)^\w+")]
struct LineStart;

#[derive(Regex)]
#[regex(r"(?i)k+s")]
struct Fold;

#[derive(Regex)]
#[regex(r".*[^A-Z]|[A-Z]")]
struct Quad;

#[derive(Regex)]
#[regex("needle")]
struct Accel;

#[derive(Regex)]
#[regex("needle", accelerate = false)]
struct AccelOff;

/// A pattern type and its twin with `accelerate = false`.
macro_rules! accel_pair {
    ($derive:path, $on:ident, $off:ident, $pat:literal) => {
        #[derive($derive)]
        #[regex($pat)]
        struct $on;

        #[derive($derive)]
        #[regex($pat, accelerate = false)]
        struct $off;
    };
}

// Self-loops with more than three bytes that leave, all rare: a byte-set
// search jumps out of them.
accel_pair!(Regex, SetText, SetTextOff, r#""[^"<>&]*""#);
accel_pair!(Regex, SetTextMatch, SetTextMatchOff, r#"x[^"<>&]*"#);
accel_pair!(Regex, SetTextWide, SetTextWideOff, r#""[^"<>&é]*""#);
accel_pair!(bytes::Regex, SetBytes, SetBytesOff, r#"(?-u)"[^"<>&]*""#);
accel_pair!(
    bytes::Regex,
    SetBytesMatch,
    SetBytesMatchOff,
    r#"(?-u)x[^"<>&]*"#
);
accel_pair!(
    bytes::Regex,
    SetBlocks,
    SetBlocksOff,
    r#"(?-u)\A[a-z]+=[^"<>&;]*;"#
);
accel_pair!(
    bytes::Regex,
    SetBlocksMatch,
    SetBlocksMatchOff,
    r#"(?-u)\A[a-z]+=[^"<>&;]*"#
);

// A match state with two bytes that leave: `memchr2` jumps out of it.
accel_pair!(bytes::Regex, MemchrMatch, MemchrMatchOff, r#"(?-u)x[^"<]*"#);

// The reverse search jumps back with `memrchr2` over `=` and `\n`, then
// with `memrchr` over `\n` from a match state.
accel_pair!(bytes::Regex, RevLine, RevLineOff, r"(?-u).*.*=.*");

/// `accel_pair!` for static tables, whose start state jumps to the next
/// capital letter: over bytes, and over code points for a Unicode `\s`.
macro_rules! table_pair {
    ($derive:path, $on:ident, $off:ident, $pat:literal $(, $k:ident = $v:literal)*) => {
        #[derive($derive)]
        #[regex($pat, backend = "dfa-table" $(, $k = $v)*)]
        struct $on;

        #[derive($derive)]
        #[regex($pat, backend = "dfa-table", accelerate = false $(, $k = $v)*)]
        struct $off;
    };
}

table_pair!(
    bytes::Regex,
    TableBytes,
    TableBytesOff,
    r"(?-u)(?:[A-Z][a-z]+\s*){2,4}"
);
table_pair!(
    Regex,
    TableCp,
    TableCpOff,
    r"(?:[A-Z][a-z]+\s*){2,4}",
    codepoints = "always"
);
table_pair!(
    bytes::Regex,
    TableCpBytes,
    TableCpBytesOff,
    r"(?:[A-Z][a-z]+\s*){2,4}",
    codepoints = "always"
);

// Match states of static tables that jump out of their self-loops: with
// `memchr2`, and with a byte-set search. Each jump marks the end of its run.
table_pair!(
    bytes::Regex,
    TableMatchRun,
    TableMatchRunOff,
    r"(?-u)[a-z]+=[^\n;]*"
);
table_pair!(
    bytes::Regex,
    TableMatchSet,
    TableMatchSetOff,
    r#"(?-u)[a-z]+=[^"<>&\n]*"#
);

// DFAs of at most 16 states with no jump: the shuffle DFA steps them. The twins
// are DFA code.
#[derive(Regex)]
#[regex(r"(?-u)\b[a-z]+ing\b")]
struct ShuffleDfaIng;

#[derive(Regex)]
#[regex(r"(?-u)\b[a-z]+ing\b", backend = "dfa-code")]
struct ShuffleDfaIngCode;

#[derive(Regex)]
#[regex(r"\A(?:ab)+\z")]
struct ShuffleDfaAb;

#[derive(Regex)]
#[regex(r"\A(?:ab)+\z", backend = "dfa-code")]
struct ShuffleDfaAbCode;

#[derive(Regex)]
#[regex(r"\b\w\b")]
struct WordB;

#[derive(Regex)]
#[regex(r"(?mR)^x$")]
struct Crlf;

/// The forward part can run over later `@`s: each candidate's forward scan
/// reaches the end.
#[derive(Regex)]
#[regex(r"\w+@[\w@]+\.com")]
struct InnerLong;

#[derive(Regex)]
#[regex(r"[a-z][0-9]+(?:Holmes|Watson)")]
struct InnerMany;

/// The inner literal search over a shuffle DFA, which writes where it
/// stopped too.
#[derive(Regex)]
#[regex(r"(?-u)[a-z]{2}@[a-z@.]+!")]
struct InnerShuffle;

/// Assertions and one class repetition before the literal, which the class
/// can hold: a candidate inside a word reaches back to its start.
#[derive(Regex)]
#[regex(r"(?-u)\b[a-z]+ing\b")]
struct InnerRun;

/// The bounded repetition can hold the suffix literals `.0` to `.9`.
#[derive(Regex)]
#[regex(r"(?-u)\b[0-9]{1,3}\.[0-9]{1,3}\b")]
struct InnerBounded;

/// The class holds every byte of the literal `@x`.
#[derive(Regex)]
#[regex(r"[a-z@]+@x")]
struct InnerClassHoldsLiteral;

/// An assertion after the repetition, at the candidate.
#[derive(Regex)]
#[regex(r"[a-z@]+\B@x")]
struct InnerAssertionAfter;

/// A bounded repetition that holds the literal and no assertion: the
/// reverse scan from a candidate can find a start too far back to match.
#[derive(Regex)]
#[regex(r"[a-z]{2,4}ab")]
struct InnerBoundedHoldsLiteral;

/// The prefix literals are the matches. `Samwise` comes before `Sam`;
/// `Sam` comes before `Samwise`; `a` candidates without a `b` fail.
#[derive(Regex)]
#[regex("Samwise|Sam|Gamgee|Gollum")]
struct LiteralsLongFirst;

#[derive(Regex)]
#[regex("Sam|Samwise|wise")]
struct LiteralsShortFirst;

#[derive(Regex)]
#[regex("ab|b|abc")]
struct LiteralsFailing;

#[derive(Regex)]
#[regex("(?i)ab|cd")]
struct LiteralsFold;

// A byte matcher with Unicode classes, raw bytes and no DFA: the bit-set
// automaton reads the bytes and the code points together.
byte_groups!(Mixed = r"\b(\w+)(?-u:\xFF)?(\w*?)(€|(?-u:[\x80-\xFF]))", dfa_size_limit = 1, tdfa = false; 0 1 2 3);

/// Forward DFAs with no state that jumps: each step reads four bytes, and
/// the last bytes step one at a time. Here every match ends at the end of
/// the haystack.
#[derive(Regex)]
#[regex(
    r"\A(?:(?:25[0-5]|2[0-4][0-9]|1[0-9]{2}|[1-9]?[0-9])\.){3}(?:25[0-5]|2[0-4][0-9]|1[0-9]{2}|[1-9]?[0-9])\z"
)]
struct StrideIpv4;

#[derive(Regex)]
#[regex(r"\A(?:jan|feb|mar)-[0-9]{1,2}$")]
struct StrideMonth;

#[derive(bytes::Regex)]
#[regex(r"(?-u)\A(?:\xFF[0-9]|[a-c]){1,4}\z")]
struct StrideBytes;

/// Unanchored searches whose matches end at any byte of a step.
#[derive(Regex)]
#[regex(r"(?-u)(?:ab|c)+[0-9]?", dfa_stride = 4, accelerate = false)]
struct StrideRepeat;

#[derive(Regex)]
#[regex(r"(?-u)[a-c]*[0-9][a-c]", dfa_stride = 4, accelerate = false)]
struct StrideMiddle;

fn strings(alphabet: &[char], max_len: usize) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut layer = vec![String::new()];
    for _ in 0..max_len {
        let mut next = Vec::new();
        for s in &layer {
            for &c in alphabet {
                next.push(format!("{s}{c}"));
            }
        }
        out.extend(next.iter().cloned());
        layer = next;
    }
    out
}

#[test]
fn exponential_dfa_family_uses_bounded_fallback() {
    let re = regex::Regex::new(r"\A[ab]*a[ab]{20}\z").unwrap();
    let small = regex::Regex::new(r"\A[ab]*a[ab]{4}\z").unwrap();
    for s in strings(&['a', 'b'], 10) {
        assert_eq!(ExpSmall::is_match(&s), small.is_match(&s), "{s:?}");
    }
    let mut x = 0x2545_F491_4F6C_DD1D_u64;
    for _ in 0..2000 {
        let len = 18 + (x % 10) as usize;
        let s: String = (0..len)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                if x & 1 == 0 {
                    'a'
                } else {
                    'b'
                }
            })
            .collect();
        assert_eq!(Exp::is_match(&s), re.is_match(&s), "{s:?}");
    }
}

fn want(re: &regex::Regex, h: &str) -> Option<Vec<Option<std::ops::Range<usize>>>> {
    re.captures(h).map(|c| ranges(&c))
}

/// The leftmost-first choice at the start of a long run waits for the byte
/// after it, so the bit-set walk's window grows past a block of 4,096 bytes.
#[test]
fn exponential_dfa_family_decides_far_choices() {
    let re = regex::Regex::new(r"([ab]*a[ab]{20})c|([ab]*)(d)").unwrap();
    for n in [10usize, 40, 100, 3000, 9000] {
        for end in ["c", "d", "", "cd", "dc"] {
            for prefix in ["", "x", "ab "] {
                let h = format!("{prefix}{}{end}", "ab".repeat(n));
                assert_eq!(
                    ExpFar::captures(&h).map(|c| c.ranges()),
                    want(&re, &h),
                    "{n} {end:?} {prefix:?}"
                );
                let spans: Vec<_> = ExpFar::find_iter(&h).map(|m| m.range()).collect();
                let up: Vec<_> = re.find_iter(&h).map(|m| m.range()).collect();
                assert_eq!(spans, up, "{n} {end:?} {prefix:?}");
            }
        }
    }
}

/// Every start offset of every short haystack, valid UTF-8 or not, and
/// runs past a block.
#[test]
fn byte_matcher_reads_bytes_and_code_points_together() {
    let re = regex::bytes::Regex::new(r"\b(\w+)(?-u:\xFF)?(\w*?)(€|(?-u:[\x80-\xFF]))").unwrap();
    let parts: [&[u8]; 7] = [
        b"a",
        b" ",
        "é".as_bytes(),
        "€".as_bytes(),
        b"\xFF",
        b"\xC3",
        b"\xE2\x82",
    ];
    let mut hays: Vec<Vec<u8>> = vec![Vec::new()];
    let mut layer = hays.clone();
    for _ in 0..4 {
        layer = layer
            .iter()
            .flat_map(|h| parts.iter().map(move |p| [h.as_slice(), p].concat()))
            .collect();
        hays.extend(layer.iter().cloned());
    }
    for n in [100usize, 5000] {
        hays.push(["é".repeat(n).as_bytes(), b"\xFF"].concat());
        hays.push(["a".repeat(n).as_bytes(), "€".as_bytes()].concat());
    }
    for h in &hays {
        let starts: Vec<usize> = if h.len() > 100 {
            vec![0, 1, h.len() / 2]
        } else {
            (0..=h.len()).collect()
        };
        for s in starts {
            let got = <Mixed<'_> as bytes::Regex>::captures_at(h, s).map(|c| c.ranges());
            assert_eq!(
                got,
                re.captures_at(h, s).map(|c| byte_ranges(&c)),
                "{h:?} at {s}"
            );
        }
        let got: Vec<_> = <Mixed<'_> as bytes::Regex>::find_iter(h)
            .map(|m| m.range())
            .collect();
        let up: Vec<_> = re.find_iter(h).map(|m| m.range()).collect();
        assert_eq!(got, up, "{h:?}");
    }
}

// 40 groups: 80 capture tags, more than one 64-bit word.
groups!(Wide = r"(a+)(z)?|(b+)(z)?|(c+)(z)?|(d+)(z)?|(e+)(z)?|(f+)(z)?|(g+)(z)?|(h+)(z)?|(i+)(z)?|(j+)(z)?|(k+)(z)?|(l+)(z)?|(m+)(z)?|(n+)(z)?|(o+)(z)?|(p+)(z)?|(q+)(z)?|(r+)(z)?|(s+)(z)?|(t+)(z)?", backend = "tdfa"; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40);

#[test]
fn a_tagged_dfa_tracks_more_than_64_tags() {
    let up = regex::Regex::new(<Wide<'_> as Regex>::PATTERN).unwrap();
    for h in strings(&['a', 'b', 't', 'z', 'x'], 5) {
        let got: Vec<_> = Wide::captures_iter(&h).map(|c| c.ranges()).collect();
        let want: Vec<_> = up
            .captures_iter(&h)
            .map(|c| c.iter().map(|m| m.map(|m| m.range())).collect::<Vec<_>>())
            .collect();
        assert_eq!(got, want, "{h:?}");
    }
}

groups!(Fields = r"^([a-c]+);([^;]*);(a*)(a*b)?$"; 0 1 2 3 4);

#[test]
fn anchored_spans_start_at_the_search_start() {
    let up = regex::Regex::new(<Fields<'_> as Regex>::PATTERN).unwrap();
    for h in strings(&['a', 'b', ';', '\n'], 7) {
        for at in 0..=h.len() {
            let got = Fields::captures_at(&h, at).map(|c| c.ranges());
            let want = up
                .captures_at(&h, at)
                .map(|c| c.iter().map(|m| m.map(|m| m.range())).collect::<Vec<_>>());
            assert_eq!(got, want, "{h:?} {at}");
        }
    }
}

// Negated classes keep the walks over bytes, where they jump.
groups!(TdfaLines = r"(?m)^([^ \n]+) ?([^\n]*?)$", backend = "tdfa"; 0 1 2);
groups!(TdfaCrlf = r"(?mR)^([^_\r\n]*)(_?)$", backend = "tdfa"; 0 1 2);
groups!(TdfaWords = r"(?-u:\b)([^ \n]+)(?-u:\b) ?([^\n]*)", backend = "tdfa"; 0 1 2);
groups!(TdfaAnchors = r"^([^ ]*) (.*?)(_*)$", backend = "tdfa"; 0 1 2 3);
// Every match starts at the search start. Only some, or none, end at `\z`.
groups!(TdfaOneEnd = r"^([^ ]*) (.*?)$|^(a*)(_*?)", backend = "tdfa"; 0 1 2 3 4);
groups!(TdfaNoEnd = r"^([^ ]*) (.*?)(_*?)", backend = "tdfa"; 0 1 2 3);
// Every match is the whole haystack: the tagged DFA alone walks it, over
// code points here.
groups!(TdfaWhole = r"\A(?<site>[A-Z]{2})-(?<seq>[0-9]+)(?:/(?<part>[a-z]*))?\z", codepoints = "always"; 0 1 2 3);
// Over bytes, the loop of `[^_]*?` leaves only at `_`: a `memchr` jump.
byte_groups!(TdfaBytes = r"(?-u)^([^ ]*) ([^_]*?)(_*)$", backend = "tdfa"; 0 1 2 3);

/// Each kind of assertion, and the runs that the walk jumps over.
#[test]
fn tagged_dfa_assertions_and_jumps_match_upstream() {
    let ups: Vec<regex::Regex> = [
        <TdfaLines<'_> as Regex>::PATTERN,
        <TdfaCrlf<'_> as Regex>::PATTERN,
        <TdfaWords<'_> as Regex>::PATTERN,
        <TdfaAnchors<'_> as Regex>::PATTERN,
        <TdfaOneEnd<'_> as Regex>::PATTERN,
        <TdfaNoEnd<'_> as Regex>::PATTERN,
    ]
    .iter()
    .map(|p| regex::Regex::new(p).unwrap())
    .collect();
    let bytes_up = regex::bytes::Regex::new(<TdfaBytes<'_> as bytes::Regex>::PATTERN).unwrap();
    let want = |re: &regex::Regex, h: &str, at: usize| {
        re.captures_at(h, at)
            .map(|c| c.iter().map(|m| m.map(|m| m.range())).collect::<Vec<_>>())
    };
    for h in strings(&['a', '_', ' ', '\n', '\r'], 6) {
        for at in 0..=h.len() {
            let got = [
                TdfaLines::captures_at(&h, at).map(|c| c.ranges()),
                TdfaCrlf::captures_at(&h, at).map(|c| c.ranges()),
                TdfaWords::captures_at(&h, at).map(|c| c.ranges()),
                TdfaAnchors::captures_at(&h, at).map(|c| c.ranges()),
                TdfaOneEnd::captures_at(&h, at).map(|c| c.ranges()),
                TdfaNoEnd::captures_at(&h, at).map(|c| c.ranges()),
            ];
            for (g, re) in got.iter().zip(&ups) {
                assert_eq!(*g, want(re, &h, at), "{re} {h:?} {at}");
            }
            assert_eq!(
                <TdfaBytes<'_> as bytes::Regex>::captures_at(h.as_bytes(), at).map(|c| c.ranges()),
                bytes_up
                    .captures_at(h.as_bytes(), at)
                    .map(|c| byte_ranges(&c)),
                "{h:?} {at}"
            );
        }
    }
}

/// A search from any offset but 0, inside a code point too, finds no match
/// of a pattern whose matches are the whole haystack.
#[test]
fn whole_haystack_captures_from_each_offset() {
    let up = regex::Regex::new(<TdfaWhole<'_> as Regex>::PATTERN).unwrap();
    for h in strings(&['A', '-', '1', '/', 'a', 'é'], 6) {
        for at in 0..=h.len() {
            let want = up
                .captures_at(&h, at)
                .map(|c| c.iter().map(|m| m.map(|m| m.range())).collect::<Vec<_>>());
            assert_eq!(
                TdfaWhole::captures_at(&h, at).map(|c| c.ranges()),
                want,
                "{h:?} {at}"
            );
        }
    }
}

/// `accel_pair!` for `structured = false`, which turns the search for runs
/// of one class off.
macro_rules! repeat_pair {
    ($derive:path, $on:ident, $off:ident, $pat:literal) => {
        #[derive($derive)]
        #[regex($pat)]
        struct $on;

        #[derive($derive)]
        #[regex($pat, structured = false)]
        struct $off;
    };
}

repeat_pair!(Regex, RepLetters, RepLettersOff, r"\p{L}{2,3}");
repeat_pair!(Regex, RepWords, RepWordsOff, r"\w+");
repeat_pair!(Regex, RepLazy, RepLazyOff, r"\p{L}{2,}?");
repeat_pair!(bytes::Regex, RepBytes, RepBytesOff, r"\p{L}{2,}");

/// Runs that are too short, runs cut at the most members, code points of
/// two and three bytes, starts inside a code point, and invalid UTF-8.
#[test]
fn class_repeats_count_runs_as_upstream() {
    macro_rules! check {
        ($tr:path, $on:ident, $off:ident, $up:expr, $h:expr) => {{
            let (h, up) = ($h, &$up);
            let a: Vec<_> = <$on as $tr>::find_iter(h).map(|m| m.range()).collect();
            let c: Vec<_> = up.find_iter(h).map(|m| m.range()).collect();
            assert_eq!(a, c, "{} {h:?}", stringify!($on));
            for at in 0..=h.len() {
                assert_eq!(
                    <$on as $tr>::find_at(h, at).map(|m| m.range()),
                    up.find_at(h, at).map(|m| m.range()),
                    "{} {h:?} {at}",
                    stringify!($on)
                );
                assert_eq!(<$on as $tr>::is_match_at(h, at), up.is_match_at(h, at));
                assert_eq!(
                    <$on as $tr>::shortest_match_at(h, at),
                    <$off as $tr>::shortest_match_at(h, at),
                    "{} {h:?} {at}",
                    stringify!($on)
                );
            }
        }};
    }
    let text = |p| regex::Regex::new(p).unwrap();
    let byte = |p| regex::bytes::Regex::new(p).unwrap();
    let (letters, words, lazy) = (
        text(<RepLetters as Regex>::PATTERN),
        text(<RepWords as Regex>::PATTERN),
        text(<RepLazy as Regex>::PATTERN),
    );
    let bytes_letters = byte(<RepBytes as bytes::Regex>::PATTERN);
    for h in strings(&['a', 'b', 'é', '中', '1', ' '], 5) {
        check!(Regex, RepLetters, RepLettersOff, letters, h.as_str());
        check!(Regex, RepWords, RepWordsOff, words, h.as_str());
        check!(Regex, RepLazy, RepLazyOff, lazy, h.as_str());
        let mid = h.len() / 2;
        for bad in [&b"\xFF"[..], b"\xC3", b"\xE4\xB8"] {
            let mut hb = h.as_bytes().to_vec();
            hb.splice(mid..mid, bad.iter().copied());
            check!(
                bytes::Regex,
                RepBytes,
                RepBytesOff,
                bytes_letters,
                hb.as_slice()
            );
        }
    }
}

#[test]
fn ambiguous_and_repeated_captures_follow_leftmost_first() {
    let (ambig, nested) = (
        regex::Regex::new(r"(a*)(a*)(b|a*b)").unwrap(),
        regex::Regex::new(r"((a)|(b))+").unwrap(),
    );
    for h in strings(&['a', 'b', 'c'], 6) {
        assert_eq!(
            Ambig::captures(&h).map(|c| c.ranges()),
            want(&ambig, &h),
            "{h:?}"
        );
        assert_eq!(
            Nested::captures(&h).map(|c| c.ranges()),
            want(&nested, &h),
            "{h:?}"
        );
    }
}

#[test]
fn search_context_at_start_offsets() {
    let line = regex::Regex::new(r"(?m)^\w+").unwrap();
    let word = regex::Regex::new(r"\b\w\b").unwrap();
    let crlf = regex::Regex::new(r"(?mR)^x$").unwrap();
    for h in ["ab\ncd", "a b\r\nx\r\n", "é x\nyz", "\r\nx\r\n", "xx x"] {
        for start in 0..=h.len() {
            if !h.is_char_boundary(start) {
                continue;
            }
            let span = |m: Option<regex::Match<'_>>| m.map(|m| (m.start(), m.end()));
            assert_eq!(
                LineStart::find_at(h, start).map(|m| (m.start(), m.end())),
                span(line.find_at(h, start)),
                "{h:?} {start}"
            );
            assert_eq!(
                WordB::find_at(h, start).map(|m| (m.start(), m.end())),
                span(word.find_at(h, start)),
                "{h:?} {start}"
            );
            assert_eq!(
                Crlf::find_at(h, start).map(|m| (m.start(), m.end())),
                span(crlf.find_at(h, start)),
                "{h:?} {start}"
            );
        }
    }
}

#[test]
fn unicode_simple_case_folding() {
    let re = regex::Regex::new(r"(?i)k+s").unwrap();
    // U+212A KELVIN SIGN folds to k; U+017F LONG S folds to s.
    for h in [
        "kKs",
        "\u{212A}s",
        "k\u{17F}",
        "K\u{212A}\u{17F}x",
        "ks\u{212A}",
    ] {
        assert_eq!(
            Fold::find(h).map(|m| m.range()),
            re.find(h).map(|m| m.range()),
            "{h:?}"
        );
    }
}

#[test]
fn simd_acceleration_agrees_across_chunk_boundaries() {
    for len in [0usize, 1, 15, 16, 17, 31, 32, 33, 63, 64, 65, 200] {
        for at in [0, len / 2, len.saturating_sub(6)] {
            let mut h = "x".repeat(len);
            if at + 6 <= len {
                h.replace_range(at..at + 6, "needle");
            }
            h.push_str("needl");
            let a: Vec<_> = Accel::find_iter(&h).map(|m| m.range()).collect();
            let b: Vec<_> = AccelOff::find_iter(&h).map(|m| m.range()).collect();
            let c: Vec<_> = h
                .match_indices("needle")
                .map(|(i, n)| i..i + n.len())
                .collect();
            assert_eq!((&a, &b), (&c, &c), "len {len} at {at}");
        }
    }
}

#[test]
fn self_loop_jumps_agree_across_chunk_boundaries() {
    macro_rules! check {
        ($tr:path, $on:ident, $off:ident, $up:expr, $h:expr) => {{
            let (h, up) = ($h, &$up);
            let a: Vec<_> = <$on as $tr>::find_iter(h).map(|m| m.range()).collect();
            let b: Vec<_> = <$off as $tr>::find_iter(h).map(|m| m.range()).collect();
            let c: Vec<_> = up.find_iter(h).map(|m| m.range()).collect();
            assert_eq!((&a, &b), (&c, &c), "{} {h:?}", stringify!($on));
            assert_eq!(<$on as $tr>::is_match(h), up.is_match(h), "{h:?}");
            assert_eq!(
                <$on as $tr>::shortest_match(h),
                <$off as $tr>::shortest_match(h),
                "{h:?}"
            );
        }};
    }
    let text = |p| regex::Regex::new(p).unwrap();
    let byte = |p| regex::bytes::Regex::new(p).unwrap();
    let (set_text, set_text_match, set_text_wide) = (
        text(<SetText as Regex>::PATTERN),
        text(<SetTextMatch as Regex>::PATTERN),
        text(<SetTextWide as Regex>::PATTERN),
    );
    let (set_bytes, set_bytes_match, set_blocks, set_blocks_match) = (
        byte(<SetBytes as bytes::Regex>::PATTERN),
        byte(<SetBytesMatch as bytes::Regex>::PATTERN),
        byte(<SetBlocks as bytes::Regex>::PATTERN),
        byte(<SetBlocksMatch as bytes::Regex>::PATTERN),
    );
    let memchr_match = byte(<MemchrMatch as bytes::Regex>::PATTERN);
    let rev_line = byte(<RevLine as bytes::Regex>::PATTERN);
    // Runs of letters and spaces, with non-ASCII text in them, whose ends
    // fall at every place in the 16-byte blocks of the search.
    let parts = ["\"", "<", ">", "&", ";", "=", "x", "é", "—", "\n"];
    let mut seed = 0x2545_F491_u32;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    for case in 0..600 {
        let mut h = String::from(if case % 2 == 0 { "key=" } else { "" });
        let len = next() % 160;
        while h.len() < len as usize {
            let r = next() % 100;
            h.push_str(match r {
                0..=44 => "a",
                45..=79 => " ",
                80..=89 => "b",
                _ => parts[(r % 10) as usize],
            });
        }
        let h = h.as_str();
        check!(Regex, SetText, SetTextOff, set_text, h);
        check!(Regex, SetTextMatch, SetTextMatchOff, set_text_match, h);
        check!(Regex, SetTextWide, SetTextWideOff, set_text_wide, h);
        let mut hb = h.as_bytes().to_vec();
        if case % 3 == 0 {
            hb.insert(hb.len() / 2, 0xFF);
        }
        let hb = hb.as_slice();
        check!(bytes::Regex, SetBytes, SetBytesOff, set_bytes, hb);
        check!(bytes::Regex, MemchrMatch, MemchrMatchOff, memchr_match, hb);
        check!(bytes::Regex, RevLine, RevLineOff, rev_line, hb);
        check!(
            bytes::Regex,
            SetBytesMatch,
            SetBytesMatchOff,
            set_bytes_match,
            hb
        );
        check!(bytes::Regex, SetBlocks, SetBlocksOff, set_blocks, hb);
        check!(
            bytes::Regex,
            SetBlocksMatch,
            SetBlocksMatchOff,
            set_blocks_match,
            hb
        );
    }
}

// Text matchers whose byte DFAs jump over whole code points in the string
// and in the rest of a line. In `QuotedExceptBytes`, three code points
// leave the string, so its jumps stop at each byte from 0x80.
#[derive(Regex)]
#[regex(r#""[^"]*""#, codepoints = "never")]
struct QuotedBytes;

#[derive(Regex)]
#[regex(r#""[^"]*""#, codepoints = "never", accelerate = false)]
struct QuotedBytesOff;

#[derive(Regex)]
#[regex(r#""[^"\x{7FF}\x{FFFF}\x{10000}]*""#, codepoints = "never")]
struct QuotedExceptBytes;

#[derive(Regex)]
#[regex(
    r#""[^"\x{7FF}\x{FFFF}\x{10000}]*""#,
    codepoints = "never",
    accelerate = false
)]
struct QuotedExceptBytesOff;

#[derive(Regex)]
#[regex(r"(?m)^([a-z_]+)\s*=\s*(.*?)\s*$", codepoints = "never")]
struct ConfigBytes;

#[derive(Regex)]
#[regex(
    r"(?m)^([a-z_]+)\s*=\s*(.*?)\s*$",
    codepoints = "never",
    accelerate = false
)]
struct ConfigBytesOff;

#[test]
fn text_jumps_step_over_code_points_from_each_start() {
    macro_rules! check {
        ($on:ident, $off:ident, $up:expr, $h:expr, $at:expr) => {{
            let (h, at) = ($h, $at);
            let a = $on::find_at(h, at).map(|m| m.range());
            let b = $off::find_at(h, at).map(|m| m.range());
            let c = $up.find_at(h, at).map(|m| m.range());
            assert_eq!((&a, &b), (&c, &c), "{} {h:?} at {at}", stringify!($on));
            assert_eq!($on::is_match_at(h, at), c.is_some(), "{h:?} at {at}");
        }};
    }
    let quoted = regex::Regex::new(<QuotedBytes as Regex>::PATTERN).unwrap();
    let except = regex::Regex::new(<QuotedExceptBytes as Regex>::PATTERN).unwrap();
    let config = regex::Regex::new(<ConfigBytes as Regex>::PATTERN).unwrap();
    // The first and last code point of each kind of well-formed UTF-8
    // sequence (Unicode table 3-7), and a space above ASCII.
    let parts = [
        "\"",
        "\n",
        "=",
        " ",
        "a",
        "\u{80}",
        "\u{7FF}",
        "\u{800}",
        "\u{FFF}",
        "\u{1000}",
        "\u{CFFF}",
        "\u{D000}",
        "\u{D7FF}",
        "\u{E000}",
        "\u{FFFF}",
        "\u{10000}",
        "\u{3FFFF}",
        "\u{40000}",
        "\u{FFFFF}",
        "\u{100000}",
        "\u{10FFFF}",
        "\u{2003}",
    ];
    let mut seed = 0x9E37_79B9_u32;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    for case in 0..300 {
        let mut h = String::from(if case % 2 == 0 { "key = \"" } else { "" });
        let len = next() % 120;
        while h.len() < len as usize {
            let r = next() as usize;
            h.push_str(if r % 4 == 0 {
                "a"
            } else {
                parts[r / 4 % parts.len()]
            });
        }
        for at in 0..=h.len() {
            check!(QuotedBytes, QuotedBytesOff, quoted, &h, at);
            check!(QuotedExceptBytes, QuotedExceptBytesOff, except, &h, at);
            check!(ConfigBytes, ConfigBytesOff, config, &h, at);
        }
    }
}

#[test]
fn table_start_jumps_agree_with_regex() {
    macro_rules! check {
        ($tr:path, $on:ident, $off:ident, $up:expr, $h:expr) => {{
            let (h, up) = ($h, &$up);
            let a: Vec<_> = <$on as $tr>::find_iter(h).map(|m| m.range()).collect();
            let b: Vec<_> = <$off as $tr>::find_iter(h).map(|m| m.range()).collect();
            let c: Vec<_> = up.find_iter(h).map(|m| m.range()).collect();
            assert_eq!((&a, &b), (&c, &c), "{} {h:?}", stringify!($on));
            assert_eq!(<$on as $tr>::is_match(h), up.is_match(h), "{h:?}");
        }};
    }
    let up_bytes = regex::bytes::Regex::new(<TableBytes as bytes::Regex>::PATTERN).unwrap();
    let up_cp = regex::Regex::new(<TableCp as Regex>::PATTERN).unwrap();
    let up_cp_bytes = regex::bytes::Regex::new(<TableCpBytes as bytes::Regex>::PATTERN).unwrap();
    let parts = ["Ab", "Cde", "xyz", "q", " ", "\u{a0}", "é", "Éa", "\n", "Z"];
    let mut seed = 0x1357_9BDF_u32;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    for _ in 0..800 {
        let len = next() % 120;
        let mut h = String::new();
        while h.len() < len as usize {
            h.push_str(parts[(next() % 10) as usize]);
        }
        check!(Regex, TableCp, TableCpOff, up_cp, h.as_str());
        let mut hb = h.into_bytes();
        check!(
            bytes::Regex,
            TableBytes,
            TableBytesOff,
            up_bytes,
            hb.as_slice()
        );
        if !hb.is_empty() {
            let i = next() as usize % hb.len();
            hb.insert(i, 0xFF);
        }
        check!(
            bytes::Regex,
            TableCpBytes,
            TableCpBytesOff,
            up_cp_bytes,
            hb.as_slice()
        );
    }
}

#[test]
fn table_match_states_jump_to_the_end_of_their_runs() {
    let run = regex::bytes::Regex::new(<TableMatchRun as bytes::Regex>::PATTERN).unwrap();
    let set = regex::bytes::Regex::new(<TableMatchSet as bytes::Regex>::PATTERN).unwrap();
    let parts = ["ab", "=", "x=", ";", "\n", " ", "<", "\"", "q", "\u{e9}"];
    let mut seed = 0x2468_ACE1_u32;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    for _ in 0..800 {
        let len = next() % 120;
        let mut h = Vec::new();
        while h.len() < len as usize {
            h.extend_from_slice(parts[(next() % 10) as usize].as_bytes());
        }
        let h = h.as_slice();
        let want: Vec<_> = run.find_iter(h).map(|m| m.range()).collect();
        let on: Vec<_> = <TableMatchRun as bytes::Regex>::find_iter(h)
            .map(|m| m.range())
            .collect();
        let off: Vec<_> = <TableMatchRunOff as bytes::Regex>::find_iter(h)
            .map(|m| m.range())
            .collect();
        assert_eq!((&on, &off), (&want, &want), "{h:?}");
        let want: Vec<_> = set.find_iter(h).map(|m| m.range()).collect();
        let on: Vec<_> = <TableMatchSet as bytes::Regex>::find_iter(h)
            .map(|m| m.range())
            .collect();
        let off: Vec<_> = <TableMatchSetOff as bytes::Regex>::find_iter(h)
            .map(|m| m.range())
            .collect();
        assert_eq!((&on, &off), (&want, &want), "{h:?}");
    }
}

#[test]
fn shuffle_steps_agree_with_dfa_code() {
    let ing = regex::Regex::new(<ShuffleDfaIng as Regex>::PATTERN).unwrap();
    let ab = regex::Regex::new(<ShuffleDfaAb as Regex>::PATTERN).unwrap();
    let parts = ["ing", "in", "g", "sing", "a", "b", "ab", " ", ".", "Ing"];
    let mut seed = 0x0BAD_5EED_u32;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    for _ in 0..1500 {
        let mut h = String::new();
        for _ in 0..next() % 14 {
            h.push_str(parts[(next() % 10) as usize]);
        }
        let h = h.as_str();
        for start in 0..=h.len() {
            let r = |m: Option<tachyscan::Match<'_>>| m.map(|m| m.range());
            assert_eq!(
                (
                    r(ShuffleDfaIng::find_at(h, start)),
                    r(ShuffleDfaIngCode::find_at(h, start))
                ),
                (
                    ing.find_at(h, start).map(|m| m.range()),
                    ing.find_at(h, start).map(|m| m.range())
                ),
                "{h:?} from {start}"
            );
            assert_eq!(
                ShuffleDfaIng::shortest_match_at(h, start),
                ShuffleDfaIngCode::shortest_match_at(h, start),
                "{h:?} from {start}"
            );
            assert_eq!(
                (
                    r(ShuffleDfaAb::find_at(h, start)),
                    ShuffleDfaAb::shortest_match_at(h, start)
                ),
                (
                    r(ShuffleDfaAbCode::find_at(h, start)),
                    ShuffleDfaAbCode::shortest_match_at(h, start)
                ),
                "{h:?} from {start}"
            );
        }
        let a: Vec<_> = ShuffleDfaIng::find_iter(h).map(|m| m.range()).collect();
        let b: Vec<_> = ing.find_iter(h).map(|m| m.range()).collect();
        assert_eq!(a, b, "{h:?}");
        assert_eq!(ShuffleDfaAb::is_match(h), ab.is_match(h), "{h:?}");
    }
}

#[test]
fn iteration_cost_of_dot_star_alternation_matches_upstream_results() {
    // The first search scans to the end before it settles on `[A-Z]`. The
    // iterator keeps that scan's loop (`imp::SearchState`), so each later
    // search stops where it enters the loop.
    let re = regex::Regex::new(r".*[^A-Z]|[A-Z]").unwrap();
    let h = "A".repeat(4000);
    assert_eq!(Quad::find_iter(&h).count(), re.find_iter(&h).count());
    let h2 = format!("{}a{}", "B".repeat(100), "C".repeat(100));
    let ours: Vec<_> = Quad::find_iter(&h2).map(|m| m.range()).collect();
    let theirs: Vec<_> = re.find_iter(&h2).map(|m| m.range()).collect();
    assert_eq!(ours, theirs);
}

#[derive(Regex)]
#[regex(r"\A[A-Z]{2}[0-9]{4}\z")]
struct BothAnchors;

#[derive(Regex)]
#[regex(r"\A[A-Z]{2}")]
struct StartAnchor;

#[derive(Regex)]
#[regex(r"[0-9]{2}\z")]
struct EndAnchor;

#[test]
fn structured_anchors_constrain_the_start() {
    // Found by fuzzing: a match at the end only must not satisfy `\A`.
    for (h, both, start, end) in [
        ("xxxxxxxxxxxxAB1234", None, None, Some(16..18)),
        ("AB1234", Some(0..6), Some(0..2), Some(4..6)),
        ("AB12345", None, Some(0..2), Some(5..7)),
        ("", None, None, None),
    ] {
        assert_eq!(BothAnchors::find(h).map(|m| m.range()), both, "{h:?}");
        assert_eq!(StartAnchor::find(h).map(|m| m.range()), start, "{h:?}");
        assert_eq!(EndAnchor::find(h).map(|m| m.range()), end, "{h:?}");
        if !h.is_empty() {
            assert_eq!(StartAnchor::find_at(h, 1), None);
        }
    }
}

#[test]
fn inner_literal_search_stays_linear_and_leftmost() {
    let long = regex::Regex::new(r"\w+@[\w@]+\.com").unwrap();
    let many = regex::Regex::new(r"[a-z][0-9]+(?:Holmes|Watson)").unwrap();
    let shuffle = regex::Regex::new(r"(?-u)[a-z]{2}@[a-z@.]+!").unwrap();
    // Without the stop guard every `@` would confirm a start and scan to
    // the end: about 10^12 steps. With it the search falls back once.
    let t = std::time::Instant::now();
    let h = "a@".repeat(1_000_000);
    assert_eq!(InnerLong::find(&h), None);
    assert_eq!(InnerLong::shortest_match(&h), None);
    // The shuffle DFA writes where it stopped: at the space that ends the
    // run, or at the end of the haystack. Two dots keep the reverse scan of
    // each later `@` above the literal before it, so only the stop guard
    // holds.
    for end in ["", " "] {
        let h = "ab@..".repeat(1_000_000) + end;
        assert_eq!(InnerShuffle::find(&h), None);
        assert_eq!(InnerShuffle::shortest_match(&h), None);
    }
    assert!(t.elapsed().as_secs() < 30, "{:?}", t.elapsed());
    for h in [
        "a@b@c.com",
        "x@@y.com z@w.com",
        "a@aaaaaaaaaaaaaaaa@aaaaaaa@aaaa.com",
        "a1Watso b2Holme c3Holmes a1WatsonHolmes",
        "1Holmes aa1Watson x9Hx",
        "ab@.cd@x! ab@cd@! ab@..cd@..x!",
        "a@b@c! xyz@@! ab@.",
    ] {
        for start in 0..=h.len() {
            assert_eq!(
                InnerLong::find_at(h, start).map(|m| m.range()),
                long.find_at(h, start).map(|m| m.range()),
                "{h:?} at {start}"
            );
            assert_eq!(
                InnerMany::find_at(h, start).map(|m| m.range()),
                many.find_at(h, start).map(|m| m.range()),
                "{h:?} at {start}"
            );
            assert_eq!(
                InnerShuffle::find_at(h, start).map(|m| m.range()),
                shuffle.find_at(h, start).map(|m| m.range()),
                "{h:?} at {start}"
            );
        }
    }
}

/// Every haystack of up to `len` bytes from `alphabet`.
fn all_haystacks(alphabet: &[u8], len: usize) -> Vec<String> {
    let mut all = vec![String::new()];
    let mut last = vec![String::new()];
    for _ in 0..len {
        last = last
            .iter()
            .flat_map(|h| alphabet.iter().map(move |&b| format!("{h}{}", b as char)))
            .collect();
        all.extend(last.iter().cloned());
    }
    all
}

type FindAt = fn(&str, usize) -> Option<(usize, usize)>;

#[test]
fn inner_literal_search_from_a_class_run_is_leftmost() {
    let cases: [(&[u8], usize, &str, FindAt); 5] = [
        (b"ing a1", 6, InnerRun::PATTERN, |h, at| {
            InnerRun::find_at(h, at).map(|m| (m.start(), m.end()))
        }),
        (b"1. a", 7, InnerBounded::PATTERN, |h, at| {
            InnerBounded::find_at(h, at).map(|m| (m.start(), m.end()))
        }),
        (b"a@x ", 7, InnerClassHoldsLiteral::PATTERN, |h, at| {
            InnerClassHoldsLiteral::find_at(h, at).map(|m| (m.start(), m.end()))
        }),
        (b"a@x ", 7, InnerAssertionAfter::PATTERN, |h, at| {
            InnerAssertionAfter::find_at(h, at).map(|m| (m.start(), m.end()))
        }),
        (b"ab ", 9, InnerBoundedHoldsLiteral::PATTERN, |h, at| {
            InnerBoundedHoldsLiteral::find_at(h, at).map(|m| (m.start(), m.end()))
        }),
    ];
    for (alphabet, len, pattern, ours) in cases {
        let upstream = regex::Regex::new(pattern).unwrap();
        for h in all_haystacks(alphabet, len) {
            for at in 0..=h.len() {
                let want = upstream.find_at(&h, at).map(|m| (m.start(), m.end()));
                assert_eq!(ours(&h, at), want, "{pattern} on {h:?} at {at}");
            }
        }
    }
    // Each `ing` of one long word is a candidate, and the reverse scan of
    // each would read the whole word: the search falls back once.
    let t = std::time::Instant::now();
    let h = "ing".repeat(1_000_000);
    assert_eq!(InnerRun::find(&h).map(|m| m.range()), Some(0..h.len()));
    let h = "ingx".repeat(1_000_000);
    assert_eq!(InnerRun::find(&h), None);
    assert!(t.elapsed().as_secs() < 30, "{:?}", t.elapsed());
}

/// Dense candidates send an iteration to the plain DFAs, and the literal
/// search comes back after 64 KiB. One search over dense misses changes
/// within the call.
#[test]
fn inner_literal_search_changes_to_the_plain_dfas_and_back() {
    let mut h = String::new();
    for _ in 0..3 {
        h.push_str(&"running single kingdom ".repeat(4000));
        h.push_str(&"x ".repeat(40_000));
        h.push_str(&"nothing.".repeat(100));
    }
    let upstream = regex::Regex::new(InnerRun::PATTERN).unwrap();
    assert!(InnerRun::find_iter(&h)
        .map(|m| m.range())
        .eq(upstream.find_iter(&h).map(|m| m.range())));
    let h = format!("{}running", "single ".repeat(1000));
    assert_eq!(
        InnerRun::find(&h).map(|m| m.range()),
        Some(h.len() - 7..h.len())
    );
}

#[derive(Regex)]
#[regex("Holmes|Watson|Moriarty|Lestrade|ab|xy")]
struct PackedSearch;

#[derive(Regex)]
#[regex("Holmes|Watson|Moriarty|Lestrade|ab|xy", accelerate = false)]
struct PackedSearchOff;

#[test]
fn packed_search_agrees_across_block_boundaries() {
    let upstream = regex::Regex::new("Holmes|Watson|Moriarty|Lestrade|ab|xy").unwrap();
    for len in [
        0usize, 1, 2, 15, 16, 17, 18, 31, 32, 33, 34, 47, 48, 49, 63, 64, 65, 66, 200,
    ] {
        for lit in [
            "Holmes", "Watson", "Moriarty", "Lestrade", "ab", "xy", "Hol", "Wat", "a",
        ] {
            for at in [
                0,
                1,
                len / 2,
                len.saturating_sub(lit.len() + 1),
                len.saturating_sub(lit.len()),
            ] {
                let mut h = "z".repeat(len);
                if at + lit.len() <= len {
                    h.replace_range(at..at + lit.len(), lit);
                }
                h.push_str("Lestrad");
                let a: Vec<_> = PackedSearch::find_iter(&h).map(|m| m.range()).collect();
                let b: Vec<_> = PackedSearchOff::find_iter(&h).map(|m| m.range()).collect();
                let c: Vec<_> = upstream.find_iter(&h).map(|m| m.range()).collect();
                assert_eq!((&a, &b), (&c, &c), "len {len} lit {lit} at {at}");
            }
        }
    }
}

#[derive(Regex)]
#[regex("Sherlock Holmes", case_insensitive = true, unicode = false)]
struct CaseOne;

#[derive(Regex)]
#[regex("Sherlock Holmes", case_insensitive = true)]
struct CaseOneUnicode;

#[derive(Regex)]
#[regex("Шерлок Холмс", case_insensitive = true)]
struct CaseCyrillic;

#[derive(Regex)]
#[regex("Holmes|Watson|Moriarty|ab", case_insensitive = true, unicode = false)]
struct CasePackedSearch;

#[derive(Regex)]
#[regex("[ac]bcd|xyz")]
struct OneBitClass;

/// The literals with case bits: a pair search and the packed search, each candidate
/// in every lane of a block and at each end of the haystack.
#[test]
fn case_bits_agree_across_block_boundaries() {
    // `flags`: the options of `R` as inline flags for upstream.
    fn check<R: for<'h> Regex<'h>>(flags: &str, literals: &[&str]) {
        let upstream = regex::Regex::new(&format!("{flags}{}", R::PATTERN)).unwrap();
        for len in [0usize, 1, 15, 16, 17, 31, 32, 33, 47, 48, 49, 64, 65, 200] {
            for lit in literals {
                let n = lit.len();
                for at in [
                    0,
                    1,
                    len / 2,
                    len.saturating_sub(n + 1),
                    len.saturating_sub(n),
                ] {
                    let mut h = "z".repeat(len);
                    if at + n <= len {
                        h.replace_range(at..at + n, lit);
                    }
                    let a: Vec<_> = R::find_iter(&h).map(|m| m.range()).collect();
                    let b: Vec<_> = upstream.find_iter(&h).map(|m| m.range()).collect();
                    assert_eq!(a, b, "{} len {len} lit {lit:?} at {at}", R::PATTERN);
                }
            }
        }
    }
    let en = [
        "Sherlock Holmes",
        "sHERLOCK hOLMEs",
        "sherlock holme",
        "\u{17F}herlock Holmes",
        "Sherloc\u{212A} Holmes",
        "Sher\x0cock Holmes",
        "Sherlock\x00Holmes",
    ];
    check::<CaseOne>("(?i-u)", &en);
    check::<CaseOneUnicode>("(?i)", &en);
    check::<CaseCyrillic>(
        "(?i)",
        &[
            "Шерлок Холмс",
            "шЕРЛОК хОЛМС",
            "шерлок холм",
            "ШеРЛ\u{1C82}к Холм\u{1C83}",
            "Ѐерлок Холмс",
            "Шерлок\u{0}Холмс",
        ],
    );
    check::<CasePackedSearch>(
        "(?i-u)",
        &[
            "HOLMES", "watson", "MoRiArTy", "aB", "Ab", "a\u{2}", "holme",
        ],
    );
    check::<OneBitClass>("", &["abcd", "cbcd", "bbcd", "xyz", "XYZ", "cbc"]);
}

#[derive(Regex)]
#[regex("sam|samwise|ok", case_insensitive = true)]
struct CaseSpansShortFirst;

#[derive(Regex)]
#[regex("samwise|sam|ok", case_insensitive = true)]
struct CaseSpansLongFirst;

/// Literals with case bits that are the matches give spans in the
/// preference order of the pattern, with each case form of `s` and `k`.
#[test]
fn case_literal_spans_keep_preference_order() {
    fn check<R: for<'h> Regex<'h>>() {
        let upstream = regex::Regex::new(&format!("(?i){}", R::PATTERN)).unwrap();
        for h in [
            "samwise SAMWISE \u{17F}amwi\u{17F}e SamWise sam",
            "o\u{212A} OK ok \u{17F}am samwis",
            "xsamwisex sa samw \u{212A}",
        ] {
            let a: Vec<_> = R::find_iter(h).map(|m| m.range()).collect();
            let b: Vec<_> = upstream.find_iter(h).map(|m| m.range()).collect();
            assert_eq!(a, b, "{} on {h:?}", R::PATTERN);
        }
    }
    check::<CaseSpansShortFirst>();
    check::<CaseSpansLongFirst>();
}

groups!(EndsWith = r"([a-z]+)\.txt\z"; 0 1);

#[test]
fn reverse_anchored_search_reads_only_the_tail() {
    // A forward scan from each start would read 2 MB each time.
    let upstream = regex::Regex::new(r"([a-z]+)\.txt\z").unwrap();
    let mut h = "a.tx ".repeat(400_000);
    h.push_str("name.txt");
    let t = std::time::Instant::now();
    for start in 0..2000 {
        assert_eq!(
            EndsWith::find_at(&h, start).map(|m| m.range()),
            upstream.find_at(&h, start).map(|m| m.range())
        );
    }
    assert!(t.elapsed().as_secs() < 30, "{:?}", t.elapsed());
    for h in ["a.txt", "x.txt.txt", "ab.txt\n", "Ab.txt", "b.txtc.txt"] {
        for start in 0..=h.len() {
            let a = EndsWith::captures_at(h, start).map(|c| c.ranges());
            let b = upstream.captures_at(h, start).map(|c| ranges(&c));
            assert_eq!(a, b, "{h:?} at {start}");
        }
    }
}

fn literals_agree<R: for<'h> Regex<'h>>(hays: &[String]) {
    let pattern = <R as Regex>::PATTERN;
    let up = regex::Regex::new(pattern).unwrap();
    for h in hays {
        let got: Vec<_> = R::find_iter(h).map(|m| m.range()).collect();
        let want: Vec<_> = up.find_iter(h).map(|m| m.range()).collect();
        assert_eq!(got, want, "{pattern} on {h:?}");
        for start in 0..=h.len() {
            assert_eq!(
                R::find_at(h, start).map(|m| m.range()),
                up.find_at(h, start).map(|m| m.range()),
                "{pattern} on {h:?} at {start}"
            );
        }
    }
}

#[test]
fn literal_spans_follow_preference_order() {
    let mut hays = strings(&['a', 'b', 'c', 'A', 'D'], 5);
    hays.extend(
        [
            "Samwise Sam Samwis SamSamwise wise Samwisewise",
            "GamgeGamgee GollumSam SaSam Gollu",
        ]
        .map(String::from),
    );
    literals_agree::<LiteralsLongFirst>(&hays);
    literals_agree::<LiteralsShortFirst>(&hays);
    literals_agree::<LiteralsFailing>(&hays);
    literals_agree::<LiteralsFold>(&hays);
}

// A short match after a literal: the span is the first prefilter candidate
// where an anchored forward search matches. A candidate that starts no
// match comes before one that does.
#[derive(Regex)]
#[regex("foo[0-9]{1,2}x")]
struct VerifyDigits;

#[derive(Regex)]
#[regex(r"\bfoo[0-9]{1,2}\b")]
struct VerifyWord;

#[derive(Regex)]
#[regex("(?i)шерлок[0-9]?|ватсон")]
struct VerifyFold;

#[test]
fn verified_spans_start_at_a_candidate() {
    let mut hays = strings(&['f', 'o', '1', 'x', ' '], 6);
    hays.extend(
        [
            "foofoo12x foo1 foo123x fooo1x foo9x",
            "Шерлок9 шерл ШЕРЛОКx ВАТСОН ва\u{1C80}тсон \u{1C80}атсон шерлоᲂк",
        ]
        .map(String::from),
    );
    literals_agree::<VerifyDigits>(&hays);
    literals_agree::<VerifyWord>(&hays);
    literals_agree::<VerifyFold>(&hays);
}

// Every match holds `key`, or `xyz` or `uvw`, and the prefix prefilter
// finds single bytes: each search first looks for those literals. The
// packed search reads the last offsets of a haystack as one block that ends there.
#[derive(Regex)]
#[regex("['\"][a-z]*key[a-z]*['\"]")]
struct ScreenLiteral;

#[derive(Regex)]
#[regex("[ab][a-z]*(?:xyz|uvw)")]
struct ScreenPackedSearch;

#[test]
fn a_search_ends_where_no_required_literal_follows() {
    let mut hays = strings(&['\'', 'k', 'e', 'y', 'a'], 6);
    hays.extend(strings(&['a', 'x', 'y', 'z', 'u', 'w'], 5));
    hays.extend(
        [
            "'akey' 'ke' \"keyed\" 'k'ey' bxyzauvw axy",
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaxyz bbbbbbbbbbbbbbbbbbbbbbuvw",
        ]
        .map(String::from),
    );
    literals_agree::<ScreenLiteral>(&hays);
    literals_agree::<ScreenPackedSearch>(&hays);
}

// Each match starts where the forward scan leaves its start states, so
// no reverse DFA runs.
groups!(LeaveWord = r"\w+"; 0);
groups!(LeaveLine = r"(?m)^[ab]+"; 0);
groups!(LeaveGroups = "(a)|(b+)"; 0 1 2);
groups!(LeaveFold = "(?i)é+"; 0);
groups!(LeaveOptional = "a+b?|c"; 0);
// A string can start at an escaped quote inside another one, and dies
// with it.
groups!(LeaveQuoted = r#""(?:[^"\\]|\\.)*""#; 0);
groups!(LeaveBounded = r"\b\w+\b"; 0);
// After minimization, the start state also stands for a partial match
// (`a` in `a*b`): these keep the reverse DFA.
groups!(StayStar = "a*b"; 0);
groups!(StayClass = "[ab]*c"; 0);
// The match starts at the second `a` of `aabd` and `aa`, after the scan
// left at the first, where the thread from the first `a` is still alive.
// In `abd`, the match starts at `b`, and the thread from `a` is dead.
groups!(StayLater = "ab*c|bd"; 0);
groups!(StayAhead = r"a\w*c|ab\B"; 0);
groups!(StayEnd = r"a\w*c|a\z"; 0);

macro_rules! forward_scan_agrees {
    ($chars:expr; $($ty:ident),*) => {$({
        let pattern = $ty::PATTERN;
        let up = regex::Regex::new(pattern).unwrap();
        for h in strings($chars, 5) {
            let got: Vec<_> = $ty::find_iter(&h).map(|m| m.range()).collect();
            let want: Vec<_> = up.find_iter(&h).map(|m| m.range()).collect();
            assert_eq!(got, want, "{pattern} on {h:?}");
            for start in (0..=h.len()).filter(|&i| h.is_char_boundary(i)) {
                assert_eq!(
                    $ty::captures_at(&h, start).map(|c| c.ranges()),
                    up.captures_at(&h, start).map(|c| ranges(&c)),
                    "{pattern} on {h:?} at {start}"
                );
            }
        }
    })*};
}

#[test]
fn forward_scan_gives_the_match_start() {
    forward_scan_agrees!(
        &['a', 'b', 'c', ' ', '\n', 'É'];
        LeaveWord,
        LeaveLine,
        LeaveGroups,
        LeaveFold,
        LeaveOptional,
        LeaveBounded,
        StayStar,
        StayClass
    );
    forward_scan_agrees!(&['a', '"', '\\', 'é']; LeaveQuoted);
    forward_scan_agrees!(&['a', 'b', 'c', 'd', ' ']; StayLater, StayAhead, StayEnd);
}

#[derive(bytes::Regex)]
#[regex(r#""(?:[^"\\]|\\.)*""#)]
struct LeaveQuotedBytes;

/// In a byte matcher, a cut UTF-8 sequence ends a string: the DFA over
/// code points reads it as an invalid symbol, and leaves again at the next
/// quote.
#[test]
fn forward_scan_gives_the_match_start_after_invalid_utf8() {
    let up = regex::bytes::Regex::new(<LeaveQuotedBytes as bytes::Regex>::PATTERN).unwrap();
    let parts: [&[u8]; 6] = [b"a", b"\"", b"\\", "é".as_bytes(), b"\xC3", b"\xE2\x82"];
    let mut hays: Vec<Vec<u8>> = vec![Vec::new()];
    let mut layer = hays.clone();
    for _ in 0..5 {
        layer = layer
            .iter()
            .flat_map(|h| parts.iter().map(move |p| [&h[..], p].concat()))
            .collect();
        hays.extend(layer.iter().cloned());
    }
    for h in &hays {
        for start in 0..=h.len() {
            assert_eq!(
                <LeaveQuotedBytes as bytes::Regex>::find_at(h, start).map(|m| m.range()),
                up.find_at(h, start).map(|m| m.range()),
                "{h:?} at {start}"
            );
        }
    }
}

fn full_matches_agree<R: for<'h> Regex<'h>>(hays: &[String]) {
    let up = regex::Regex::new(<R as Regex>::PATTERN).unwrap();
    for h in hays {
        for start in (0..=h.len()).filter(|&i| h.is_char_boundary(i)) {
            assert_eq!(
                R::is_match_at(h, start),
                up.is_match_at(h, start),
                "{up} on {h:?} at {start}"
            );
            assert_eq!(
                R::shortest_match_at(h, start),
                up.shortest_match_at(h, start),
                "{up} on {h:?} at {start}"
            );
            assert_eq!(
                R::find_at(h, start).map(|m| m.range()),
                up.find_at(h, start).map(|m| m.range()),
                "{up} on {h:?} at {start}"
            );
        }
    }
}

#[test]
fn four_byte_steps_agree_with_regex() {
    let mut hays = strings(&['2', '5', '0', '.', 'x', 'é'], 5);
    hays.extend(
        [
            "0.0.0.0",
            "1.2.3.4",
            "199.249.250.9",
            "255.255.255.255",
            "255.255.255.2555",
            "256.1.1.1",
            "01.2.3.4",
            "1.2.3",
            "1.2.3.4.",
            "1.2.3.4\n",
            "1.2.3.é",
            "jan-1",
            "feb-31",
            "mar-123",
            "jan-",
            "jan-1\n",
            "Jan-1",
        ]
        .map(String::from),
    );
    full_matches_agree::<StrideIpv4>(&hays);
    full_matches_agree::<StrideMonth>(&hays);
    let searches = strings(&['a', 'b', 'c', '1', '.'], 6);
    full_matches_agree::<StrideRepeat>(&searches);
    full_matches_agree::<StrideMiddle>(&searches);
    let repeat = regex::Regex::new(<StrideRepeat as Regex>::PATTERN).unwrap();
    let middle = regex::Regex::new(<StrideMiddle as Regex>::PATTERN).unwrap();
    let all = |r: &regex::Regex, h: &str| r.find_iter(h).map(|m| m.range()).collect::<Vec<_>>();
    for h in &searches {
        let got: Vec<_> = StrideRepeat::find_iter(h).map(|m| m.range()).collect();
        assert_eq!(got, all(&repeat, h), "{repeat} on {h:?}");
        let got: Vec<_> = StrideMiddle::find_iter(h).map(|m| m.range()).collect();
        assert_eq!(got, all(&middle, h), "{middle} on {h:?}");
    }
    let up = regex::bytes::Regex::new(<StrideBytes as bytes::Regex>::PATTERN).unwrap();
    let mut layer = vec![Vec::new()];
    for _ in 0..=8 {
        for h in &layer {
            for start in 0..=h.len() {
                assert_eq!(
                    <StrideBytes as bytes::Regex>::is_match_at(h, start),
                    up.is_match_at(h, start),
                    "{h:?} at {start}"
                );
            }
        }
        layer = layer
            .iter()
            .flat_map(|h| [0xFF, b'1', b'a', b'd'].map(|b| [h.as_slice(), &[b]].concat()))
            .collect();
    }
}

/// A struct that holds only some groups. The other groups become
/// non-capturing, which can change the plan: `(Holmes)|(Watson)` with no
/// group is a literal search.
#[derive(Regex)]
#[regex("(Holmes)|(Watson)")]
struct NoGroups<'h>(#[group(0)] tachyscan::Match<'h>);

#[derive(Regex)]
#[regex("(Holmes)|(Watson)")]
struct SecondGroup<'h>(#[group(2)] Option<&'h str>);

#[derive(Regex)]
#[regex(r"(a*)(a*)(b|a*b)")]
struct LastGroup<'h> {
    #[group(3)]
    last: tachyscan::Match<'h>,
}

#[derive(Regex)]
#[regex(r"(?<y>[0-9]{4})-(?<m>[0-9]{2})?-(?<d>[0-9]{2})")]
struct DayOnly<'h> {
    d: &'h str,
}

#[test]
fn groups_without_a_field_are_not_tracked() {
    let holmes = regex::Regex::new("(Holmes)|(Watson)").unwrap();
    let ambig = regex::Regex::new(r"(a*)(a*)(b|a*b)").unwrap();
    let date = regex::Regex::new(DayOnly::PATTERN).unwrap();
    let mut hays = strings(&['a', 'b', 'c'], 6);
    hays.extend(
        [
            "Holmes Watson",
            "WatsonHolmes",
            "Holme",
            "x Watson",
            "2026--07 2026-12-31",
        ]
        .map(String::from),
    );
    for h in &hays {
        let want = holmes.captures(h);
        assert_eq!(
            NoGroups::captures(h).map(|c| c.0.range()),
            want.as_ref().map(|c| c.get(0).unwrap().range()),
            "{h:?}"
        );
        assert_eq!(
            SecondGroup::captures(h).map(|c| c.0),
            want.as_ref().map(|c| c.get(2).map(|m| m.as_str())),
            "{h:?}"
        );
        assert_eq!(
            LastGroup::captures(h).map(|c| c.last.range()),
            ambig.captures(h).map(|c| c.get(3).unwrap().range()),
            "{h:?}"
        );
        let got: Vec<&str> = DayOnly::captures_iter(h).map(|c| c.d).collect();
        let want: Vec<&str> = date
            .captures_iter(h)
            .map(|c| c.get(3).unwrap().as_str())
            .collect();
        assert_eq!(got, want, "{h:?}");
    }
}

// A pattern in parts: the date has structural code, and `street` a
// literal search.
groups!(SplitDate = r"([0-9]{4})-([0-9]{2})-([0-9]{2})|\b(street)\b"; 0 1 2 3 4);
// Each branch its own part: groups in each part, an empty branch, and two
// parts that match at the same start.
groups!(SplitEmpty = r"(a)|()|(b+)", split = "always"; 0 1 2 3);
groups!(SplitTie = r"(ab)|(a)(b)?|b|(a)", split = "always"; 0 1 2 3 4);
// An empty match between the bytes of `é` does not count.
groups!(SplitUtf8 = r"x*|(é)", split = "always"; 0 1);

/// Captures with the bit-set walk over code points, on the span that the
/// DFAs find.
#[derive(Regex)]
#[regex(r"[^a]b|(x)?", backend = "dfa-code", tdfa = false)]
struct EmptyInside<'h> {
    #[group(0)]
    all: tachyscan::Match<'h>,
    #[group(1)]
    x: Option<tachyscan::Match<'h>>,
}

// From a start inside `é`, the match is the empty match at the next
// boundary: the DFAs first give an empty span inside `é`.
#[test]
fn captures_from_inside_a_code_point() {
    let up = regex::Regex::new(r"[^a]b|(x)?").unwrap();
    for h in ["é", "aé", "éb", "xé"] {
        for start in 0..=h.len() {
            let want = up.captures_at(h, start).map(|c| {
                let x = c.get(1).map(|m| m.range());
                (c.get(0).unwrap().range(), x)
            });
            let got =
                EmptyInside::captures_at(h, start).map(|c| (c.all.range(), c.x.map(|m| m.range())));
            assert_eq!(got, want, "{h:?} at {start}");
        }
    }
}
byte_groups!(SplitBytes = r"(?-u)(\xFF)|[a-c]+|(\xFF\xFF)", split = "always"; 0 1 2);
// `P(?:A|B)S` as `PAS|PBS`: `P` has one length, and its groups and those
// of `S` are in each part.
groups!(SplitConcat = r"(x|y)(?:(a+)|b|)(y*)", split = "always"; 0 1 2 3);
groups!(SplitWords = r"\b(?:(street)|([0-9]{4})-[0-9]{2}-[0-9]{2})\b"; 0 1 2);
// `(A|B)` as `(A)|(B)`: both parts write group 1.
groups!(SplitGroup = r"\b(street|([0-9]{4})-[0-9]{2}-[0-9]{2})\b"; 0 1 2);
groups!(SplitGroupAlways = r"x?(a|(b)+|)(y)", split = "always"; 0 1 2 3);

/// `$ty` agrees with `regex` on each haystack of `$hays`: the boolean
/// searches, the spans and groups from each start, and the iterations.
/// The first match end lies between the start and the leftmost-first end.
macro_rules! split_agrees {
    ($ty:ident: $tr:path, $re:ty, $hays:expr, $ranges:ident) => {{
        let up = <$re>::new(<$ty<'_> as $tr>::PATTERN).unwrap();
        for h in $hays {
            let h = &h[..];
            for start in 0..=h.len() {
                if !is_start(h, start) {
                    continue;
                }
                let end = up.find_at(h, start).map(|m| m.end());
                assert_eq!(
                    <$ty<'_> as $tr>::is_match_at(h, start),
                    end.is_some(),
                    "{up} on {h:?} at {start}"
                );
                assert!(
                    <$ty<'_> as $tr>::shortest_match_at(h, start)
                        .is_none_or(|e| start <= e && Some(e) <= end),
                    "{up} on {h:?} at {start}"
                );
                assert_eq!(
                    <$ty<'_> as $tr>::find_at(h, start).map(|m| m.range()),
                    up.find_at(h, start).map(|m| m.range()),
                    "{up} on {h:?} at {start}"
                );
                assert_eq!(
                    <$ty<'_> as $tr>::captures_at(h, start).map(|c| c.ranges()),
                    up.captures_at(h, start).map(|c| $ranges(&c)),
                    "{up} on {h:?} at {start}"
                );
            }
            let got: Vec<_> = <$ty<'_> as $tr>::captures_iter(h)
                .map(|c| c.ranges())
                .collect();
            let want: Vec<_> = up.captures_iter(h).map(|c| $ranges(&c)).collect();
            assert_eq!(got, want, "{up} on {h:?}");
            let got: Vec<_> = <$ty<'_> as $tr>::find_iter(h).map(|m| m.range()).collect();
            let want: Vec<_> = up.find_iter(h).map(|m| m.range()).collect();
            assert_eq!(got, want, "{up} on {h:?}");
        }
    }};
}

trait Start {
    fn starts_at(&self, i: usize) -> bool;
}

impl Start for str {
    fn starts_at(&self, i: usize) -> bool {
        self.is_char_boundary(i)
    }
}

impl Start for [u8] {
    fn starts_at(&self, _: usize) -> bool {
        true
    }
}

fn is_start<H: Start + ?Sized>(h: &H, i: usize) -> bool {
    h.starts_at(i)
}

// Byte matchers whose DFAs step over code points: each byte that does not
// start valid UTF-8 is a symbol of its own, which no class holds.
byte_groups!(CpLetters = r"\p{L}{2,3}", codepoints = "always"; 0);
byte_groups!(CpNotA = "[^a]+", codepoints = "always"; 0);
byte_groups!(CpAny = r"(?s)(.)(\pL+)", codepoints = "always"; 0 1 2);
byte_groups!(CpLine = r"(?m)^\w+$", codepoints = "always"; 0);
byte_groups!(CpAsciiB = r"(?-u:\b)\pL+", codepoints = "always"; 0);
// A Unicode `\b` quits at a byte that does not start valid UTF-8: after
// `a\x80`, `regex` decodes the `a` as the code point before the offset.
byte_groups!(CpWordB = r"\b\w+\b"; 0);
byte_groups!(CpWordGroups = r"(\w)\b\s(\pL{2,})\b"; 0 1 2);
// After `a\x80`, `regex` reads `a` as the code point before the offset.
byte_groups!(CpNotWordB = r"\B(\w+)"; 0 1);

#[test]
fn byte_matcher_steps_over_code_points_and_invalid_bytes() {
    // Valid sequences, then a stray byte, a stray continuation, truncated
    // sequences, a surrogate and an overlong form.
    let parts: [&[u8]; 13] = [
        b"a",
        b" ",
        b"\n",
        "Ж".as_bytes(),
        "€".as_bytes(),
        "😀".as_bytes(),
        b"\xFF",
        b"\x80",
        b"\xE2\x82",
        b"\xF0\x9F\x98",
        b"\xED\xA0\x80",
        b"\xC0\xAF",
        b"1",
    ];
    let mut hays: Vec<Vec<u8>> = vec![Vec::new()];
    let mut layer = hays.clone();
    for _ in 0..3 {
        layer = layer
            .iter()
            .flat_map(|h| parts.iter().map(move |p| [h.as_slice(), p].concat()))
            .collect();
        hays.extend(layer.iter().cloned());
    }
    // Long runs, for the jumps out of self-loops.
    for bad in [&b"\xFF"[..], b"\xE2\x82", b"a"] {
        hays.push(
            [
                "Ж".repeat(40).as_bytes(),
                bad,
                &b"b".repeat(40),
                bad,
                "€".repeat(20).as_bytes(),
            ]
            .concat(),
        );
    }
    split_agrees!(CpLetters: bytes::Regex, regex::bytes::Regex, &hays, byte_ranges);
    split_agrees!(CpNotA: bytes::Regex, regex::bytes::Regex, &hays, byte_ranges);
    split_agrees!(CpAny: bytes::Regex, regex::bytes::Regex, &hays, byte_ranges);
    split_agrees!(CpLine: bytes::Regex, regex::bytes::Regex, &hays, byte_ranges);
    split_agrees!(CpAsciiB: bytes::Regex, regex::bytes::Regex, &hays, byte_ranges);
    split_agrees!(CpWordB: bytes::Regex, regex::bytes::Regex, &hays, byte_ranges);
    split_agrees!(CpWordGroups: bytes::Regex, regex::bytes::Regex, &hays, byte_ranges);
    split_agrees!(CpNotWordB: bytes::Regex, regex::bytes::Regex, &hays, byte_ranges);
}

// The bit-set span search skips to where a match can start before the
// next required literal.
byte_groups!(GateContext = r"(?-u)[A-Za-z]{2}\s+[\s\S]{0,5}Res[\s\S]{0,5}\s+[A-Za-z]{2}", backend = "bitset"; 0);
byte_groups!(GateGroups = r"(\w+)\s+Re(s?)\w*", backend = "bitset"; 0 1 2);
byte_groups!(GateLine = r"(?m)^.*Res.*$", backend = "bitset"; 0);
byte_groups!(GateLetters = r"\p{L}{2}\s+Res\w*", backend = "bitset"; 0);
byte_groups!(GateAlternation = r"(?-u)[a-z]+(?:Res|Zx)[a-z]*", backend = "bitset"; 0);

#[test]
fn bitset_span_search_skips_to_the_next_required_literal() {
    let parts: [&[u8]; 8] = [b"Res", b"Re", b"a", b"Z", b" ", b"\n", b"s", "Ж".as_bytes()];
    let mut hays: Vec<Vec<u8>> = vec![Vec::new()];
    let mut layer = hays.clone();
    for _ in 0..3 {
        layer = layer
            .iter()
            .flat_map(|h| parts.iter().map(move |p| [h.as_slice(), p].concat()))
            .collect();
        hays.extend(layer.iter().cloned());
    }
    // Literals far apart, with and without a match near each one.
    for gap in [1, 7, 70] {
        let run = |b: &[u8]| b.repeat(gap);
        hays.push(
            [
                &run(b"ab ")[..],
                b"Res",
                &run(b" "),
                b"zz",
                &run(b"x\n"),
                b"Res Zx",
            ]
            .concat(),
        );
        hays.push(
            [
                &run(b"a")[..],
                b"  Res",
                &run(b"Re\n"),
                b"ab Res ab",
                &run(b"Zx"),
            ]
            .concat(),
        );
    }
    split_agrees!(GateContext: bytes::Regex, regex::bytes::Regex, &hays, byte_ranges);
    split_agrees!(GateGroups: bytes::Regex, regex::bytes::Regex, &hays, byte_ranges);
    split_agrees!(GateLine: bytes::Regex, regex::bytes::Regex, &hays, byte_ranges);
    split_agrees!(GateLetters: bytes::Regex, regex::bytes::Regex, &hays, byte_ranges);
    split_agrees!(GateAlternation: bytes::Regex, regex::bytes::Regex, &hays, byte_ranges);
}

#[test]
fn parts_agree_with_regex() {
    let mut dates = strings(&['1', '-', 'x', ' '], 5);
    dates.extend(
        [
            "2026-12-09",
            "x2026-12-09 street",
            "street 2026-12-09",
            "1999-01-0112-12-12",
            "streets street",
        ]
        .map(String::from),
    );
    split_agrees!(SplitDate: Regex, regex::Regex, &dates, ranges);
    split_agrees!(SplitWords: Regex, regex::Regex, &dates, ranges);
    split_agrees!(SplitGroup: Regex, regex::Regex, &dates, ranges);
    split_agrees!(SplitGroupAlways: Regex, regex::Regex, &strings(&['x', 'y', 'a', 'b'], 5), ranges);
    split_agrees!(SplitConcat: Regex, regex::Regex, &strings(&['x', 'y', 'a', 'b'], 5), ranges);
    split_agrees!(SplitEmpty: Regex, regex::Regex, &strings(&['a', 'b', 'c'], 5), ranges);
    split_agrees!(SplitTie: Regex, regex::Regex, &strings(&['a', 'b', 'c'], 5), ranges);
    split_agrees!(SplitUtf8: Regex, regex::Regex, &strings(&['x', 'é', 'y'], 4), ranges);
    let bytes: Vec<Vec<u8>> = strings(&['a', 'd', 'f'], 5)
        .into_iter()
        .map(|s| {
            s.bytes()
                .map(|b| if b == b'f' { 0xFF } else { b })
                .collect()
        })
        .collect();
    split_agrees!(SplitBytes: bytes::Regex, regex::bytes::Regex, &bytes, byte_ranges);
}
