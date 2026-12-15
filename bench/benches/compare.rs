//! Each group runs one workload over the same input through every engine
//! that supports it. All results feed a checksum that `check` compares
//! across engines before timing, so no engine is faster by doing less work.

use criterion::{BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};
use matchers::{
    Alternation, AlternationBitset, Asset, AssetBitset, AssetTable, Config, ConfigBitset, Date,
    DateBitset, DateFull, Decimal, Email, EmailBitset, IngWord, Ipv4, JsonString, Line, LineAscii,
    Literal, LiteralBitset, LiteralTable, NameOrDate, NameOrDateWhole, Word, WordAscii,
};
use regex_automata::dfa::Automaton;
use regex_automata::{Anchored, Input};
use std::hint::black_box;
use tachyscan::{Regex, RegexSet};
#[cfg(feature = "hyperscan")]
use tachyscan_bench::hyperscan;
use tachyscan_bench::{LINE_PATTERNS, LINE_PATTERNS_ASCII, aot, hand, input};

mod matchers {
    use tachyscan::{Match, Regex, RegexSet};

    /// Structured code.
    #[derive(Regex)]
    #[regex(r"\A[A-Z]{2}[0-9]{4}\z")]
    pub(crate) struct Asset;

    #[derive(Regex)]
    #[regex(r"\A[A-Z]{2}[0-9]{4}\z", backend = "bitset")]
    pub(crate) struct AssetBitset;

    #[derive(Regex)]
    #[regex(r"\A[A-Z]{2}[0-9]{4}\z", backend = "dfa-table")]
    pub(crate) struct AssetTable;

