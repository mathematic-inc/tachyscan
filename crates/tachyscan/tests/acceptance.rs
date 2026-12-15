//! Small cases from the specification.

use tachyscan::bytes::{Regex as _, RegexSet as _};
use tachyscan::{Regex, RegexSet, bytes};

#[derive(Regex)]
#[regex(r"(a|ab)")]
struct Choice<'h>(&'h str);

#[derive(Regex)]
#[regex(r"\A(?<site>[A-Z]{2})-(?<seq>[0-9]+)(?:/(?<part>[a-z]*))?\z")]
struct Id<'h> {
    site: &'h str,
    seq: &'h str,
    part: Option<&'h str>,
}

#[derive(Regex)]
#[regex("a*a")]
struct AStarA;

#[derive(Regex)]
#[regex(r"\bchew\b")]
struct Chew;

#[derive(Regex)]
#[regex("")]
struct Empty;

#[derive(bytes::Regex)]
#[regex("")]
struct EmptyBytes;

#[derive(Regex)]
#[regex(r"(?<y>\d{4})-(?<m>\d{2})")]
struct YearMonth<'h> {
    y: &'h str,
    m: &'h str,
}

#[derive(RegexSet, Debug, PartialEq)]
enum Keyword {
    #[regex("fn")]
    Fn,
    #[regex("let")]
    Let,
    #[regex(r"\bmatch\b")]
    Match,
}

#[derive(bytes::RegexSet, Debug, PartialEq)]
enum Raw {
    #[regex(r"(?-u:\xFF)")]
    Ff,
    #[regex("a+")]
    As,
}

/// `café` is reachable only through a non-ASCII byte, which stops the
/// ASCII `\b` DFA: the scan must not finish when the others matched.
#[derive(RegexSet)]
#[regex(split = "never")]
enum Clue {
    #[regex("Holmes")]
    Holmes,
    #[regex(r"\bstreet\b")]
    Street,
    #[regex("café")]
    Cafe,
}

/// More members than the 64 bits of a mask.
#[derive(RegexSet, Debug, PartialEq)]
enum Many {
    #[regex("m00")]
    M00,
    #[regex("m01")]
    M01,
    #[regex("m02")]
    M02,
    #[regex("m03")]
    M03,
    #[regex("m04")]
    M04,
    #[regex("m05")]
    M05,
    #[regex("m06")]
    M06,
    #[regex("m07")]
    M07,
    #[regex("m08")]
    M08,
    #[regex("m09")]
    M09,
    #[regex("m10")]
    M10,
    #[regex("m11")]
    M11,
    #[regex("m12")]
    M12,
    #[regex("m13")]
    M13,
    #[regex("m14")]
    M14,
    #[regex("m15")]
    M15,
    #[regex("m16")]
    M16,
    #[regex("m17")]
    M17,
    #[regex("m18")]
    M18,
    #[regex("m19")]
    M19,
    #[regex("m20")]
    M20,
    #[regex("m21")]
    M21,
    #[regex("m22")]
    M22,
    #[regex("m23")]
    M23,
    #[regex("m24")]
    M24,
    #[regex("m25")]
    M25,
    #[regex("m26")]
    M26,
    #[regex("m27")]
    M27,
    #[regex("m28")]
    M28,
    #[regex("m29")]
    M29,
    #[regex("m30")]
    M30,
    #[regex("m31")]
    M31,
    #[regex("m32")]
    M32,
    #[regex("m33")]
    M33,
    #[regex("m34")]
    M34,
    #[regex("m35")]
    M35,
    #[regex("m36")]
    M36,
    #[regex("m37")]
    M37,
    #[regex("m38")]
    M38,
    #[regex("m39")]
    M39,
    #[regex("m40")]
    M40,
    #[regex("m41")]
    M41,
    #[regex("m42")]
    M42,
    #[regex("m43")]
    M43,
    #[regex("m44")]
    M44,
    #[regex("m45")]
    M45,
    #[regex("m46")]
    M46,
    #[regex("m47")]
    M47,
    #[regex("m48")]
    M48,
    #[regex("m49")]
    M49,
    #[regex("m50")]
    M50,
    #[regex("m51")]
    M51,
    #[regex("m52")]
    M52,
    #[regex("m53")]
    M53,
    #[regex("m54")]
    M54,
    #[regex("m55")]
    M55,
    #[regex("m56")]
    M56,
    #[regex("m57")]
    M57,
    #[regex("m58")]
    M58,
    #[regex("m59")]
    M59,
    #[regex("m60")]
    M60,
    #[regex("m61")]
    M61,
    #[regex("m62")]
    M62,
    #[regex("m63")]
    M63,
    #[regex("m64")]
    M64,
    #[regex("m65")]
    M65,
}

#[derive(RegexSet)]
#[regex(case_insensitive = true)]
enum Folded {
    #[regex("A")]
    A,
    #[regex("b")]
    B,
}

#[test]
fn leftmost_first_choice() {
    assert_eq!(Choice::find("ab").unwrap().as_str(), "a");
    assert_eq!(Choice::captures("ab").unwrap().0, "a");
}

