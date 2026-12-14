//! Inputs and matchers shared by the benchmarks and their checks.

use regex_automata::dfa::dense::DFA;
use regex_automata::dfa::regex::Regex as AotRegex;

/// Deterministic inputs: no downloads, same bytes on every machine.
pub mod input {
    use core::fmt::Write;

    struct Rng(u64);
    impl Rng {
        const fn next(&mut self) -> u64 {
            // SplitMix64.
            self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^ (z >> 31)
        }
        fn below(&mut self, n: usize) -> usize {
            usize::try_from(self.next() % n as u64).expect("below a usize")
        }
    }

    const WORDS: &[&str] = &[
        "the",
        "of",
        "and",
        "a",
        "to",
        "in",
        "was",
        "he",
        "that",
        "it",
        "his",
        "her",
        "with",
        "as",
        "had",
        "for",
        "street",
        "door",
        "night",
        "letter",
        "café",
        "naïve",
        "über",
        "straße",
        "señor",
        "Holmes",
        "Watson",
        "Sherlock",
        "inspector",
        "Baker",
        "Москва",
        "東京",
        "ελληνικά",
        "window",
        "carriage",
        "evidence",
        "morning",
        "nothing",
        "single",
    ];

    /// About `bytes` of prose: words, punctuation, dates, names, decimal
    /// numbers.
    #[must_use]
    pub fn prose(bytes: usize, seed: u64) -> String {
        let mut r = Rng(seed);
        let mut s = String::with_capacity(bytes + 64);
        while s.len() < bytes {
            match r.below(400) {
                0 => s.push_str("Sherlock Holmes"),
                1..=3 => {
                    let _ = write!(
                        s,
                        "{:04}-{:02}-{:02}",
                        1880 + r.below(40),
                        1 + r.below(12),
                        1 + r.below(28)
                    );
                }
                4 => s.push_str("Moriarty"),
                5 => s.push_str("Lestrade"),
                6 => {
                    let _ = write!(s, "{}.{}", r.below(1000), r.below(100));
                }
                _ => s.push_str(WORDS[r.below(WORDS.len())]),
            }
            s.push_str(match r.below(12) {
                0 => ", ",
                1 => ". ",
                2 => "\n",
                _ => " ",
            });
        }
        s
    }

    /// About `bytes` of words that each hold `ing`: half end with it.
    #[must_use]
    pub fn ing_words(bytes: usize, seed: u64) -> String {
        const ING: &[&str] = &[
            "running", "nothing", "morning", "singing", "single", "kingdom", "finger", "mingle",
        ];
        let mut r = Rng(seed);
        let mut s = String::with_capacity(bytes + 16);
        while s.len() < bytes {
            s.push_str(ING[r.below(ING.len())]);
            s.push(' ');
        }
        s
    }

    /// About `bytes` of `key = value` lines with uneven spacing, for
    /// captures that are not one-pass.
    #[must_use]
    pub fn config(bytes: usize, seed: u64) -> String {
        let mut r = Rng(seed);
        let mut s = String::with_capacity(bytes + 128);
        while s.len() < bytes {
            let key = [
                "name",
                "path",
                "max_size",
                "user_id",
                "timeout",
                "log_level",
            ][r.below(6)];
            s.push_str(key);
            s.push_str(&" ".repeat(r.below(3)));
            s.push('=');
            s.push_str(&" ".repeat(r.below(3)));
            for w in 0..=r.below(4) {
                if w > 0 {
                    s.push(' ');
                }
                s.push_str(WORDS[r.below(WORDS.len())]);
            }
            s.push_str(&" ".repeat(r.below(3)));
            s.push('\n');
        }
        s
    }

    /// About `bytes` of prose with an address such as `holmes@baker.com`
    /// in about one word of 40.
    #[must_use]
    pub fn emails(bytes: usize, seed: u64) -> String {
        let mut r = Rng(seed);
        let mut s = String::with_capacity(bytes + 64);
        while s.len() < bytes {
            if r.below(40) == 0 {
                let user = ["holmes", "watson", "señor", "j_moriarty"][r.below(4)];
                let host = ["baker221", "yard", "straße", "london"][r.below(4)];
                let _ = write!(s, "{user}@{host}.{}", ["com", "uk", "org"][r.below(3)]);
            } else {
                s.push_str(WORDS[r.below(WORDS.len())]);
            }
            s.push(' ');
        }
        s
    }