    /// The strings that `Ipv4Addr::from_str` accepts: four decimal octets
    /// up to 255, with no leading zero.
    #[derive(Regex)]
    #[regex(
        r"\A(?:(?:25[0-5]|2[0-4][0-9]|1[0-9]{2}|[1-9]?[0-9])\.){3}(?:25[0-5]|2[0-4][0-9]|1[0-9]{2}|[1-9]?[0-9])\z"
    )]
    pub(crate) struct Ipv4;

    #[derive(Regex)]
    #[regex(r"(?<y>[0-9]{4})-(?<m>[0-9]{2})-(?<d>[0-9]{2})")]
    pub(crate) struct Date<'h> {
        pub y: Match<'h>,
        pub m: Match<'h>,
        pub d: Match<'h>,
    }

    #[derive(Regex)]
    #[regex(r"(?<y>[0-9]{4})-(?<m>[0-9]{2})-(?<d>[0-9]{2})", backend = "bitset")]
    pub(crate) struct DateBitset<'h> {
        pub y: Match<'h>,
        pub m: Match<'h>,
        pub d: Match<'h>,
    }

    #[derive(Regex)]
    #[regex(r"\A([0-9]{4})-([0-9]{2})-([0-9]{2})\z")]
    pub(crate) struct DateFull<'h>(pub &'h str, pub &'h str, pub &'h str);

    #[derive(Regex)]
    #[regex("Sherlock Holmes")]
    pub(crate) struct Literal;

    #[derive(Regex)]
    #[regex("Sherlock Holmes", backend = "bitset")]
    pub(crate) struct LiteralBitset;

    #[derive(Regex)]
    #[regex("Sherlock Holmes", backend = "dfa-table")]
    pub(crate) struct LiteralTable;

    #[derive(Regex)]
    #[regex("Holmes|Watson|Moriarty|Lestrade")]
    pub(crate) struct Alternation;

    #[derive(Regex)]
    #[regex("Holmes|Watson|Moriarty|Lestrade", backend = "bitset")]
    pub(crate) struct AlternationBitset;

    /// Captures that are not one-pass: tagged DFAs.
    #[derive(Regex)]
    #[regex(r"(?m)^([a-z_]+)\s*=\s*(.*?)\s*$")]
    pub(crate) struct Config<'h> {
        #[group(0)]
        pub line: Match<'h>,
        #[group(1)]
        pub key: Match<'h>,
        #[group(2)]
        pub value: Match<'h>,
    }

    #[derive(Regex)]
    #[regex(r"(?m)^([a-z_]+)\s*=\s*(.*?)\s*$", tdfa = false)]
    pub(crate) struct ConfigBitset<'h> {
        #[group(0)]
        pub line: Match<'h>,
        #[group(1)]
        pub key: Match<'h>,
        #[group(2)]
        pub value: Match<'h>,
    }

    #[derive(Regex)]
    #[regex(r"(\w+)@(\w+)\.(\w+)")]
    pub(crate) struct Email<'h> {
        #[group(0)]
        pub address: Match<'h>,
        #[group(1)]
        pub user: Match<'h>,
        #[group(2)]
        pub host: Match<'h>,
        #[group(3)]
        pub tld: Match<'h>,
    }

    #[derive(Regex)]
    #[regex(r"(\w+)@(\w+)\.(\w+)", tdfa = false)]
    pub(crate) struct EmailBitset<'h> {
        #[group(0)]
        pub address: Match<'h>,
        #[group(1)]
        pub user: Match<'h>,
        #[group(2)]
        pub host: Match<'h>,
        #[group(3)]
        pub tld: Match<'h>,
    }

    #[derive(Regex)]
    #[regex(r"\w+")]
    pub(crate) struct Word;

    #[derive(Regex)]
    #[regex(r"(?-u:\w)+")]
    pub(crate) struct WordAscii;

    /// An inner literal: `memchr` finds the `ing`, a reverse DFA the word.
    /// The forward DFA has few states and no state to jump out of: a shuffle
    /// DFA steps it.
    #[derive(Regex)]
    #[regex(r"(?-u)\b[a-z]+ing\b")]
    pub(crate) struct IngWord;

    /// An inner literal: the packed search finds `.0` to `.9`, a reverse DFA the digits.
    #[derive(Regex)]
    #[regex(r"(?-u)\b[0-9]{1,3}\.[0-9]{1,3}\b")]
    pub(crate) struct Decimal;

    /// Two parts: a search for both names, and structured code for the
    /// dates.
    #[derive(Regex)]
    #[regex(r"Holmes|Watson|[0-9]{4}-[0-9]{2}-[0-9]{2}")]
    pub(crate) struct NameOrDate;

    #[derive(Regex)]
    #[regex(r"Holmes|Watson|[0-9]{4}-[0-9]{2}-[0-9]{2}", split = "never")]
    pub(crate) struct NameOrDateWhole;

    /// A JSON string: a set search skips the text inside it.
    #[derive(Regex)]
    #[regex(r#""(?:[^"\\\x00-\x1F]|\\.)*""#)]
    pub(crate) struct JsonString;

    /// The patterns of `LINE_PATTERNS`, in order.
    #[derive(RegexSet)]
    pub(crate) enum Line {
        #[regex("Holmes")]
        Holmes,
        #[regex("Watson")]
        Watson,
        #[regex(r"[0-9]{4}-[0-9]{2}-[0-9]{2}")]
        Date,
        #[regex(r"\bstreet\b")]
        Street,
        #[regex("café")]
        Cafe,
    }

    /// The patterns of `LINE_PATTERNS_ASCII`, in order.
    #[derive(RegexSet)]
    pub(crate) enum LineAscii {
        #[regex("Holmes")]
        Holmes,
        #[regex("Watson")]
        Watson,
        #[regex(r"[0-9]{4}-[0-9]{2}-[0-9]{2}")]
        Date,
        #[regex(r"(?-u:\b)street(?-u:\b)")]
        Street,
        #[regex("café")]
        Cafe,
    }
}

fn check<T: PartialEq + std::fmt::Debug>(name: &str, results: &[(&str, T)]) {
    for (engine, r) in &results[1..] {
        assert_eq!(
            r, &results[0].1,
            "{name}: {engine} disagrees with {}",
            results[0].0
        );
    }
}