#[test]
fn optional_group_is_none_or_empty() {
    let c = Id::captures("US-0042/").unwrap();
    assert_eq!((c.site, c.seq, c.part), ("US", "0042", Some("")));
    assert_eq!(Id::captures("US-0042").unwrap().part, None);
}

#[test]
fn a_star_a() {
    assert!(AStarA::is_match("a"));
    assert_eq!(AStarA::find("aaa").unwrap().range(), 0..3);
}

#[test]
fn word_boundary_start_offset() {
    assert!(Chew::find_at("eschew", 2).is_none());
    assert!(Chew::find("chew").is_some());
}

#[test]
fn empty_pattern_offsets() {
    let t: Vec<usize> = Empty::find_iter("é").map(|m| m.start()).collect();
    assert_eq!(t, vec![0, 2]);
    let b: Vec<usize> = EmptyBytes::find_iter("é".as_bytes())
        .map(|m| m.start())
        .collect();
    assert_eq!(b, vec![0, 1, 2]);
}

#[test]
fn replace_reads_the_fields() {
    assert_eq!(
        YearMonth::replace_all("2024-01 and 2025-12", |d| format!("{}/{}", d.m, d.y)),
        "01/2024 and 12/2025"
    );
    assert_eq!(
        YearMonth::replacen("2024-01 2025-12", 1, |_| "$y"),
        "$y 2025-12"
    );
}

#[test]
fn sets_give_their_members() {
    let m = Keyword::matches("let x = match y");
    assert_eq!(m.iter().collect::<Vec<_>>(), [Keyword::Let, Keyword::Match]);
    assert!(!m.contains(&Keyword::Fn) && m.matched_any() && !m.matched_all());
    assert_eq!(Keyword::PATTERNS[2], r"\bmatch\b");
    assert!(!Keyword::is_match("rematched"));
    assert!(Keyword::matches_at("fn let", 2).contains(&Keyword::Let));
    assert!(!Keyword::matches_at("fn let", 2).contains(&Keyword::Fn));
    assert_eq!(
        Raw::matches(b"\xFF").into_iter().collect::<Vec<_>>(),
        [Raw::Ff]
    );
    assert!(Folded::matches("aB").matched_all());
    assert!(Clue::matches("street Holmes café").matched_all());
    let m = Many::matches("m65 m00 m63 m64");
    assert_eq!(
        m.iter().collect::<Vec<_>>(),
        [Many::M00, Many::M63, Many::M64, Many::M65]
    );
    assert_eq!(m.iter().next_back(), Some(Many::M65));
    assert!(m.contains(&Many::M64) && !m.contains(&Many::M62) && !m.matched_all());
    assert!(Many::matches(&Many::PATTERNS.join(" ")).matched_all());
}

fn words<'h, R: Regex<'h>>(haystack: &'h str) -> Vec<&'h str> {
    R::find_iter(haystack).map(|m| m.as_str()).collect()
}

#[test]
fn generic_code_takes_the_pattern_as_a_type() {
    #[derive(Regex)]
    #[regex(r"\w+")]
    struct Word;

    assert_eq!(words::<Word>("née à Paris"), ["née", "à", "Paris"]);
    assert_eq!(Word::captures_iter("a b").count(), 2);
}

#[test]
fn a_literal_is_found_near_and_far_from_the_start() {
    #[derive(Regex)]
    #[regex("Sherlock Holmes")]
    struct Sherlock;

    const LIT: &str = "Sherlock Holmes";
    // Near misses, in haystacks on each side of the shortest that each
    // SIMD finder takes. A shorter haystack takes the next search: SSE2
    // after AVX2, then `memchr`.
    let filler = |n: usize| {
        "Sherlock Holmez "
            .chars()
            .cycle()
            .take(n)
            .collect::<String>()
    };
    for gap in (0..80).chain([1000, 4096]) {
        let hay = format!("{}{LIT}{}{LIT}", filler(gap), filler(gap));
        let starts: Vec<usize> = Sherlock::find_iter(&hay).map(|m| m.start()).collect();
        assert_eq!(starts, [gap, 2 * gap + LIT.len()], "gap {gap}");
        assert!(!Sherlock::is_match(&filler(gap + LIT.len())), "gap {gap}");
    }
}

#[test]
#[cfg_attr(target_os = "wasi", ignore = "wasm32-wasip1 has no threads")]
fn threads_share_the_finder_of_a_literal() {
    #[derive(Regex)]
    #[regex("Irene Adler")]
    struct Irene;

    // The first searches run at once, so on x86-64 most find another
    // thread building the finder.
    let hay = format!("{}Irene Adler", "Irene Adlex ".repeat(100));
    let start = hay.len() - "Irene Adler".len();
    std::thread::scope(|s| {
        let runs: Vec<_> = (0..8)
            .map(|_| s.spawn(|| Irene::find(&hay).map(|m| m.start())))
            .collect();
        for run in runs {
            assert_eq!(run.join().ok().flatten(), Some(start));
        }
    });
}