    /// About `bytes` of JSON lines: an id, and strings of one to 12 words
    /// with an escape in about one string of eight.
    #[must_use]
    pub fn json(bytes: usize, seed: u64) -> String {
        fn string(s: &mut String, r: &mut Rng) {
            s.push('"');
            for w in 0..=r.below(12) {
                if w > 0 {
                    s.push(' ');
                }
                s.push_str(WORDS[r.below(WORDS.len())]);
            }
            if r.below(8) == 0 {
                s.push_str(["\\\"", "\\n", "\\u00e9"][r.below(3)]);
            }
            s.push('"');
        }
        let mut r = Rng(seed);
        let mut s = String::with_capacity(bytes + 512);
        while s.len() < bytes {
            let _ = write!(s, "{{\"id\": {}, \"name\": ", r.below(100_000));
            string(&mut s, &mut r);
            s.push_str(", \"note\": ");
            string(&mut s, &mut r);
            s.push_str("}\n");
        }
        s
    }

    /// `n` short ids; about half are valid `[A-Z]{2}[0-9]{4}`.
    #[must_use]
    pub fn ids(n: usize, seed: u64) -> Vec<String> {
        let mut r = Rng(seed);
        (0..n)
            .map(|_| {
                let mut id: String = (0..2)
                    .map(|_| char::from(b"ABCDEFGHIJKLMNOPQRSTUVWXYZ"[r.below(26)]))
                    .collect();
                id.extend((0..4).map(|_| char::from(b"0123456789"[r.below(10)])));
                match r.below(4) {
                    0 => id.replace_range(1..2, "a"),
                    1 => id.push('7'),
                    _ => {}
                }
                id
            })
            .collect()
    }

    /// `n` dotted IPv4 addresses with uniform octets. About one in five is
    /// invalid: an octet over 255, a leading zero, three or five parts, or
    /// a letter.
    #[must_use]
    pub fn ipv4(n: usize, seed: u64) -> Vec<String> {
        let mut r = Rng(seed);
        (0..n)
            .map(|_| {
                let mut parts: Vec<String> = (0..4).map(|_| r.below(256).to_string()).collect();
                let k = r.below(4);
                match r.below(25) {
                    0 => parts[k] = (256 + r.below(744)).to_string(),
                    1 => parts[k] = format!("0{}", r.below(10)),
                    2 => drop(parts.pop()),
                    3 => parts.push(r.below(256).to_string()),
                    4 => parts[k].push('x'),
                    _ => {}
                }
                parts.join(".")
            })
            .collect()
    }
}

/// Hand-written equivalents.
pub mod hand {
    /// A dotted IPv4 address: four numbers 0 to 255 with no leading zero.
    #[must_use]
    pub fn ipv4(s: &[u8]) -> bool {
        let mut i = 0;
        for part in 0..4 {
            if part > 0 {
                if s.get(i) != Some(&b'.') {
                    return false;
                }
                i += 1;
            }
            let first = i;
            let mut v = 0u32;
            while i - first < 3 {
                match s.get(i) {
                    Some(&b @ b'0'..=b'9') => v = v * 10 + u32::from(b - b'0'),
                    _ => break,
                }
                i += 1;
            }
            let n = i - first;
            if n == 0 || v > 255 || (n > 1 && s[first] == b'0') {
                return false;
            }
        }
        i == s.len()
    }

    /// `\A[A-Z]{2}[0-9]{4}\z`.
    #[inline]
    pub fn asset(s: &[u8]) -> bool {
        s.len() == 6
            && s[0].is_ascii_uppercase()
            && s[1].is_ascii_uppercase()
            && s[2..].iter().all(u8::is_ascii_digit)
    }

    /// Non-overlapping `[0-9]{4}-[0-9]{2}-[0-9]{2}` matches, as
    /// (year, month, day) offsets summed into a checksum.
    #[must_use]
    pub fn dates(h: &[u8]) -> usize {
        let d = |b: u8| b.is_ascii_digit();
        let (mut i, mut sum) = (0, 0);
        while i + 10 <= h.len() {
            let w = &h[i..i + 10];
            if d(w[0])
                && d(w[1])
                && d(w[2])
                && d(w[3])
                && w[4] == b'-'
                && d(w[5])
                && d(w[6])
                && w[7] == b'-'
                && d(w[8])
                && d(w[9])
            {
                sum += i + (i + 5) + (i + 8);
                i += 10;
            } else {
                i += 1;
            }
        }
        sum
    }