fn full_match_ids(c: &mut Criterion) {
    let ids = input::ids(10_000, 1);
    let bytes: usize = ids.iter().map(String::len).sum();
    let re = regex::Regex::new(r"\A[A-Z]{2}[0-9]{4}\z").unwrap();
    let aot = aot::asset();
    let safe = safe_regex::regex!(br"[A-Z][A-Z][0-9][0-9][0-9][0-9]");
    let aot_match = |s: &str| {
        aot.try_search_fwd(&Input::new(s).anchored(Anchored::Yes))
            .unwrap()
            .is_some()
    };
    let count = |f: &dyn Fn(&str) -> bool| ids.iter().filter(|s| f(s)).count();
    let results = vec![
        ("hand", count(&|s| hand::asset(s.as_bytes()))),
        ("tachyscan", count(&|s| Asset::is_match(s))),
        ("tachyscan-bitset", count(&|s| AssetBitset::is_match(s))),
        ("tachyscan-table", count(&|s| AssetTable::is_match(s))),
        ("regex", count(&|s| re.is_match(s))),
        ("aot-table", count(&aot_match)),
        ("safe-regex", count(&|s| safe.is_match(s.as_bytes()))),
    ];
    #[cfg(feature = "hyperscan")]
    let hs = hyperscan::Hyperscan::new(&[r"\A[A-Z]{2}[0-9]{4}\z"], hyperscan::SINGLEMATCH);
    #[cfg(feature = "hyperscan")]
    let results: Vec<_> = results
        .into_iter()
        .chain([("hyperscan", count(&|s| hs.is_match(s.as_bytes())))])
        .collect();
    check("full_match_ids", &results);
    let mut g = c.benchmark_group("full_match_ids");
    g.throughput(Throughput::Bytes(bytes as u64));
    g.bench_function("hand", |b| {
        b.iter(|| count(&|s| hand::asset(black_box(s).as_bytes())));
    });
    g.bench_function("tachyscan", |b| {
        b.iter(|| count(&|s| Asset::is_match(black_box(s))));
    });
    g.bench_function("tachyscan-bitset", |b| {
        b.iter(|| count(&|s| AssetBitset::is_match(black_box(s))));
    });
    g.bench_function("tachyscan-table", |b| {
        b.iter(|| count(&|s| AssetTable::is_match(black_box(s))));
    });
    g.bench_function("regex", |b| {
        b.iter(|| count(&|s| re.is_match(black_box(s))));
    });
    g.bench_function("aot-table", |b| {
        b.iter(|| count(&|s| aot_match(black_box(s))));
    });
    g.bench_function("safe-regex", |b| {
        b.iter(|| count(&|s| safe.is_match(black_box(s).as_bytes())));
    });
    #[cfg(feature = "hyperscan")]
    g.bench_function("hyperscan", |b| {
        b.iter(|| count(&|s| hs.is_match(black_box(s).as_bytes())));
    });
    g.finish();
}

/// Is each string an IPv4 address? The pattern against std's parser.
fn ipv4_full_match(c: &mut Criterion) {
    let addrs = input::ipv4(10_000, 8);
    let bytes: usize = addrs.iter().map(String::len).sum();
    let re = regex::Regex::new(Ipv4::PATTERN).unwrap();
    let count = |f: &dyn Fn(&str) -> bool| addrs.iter().filter(|s| f(s)).count();
    let parse = |s: &str| s.parse::<std::net::Ipv4Addr>().is_ok();
    let results = vec![
        ("tachyscan", count(&|s| Ipv4::is_match(s))),
        ("regex", count(&|s| re.is_match(s))),
        ("std-parse", count(&parse)),
        ("hand", count(&|s| hand::ipv4(s.as_bytes()))),
    ];
    #[cfg(feature = "hyperscan")]
    let hs = hyperscan::Hyperscan::new(&[Ipv4::PATTERN], hyperscan::SINGLEMATCH);
    #[cfg(feature = "hyperscan")]
    let results: Vec<_> = results
        .into_iter()
        .chain([("hyperscan", count(&|s| hs.is_match(s.as_bytes())))])
        .collect();
    check("ipv4_full_match", &results);
    let mut g = c.benchmark_group("ipv4_full_match");
    g.throughput(Throughput::Bytes(bytes as u64));
    g.bench_function("tachyscan", |b| {
        b.iter(|| count(&|s| Ipv4::is_match(black_box(s))));
    });
    g.bench_function("regex", |b| {
        b.iter(|| count(&|s| re.is_match(black_box(s))));
    });
    g.bench_function("std-parse", |b| b.iter(|| count(&|s| parse(black_box(s)))));
    g.bench_function("hand", |b| {
        b.iter(|| count(&|s| hand::ipv4(black_box(s).as_bytes())));
    });
    #[cfg(feature = "hyperscan")]
    g.bench_function("hyperscan", |b| {
        b.iter(|| count(&|s| hs.is_match(black_box(s).as_bytes())));
    });
    g.finish();
}

fn date_captures(c: &mut Criterion) {
    let text = input::prose(1 << 20, 2);
    let re = regex::Regex::new(r"(?<y>[0-9]{4})-(?<m>[0-9]{2})-(?<d>[0-9]{2})").unwrap();
    let tachyscan = |h: &str| {
        Date::captures_iter(h)
            .map(|d| d.y.start() + d.m.start() + d.d.start())
            .sum::<usize>()
    };
    let bitset = |h: &str| {
        DateBitset::captures_iter(h)
            .map(|d| d.y.start() + d.m.start() + d.d.start())
            .sum::<usize>()
    };
    let rx = |h: &str| {
        re.captures_iter(h)
            .map(|c| {
                c.get(1).unwrap().start() + c.get(2).unwrap().start() + c.get(3).unwrap().start()
            })
            .sum::<usize>()
    };
    check(
        "date_captures",
        &[
            ("hand", hand::dates(text.as_bytes())),
            ("tachyscan", tachyscan(&text)),
            ("tachyscan-bitset", bitset(&text)),
            ("regex", rx(&text)),
        ],
    );
    let mut g = c.benchmark_group("date_captures");
    g.throughput(Throughput::Bytes(text.len() as u64));
    g.sample_size(20);
    g.bench_function("hand", |b| {
        b.iter(|| hand::dates(black_box(text.as_bytes())));
    });
    g.bench_function("tachyscan", |b| b.iter(|| tachyscan(black_box(&text))));
    g.bench_function("tachyscan-bitset", |b| b.iter(|| bitset(black_box(&text))));
    g.bench_function("regex", |b| b.iter(|| rx(black_box(&text))));
    g.finish();
}

fn full_captures_dates(c: &mut Criterion) {
    let text = input::prose(1 << 18, 3);
    let dates: Vec<&str> = Date::find_iter(&text).map(|m| m.as_str()).collect();
    let re = regex::Regex::new(r"\A([0-9]{4})-([0-9]{2})-([0-9]{2})\z").unwrap();
    let safe = safe_regex::regex!(br"([0-9][0-9][0-9][0-9])-([0-9][0-9])-([0-9][0-9])");
    let tachyscan = || {
        dates
            .iter()
            .map(|s| DateFull::captures(s).map_or(0, |c| c.0.len() + c.1.len() + c.2.len()))
            .sum::<usize>()
    };
    let rx = || {
        dates
            .iter()
            .map(|s| {
                re.captures(s)
                    .map_or(0, |c| c[1].len() + c[2].len() + c[3].len())
            })
            .sum::<usize>()
    };
    let sf = || {
        dates
            .iter()
            .map(|s| {
                safe.match_slices(s.as_bytes())
                    .map_or(0, |(y, m, d)| y.len() + m.len() + d.len())
            })
            .sum::<usize>()
    };
    check(
        "full_captures_dates",
        &[
            ("tachyscan", tachyscan()),
            ("regex", rx()),
            ("safe-regex", sf()),
        ],
    );
    let mut g = c.benchmark_group("full_captures_dates");
    g.throughput(Throughput::Elements(dates.len() as u64));
    g.bench_function("tachyscan", |b| b.iter(tachyscan));
    g.bench_function("regex", |b| b.iter(rx));
    g.bench_function("safe-regex", |b| b.iter(sf));
    g.finish();
}