    /// Count of a literal with `memchr::memmem`.
    #[must_use]
    pub fn literal(h: &[u8], needle: &[u8]) -> usize {
        memchr::memmem::find_iter(h, needle).count()
    }
}

#[repr(C)]
struct Aligned<B: ?Sized> {
    _align: [u32; 0],
    bytes: B,
}

static ASSET_F: &Aligned<[u8]> = &Aligned {
    _align: [],
    bytes: *include_bytes!(concat!(env!("OUT_DIR"), "/asset_fwd.dfa")),
};
static LIT_F: &Aligned<[u8]> = &Aligned {
    _align: [],
    bytes: *include_bytes!(concat!(env!("OUT_DIR"), "/literal_fwd.dfa")),
};
static LIT_R: &Aligned<[u8]> = &Aligned {
    _align: [],
    bytes: *include_bytes!(concat!(env!("OUT_DIR"), "/literal_rev.dfa")),
};
static ALT_F: &Aligned<[u8]> = &Aligned {
    _align: [],
    bytes: *include_bytes!(concat!(env!("OUT_DIR"), "/alternation_fwd.dfa")),
};
static ALT_R: &Aligned<[u8]> = &Aligned {
    _align: [],
    bytes: *include_bytes!(concat!(env!("OUT_DIR"), "/alternation_rev.dfa")),
};

/// Ahead-of-time tables: dense DFAs serialized by `build.rs`.
pub mod aot {
    use super::{Aligned, AotRegex, ALT_F, ALT_R, ASSET_F, DFA, LIT_F, LIT_R};

    /// The anchored DFA of `\A[A-Z]{2}[0-9]{4}\z`.
    ///
    /// # Panics
    ///
    /// Panics when the tables of `build.rs` do not load.
    #[must_use]
    pub fn asset() -> DFA<&'static [u32]> {
        DFA::from_bytes(&ASSET_F.bytes).unwrap().0
    }

    fn regex(
        f: &'static Aligned<[u8]>,
        r: &'static Aligned<[u8]>,
    ) -> AotRegex<DFA<&'static [u32]>> {
        AotRegex::builder().build_from_dfas(
            DFA::from_bytes(&f.bytes).unwrap().0,
            DFA::from_bytes(&r.bytes).unwrap().0,
        )
    }

    /// `Sherlock Holmes`.
    #[must_use]
    pub fn literal() -> AotRegex<DFA<&'static [u32]>> {
        regex(LIT_F, LIT_R)
    }

    /// `Holmes|Watson|Moriarty|Lestrade`.
    #[must_use]
    pub fn alternation() -> AotRegex<DFA<&'static [u32]>> {
        regex(ALT_F, ALT_R)
    }
}

#[cfg(feature = "hyperscan")]
pub mod hyperscan;

/// The patterns of `LINES`, for `regex::RegexSet`.
pub const LINE_PATTERNS: &[&str] = &[
    "Holmes",
    "Watson",
    r"[0-9]{4}-[0-9]{2}-[0-9]{2}",
    r"\bstreet\b",
    "café",
];

/// `LINE_PATTERNS` with an ASCII `\b`. Hyperscan has no Unicode `\b`, and
/// its `\b` is this one.
pub const LINE_PATTERNS_ASCII: &[&str] = &[
    "Holmes",
    "Watson",
    r"[0-9]{4}-[0-9]{2}-[0-9]{2}",
    r"(?-u:\b)street(?-u:\b)",
    "café",
];

/// Out-of-line wrappers whose assembly `scripts/asm.sh` prints.
pub mod asm {
    use tachyscan::Regex;

    #[derive(Regex)]
    #[regex(r"\A[A-Z]{2}[0-9]{4}\z")]
    struct Asset;

    /// `Asset::is_match` (structured code).
    #[inline(never)]
    #[must_use]
    pub fn tachyscan_asset(s: &str) -> bool {
        Asset::is_match(s)
    }
    /// The hand-written equivalent.
    #[inline(never)]
    #[must_use]
    pub fn hand_asset(s: &str) -> bool {
        super::hand::asset(s.as_bytes())
    }
}