/// An engine of a workload: its name, and a sum of what it finds in a
/// haystack.
type Engine<'a> = (&'static str, Box<dyn Fn(&str) -> usize + 'a>);

/// Checks that every engine gives the same sum on `text`, then times each
/// engine in the group `name`.
fn compare(c: &mut Criterion, name: &str, text: &str, engines: &[Engine<'_>]) {
    let results: Vec<(&str, usize)> = engines.iter().map(|(e, f)| (*e, f(text))).collect();
    check(name, &results);
    let mut g = c.benchmark_group(name);
    g.throughput(Throughput::Bytes(text.len() as u64));
    g.sample_size(20);
    for (e, f) in engines {
        g.bench_with_input(BenchmarkId::from_parameter(e), text, |b, t| {
            b.iter(|| f(black_box(t)));
        });
    }
    g.finish();
}

/// `regex` on `pattern`: the number of matches.
fn upstream_count(pattern: &str) -> Engine<'static> {
    let re = regex::Regex::new(pattern).unwrap();
    ("regex", Box::new(move |h: &str| re.find_iter(h).count()))
}

/// Hyperscan on `pattern`: the number of match ends. In the workloads that
/// use it no two matches overlap, so it counts the same matches. Its
/// patterns are ASCII without `(?-u)`.
#[cfg(feature = "hyperscan")]
fn hyperscan_count(pattern: &str) -> Engine<'static> {
    let db = hyperscan::Hyperscan::new(&[pattern], 0);
    ("hyperscan", Box::new(move |h: &str| db.count(h.as_bytes())))
}

/// The engines of each workload of `count_matches`.
fn count_workloads() -> Vec<(&'static str, Vec<Engine<'static>>)> {
    let (aot_lit, aot_alt) = (aot::literal(), aot::alternation());
    vec![
        (
            "literal",
            vec![
                (
                    "hand-memmem",
                    Box::new(|h: &str| hand::literal(h.as_bytes(), b"Sherlock Holmes")),
                ),
                (
                    "tachyscan",
                    Box::new(|h: &str| Literal::find_iter(h).count()),
                ),
                (
                    "tachyscan-table",
                    Box::new(|h: &str| LiteralTable::find_iter(h).count()),
                ),
                (
                    "tachyscan-bitset",
                    Box::new(|h: &str| LiteralBitset::find_iter(h).count()),
                ),
                upstream_count("Sherlock Holmes"),
                (
                    "aot-table",
                    Box::new(move |h: &str| aot_lit.find_iter(h.as_bytes()).count()),
                ),
                #[cfg(feature = "hyperscan")]
                hyperscan_count("Sherlock Holmes"),
            ],
        ),
        (
            "alternation",
            vec![
                (
                    "tachyscan",
                    Box::new(|h: &str| Alternation::find_iter(h).count()),
                ),
                (
                    "tachyscan-bitset",
                    Box::new(|h: &str| AlternationBitset::find_iter(h).count()),
                ),
                upstream_count("Holmes|Watson|Moriarty|Lestrade"),
                (
                    "aot-table",
                    Box::new(move |h: &str| aot_alt.find_iter(h.as_bytes()).count()),
                ),
                #[cfg(feature = "hyperscan")]
                hyperscan_count("Holmes|Watson|Moriarty|Lestrade"),
            ],
        ),
        (
            "unicode_word",
            vec![
                ("tachyscan", Box::new(|h: &str| Word::find_iter(h).count())),
                upstream_count(r"\w+"),
            ],
        ),
        (
            "ascii_word",
            vec![
                (
                    "tachyscan",
                    Box::new(|h: &str| WordAscii::find_iter(h).count()),
                ),
                upstream_count(r"(?-u:\w)+"),
            ],
        ),
        (
            "ing_words",
            vec![
                (
                    "tachyscan",
                    Box::new(|h: &str| IngWord::find_iter(h).count()),
                ),
                upstream_count(IngWord::PATTERN),
                #[cfg(feature = "hyperscan")]
                hyperscan_count(r"\b[a-z]+ing\b"),
            ],
        ),
        (
            "decimals",
            vec![
                (
                    "tachyscan",
                    Box::new(|h: &str| Decimal::find_iter(h).count()),
                ),
                upstream_count(Decimal::PATTERN),
                #[cfg(feature = "hyperscan")]
                hyperscan_count(r"\b[0-9]{1,3}\.[0-9]{1,3}\b"),
            ],
        ),
    ]
}

/// A pattern in parts, and `tachyscan-whole`: the same pattern as one
/// search.
fn names_dates() -> Vec<Engine<'static>> {
    vec![
        (
            "tachyscan",
            Box::new(|h: &str| NameOrDate::find_iter(h).count()),
        ),
        (
            "tachyscan-whole",
            Box::new(|h: &str| NameOrDateWhole::find_iter(h).count()),
        ),
        upstream_count(NameOrDate::PATTERN),
        #[cfg(feature = "hyperscan")]
        hyperscan_count(NameOrDate::PATTERN),
    ]
}

fn count_matches(c: &mut Criterion) {
    let text = input::prose(1 << 20, 4);
    for (name, engines) in count_workloads()
        .into_iter()
        .chain([("names_dates", names_dates())])
    {
        compare(c, &format!("count_{name}"), &text, &engines);
    }
}

fn json_strings(c: &mut Criterion) {
    let text = input::json(1 << 20, 9);
    let engines: [Engine<'_>; 2] = [
        (
            "tachyscan",
            Box::new(|h: &str| JsonString::find_iter(h).count()),
        ),
        upstream_count(JsonString::PATTERN),
    ];
    compare(c, "count_json_strings", &text, &engines);
}

/// `count_ing_words` on words that all hold `ing`: a candidate about every
/// 7 bytes.
fn ing_dense(c: &mut Criterion) {
    let text = input::ing_words(1 << 20, 10);
    let engines: Vec<Engine<'_>> = vec![
        (
            "tachyscan",
            Box::new(|h: &str| IngWord::find_iter(h).count()),
        ),
        upstream_count(IngWord::PATTERN),
        #[cfg(feature = "hyperscan")]
        hyperscan_count(r"\b[a-z]+ing\b"),
    ];
    compare(c, "count_ing_dense", &text, &engines);
}

/// Captures of patterns that are not one-pass: the sum of every group's
/// offsets.
fn ambiguous_captures(c: &mut Criterion) {
    fn sum<'h>(groups: impl IntoIterator<Item = tachyscan::Match<'h>>) -> usize {
        groups.into_iter().map(|m| m.start() + m.end()).sum()
    }
    let config = input::config(1 << 20, 6);
    let emails = input::emails(1 << 20, 7);
    let kv = regex::Regex::new(r"(?m)^([a-z_]+)\s*=\s*(.*?)\s*$").unwrap();
    let em = regex::Regex::new(r"(\w+)@(\w+)\.(\w+)").unwrap();
    let up = |c: regex::Captures<'_>| {
        c.iter()
            .flatten()
            .map(|m| m.start() + m.end())
            .sum::<usize>()
    };
    let workloads: Vec<(&str, &str, Vec<Engine<'_>>)> = vec![
        (
            "captures_config",
            &config,
            vec![
                (
                    "tachyscan",
                    Box::new(|h: &str| {
                        Config::captures_iter(h)
                            .map(|c| sum([c.line, c.key, c.value]))
                            .sum()
                    }),
                ),
                (
                    "tachyscan-bitset",
                    Box::new(|h: &str| {
                        ConfigBitset::captures_iter(h)
                            .map(|c| sum([c.line, c.key, c.value]))
                            .sum()
                    }),
                ),
                (
                    "regex",
                    Box::new(|h: &str| kv.captures_iter(h).map(up).sum()),
                ),
            ],
        ),
        (
            "captures_email",
            &emails,
            vec![
                (
                    "tachyscan",
                    Box::new(|h: &str| {
                        Email::captures_iter(h)
                            .map(|c| sum([c.address, c.user, c.host, c.tld]))
                            .sum()
                    }),
                ),
                (
                    "tachyscan-bitset",
                    Box::new(|h: &str| {
                        EmailBitset::captures_iter(h)
                            .map(|c| sum([c.address, c.user, c.host, c.tld]))
                            .sum()
                    }),
                ),
                (
                    "regex",
                    Box::new(|h: &str| em.captures_iter(h).map(up).sum()),
                ),
            ],
        ),
        (
            "find_email",
            &emails,
            vec![
                (
                    "tachyscan",
                    Box::new(|h: &str| Email::find_iter(h).map(|m| m.start() + m.end()).sum()),
                ),
                (
                    "regex",
                    Box::new(|h: &str| em.find_iter(h).map(|m| m.start() + m.end()).sum()),
                ),
            ],
        ),
    ];
    for (name, text, engines) in &workloads {
        compare(c, name, text, engines);
    }
}

/// Which patterns of a set match each line, summed as bit masks: with
/// the Unicode `\b` of `LINE_PATTERNS`, and with the ASCII `\b` of
/// `LINE_PATTERNS_ASCII`.
fn set_matches(c: &mut Criterion) {
    let text = input::prose(1 << 20, 5);
    let set = regex::RegexSet::new(LINE_PATTERNS).unwrap();
    let set_ascii = regex::RegexSet::new(LINE_PATTERNS_ASCII).unwrap();
    let mask = |it: &mut dyn Iterator<Item = usize>| it.fold(0usize, |m, i| m | 1 << i);
    let unicode: Vec<Engine<'_>> = vec![
        (
            "tachyscan",
            Box::new(|h: &str| {
                h.lines()
                    .map(|l| mask(&mut Line::matches(l).into_iter().map(|m| m as usize)))
                    .sum()
            }),
        ),
        (
            "regex",
            Box::new(|h: &str| {
                h.lines()
                    .map(|l| mask(&mut set.matches(l).into_iter()))
                    .sum()
            }),
        ),
    ];
    // The `\b` of Hyperscan is ASCII.
    #[cfg(feature = "hyperscan")]
    let hs = hyperscan::Hyperscan::new(LINE_PATTERNS, hyperscan::SINGLEMATCH);
    let ascii: Vec<Engine<'_>> = vec![
        (
            "tachyscan",
            Box::new(|h: &str| {
                h.lines()
                    .map(|l| mask(&mut LineAscii::matches(l).into_iter().map(|m| m as usize)))
                    .sum()
            }),
        ),
        (
            "regex",
            Box::new(|h: &str| {
                h.lines()
                    .map(|l| mask(&mut set_ascii.matches(l).into_iter()))
                    .sum()
            }),
        ),
        #[cfg(feature = "hyperscan")]
        (
            "hyperscan",
            Box::new(|h: &str| {
                h.lines()
                    .map(|l| {
                        let mut m = 0usize;
                        hs.scan(l.as_bytes(), |id, _| {
                            m |= 1 << id;
                            true
                        });
                        m
                    })
                    .sum()
            }),
        ),
    ];
    compare(c, "set_lines", &text, &unicode);
    compare(c, "set_lines_ascii", &text, &ascii);
}

criterion_group!(
    benches,
    ambiguous_captures,
    set_matches,
    full_match_ids,
    ipv4_full_match,
    date_captures,
    full_captures_dates,
    count_matches,
    ing_dense,
    json_strings
);
criterion_main!(benches);
