//! Generates the `cases.rs` of one shard crate: one pattern type for each
//! test pattern and each variant, two set types (the second with one DFA
//! for its members), and a table that the differential tests walk. Case
//! `i` goes to shard `i % SHARDS`; shards compile in parallel.
//!
//! Sources: the upstream `regex` corpus (`corpus/upstream`), the
//! hand-written corpus (`corpus/patterns.toml`), and seeded random patterns
//! (`TACHYSCAN_DIFF_SEED`, `TACHYSCAN_DIFF_COUNT`).

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use tachyscan_compiler::{ForceBackend, Group, Kind, Options, Split, compile, groups};

/// A test pattern, its options and haystacks, and the variants to compile.
#[derive(Clone)]
struct TestCase {
    origin: String,
    pattern: String,
    kind: Kind,
    case_insensitive: bool,
    unicode: bool,
    line_terminator: u8,
    haystacks: Vec<Vec<u8>>,
    variants: &'static [&'static str],
}

/// `partial` holds group 0 and the even groups: the others become
/// non-capturing.
const VARIANTS_ALL: &[&str] = &[
    "default",
    "bitset",
    "dfa-table",
    "dfa-code",
    "nopre",
    "codepoints",
    "partial",
    "stride",
    "split",
];
const VARIANTS_CORPUS: &[&str] = &["default", "bitset", "partial", "stride", "split"];

/// Keywords that a field takes as a raw identifier.
const KEYWORDS: &[&str] = &[
    "abstract", "as", "async", "await", "become", "box", "break", "const", "continue", "do", "dyn",
    "else", "enum", "extern", "false", "final", "fn", "for", "gen", "if", "impl", "in", "let",
    "loop", "macro", "match", "mod", "move", "mut", "override", "priv", "pub", "ref", "return",
    "static", "struct", "trait", "true", "try", "type", "typeof", "unsafe", "unsized", "use",
    "virtual", "where", "while", "yield",
];

/// The declaration and the access path of the field for group `i`. A
/// named group gives a field of its name where it is an identifier, and
/// `#[group("name")]` where it is not. Other groups give
/// `#[group(i)]`.
fn field(i: usize, g: &Group, all: &[Group], match_ty: &str) -> (String, String) {
    let ty = if g.always {
        format!("{match_ty}<'h>")
    } else {
        format!("Option<{match_ty}<'h>>")
    };
    let mut synth = format!("g{i}");
    while all
        .iter()
        .any(|g| g.name.as_deref() == Some(synth.as_str()))
    {
        synth.insert(0, '_');
    }
    let ident = |n: &str| {
        let mut chars = n.chars();
        n != "_"
            && chars
                .next()
                .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
    };
    // A field name follows `non_snake_case`: other names take the
    // attribute, as a user under the default lints would write them.
    let snake = |n: &str| {
        let t = n.trim_matches('_');
        !t.contains("__") && !t.bytes().any(|b| b.is_ascii_uppercase())
    };
    match g.name.as_deref() {
        Some(n) if ident(n) && snake(n) && !["self", "super", "crate"].contains(&n) => {
            let name = if KEYWORDS.contains(&n) {
                format!("r#{n}")
            } else {
                n.to_string()
            };
            (format!("{name}: {ty}"), name)
        }
        Some(n) => (format!("#[group({n:?})] {synth}: {ty}"), synth),
        None => (format!("#[group({i})] {synth}: {ty}"), synth),
    }
}

/// The `SplitMix64` generator.
struct Rng(u64);
impl Rng {
    const fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    const fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn pick<'a>(&mut self, opts: &[&'a str]) -> &'a str {
        let n = u64::try_from(opts.len()).expect("a short list");
        opts[usize::try_from(self.below(n)).expect("an index of the list")]
    }
}

fn gen_atom(r: &mut Rng, depth: u32, bytes: bool, names: &mut u32) -> String {
    let leaf = depth == 0 || r.below(3) == 0;
    if leaf {
        let opts: &[&str] = if bytes {
            &[
                "a",
                "b",
                ".",
                "[ab]",
                "[^a]",
                "\\b",
                "\\B",
                "^",
                "$",
                "(?-u:\\xFF)",
                "(?-u:[\\x80-\\xFF])",
                "(?-u:\\b)",
                "\\w",
                "a",
                "b",
                "",
            ]
        } else {
            &[
                "a",
                "b",
                ".",
                "[ab]",
                "[^a]",
                "\\b",
                "\\B",
                "^",
                "$",
                "\\A",
                "\\z",
                "é",
                "\\w",
                "\\s",
                "(?m:^)",
                "(?m:$)",
                "(?mR:^)",
                "(?mR:$)",
                "a",
                "b",
                "",
                "\\b{start}",
                "\\b{end}",
            ]
        };
        return r.pick(opts).to_string();
    }
    let inner = gen_alt(r, depth - 1, bytes, names);
    let base = match r.below(6) {
        0 => format!("({inner})"),
        1 => format!("(?:{inner})"),
        2 => {
            *names += 1;
            format!("(?<n{}>{inner})", *names)
        }
        3 => format!("(?i:{inner})"),
        4 => format!("(?U:{inner})"),
        _ => format!("(?s:{inner})"),
    };
    match r.below(9) {
        0 => format!("{base}*"),
        1 => format!("{base}+"),
        2 => format!("{base}?"),
        3 => format!("{base}*?"),
        4 => format!("{base}{{0,2}}"),
        5 => format!("{base}{{1,2}}?"),
        6 => format!("{base}{{2}}"),
        _ => base,
    }
}

fn gen_concat(r: &mut Rng, depth: u32, bytes: bool, names: &mut u32) -> String {
    let n = r.below(4);
    let mut s = String::new();
    for _ in 0..n {
        let a = gen_atom(r, depth, bytes, names);
        s.push_str(&a);
        if !a.is_empty()
            && !a.ends_with('}')
            && !a.ends_with('?')
            && !a.ends_with('*')
            && !a.ends_with('+')
        {
            match r.below(8) {
                0 => s.push('*'),
                1 => s.push('+'),
                2 => s.push('?'),
                3 => s.push_str("*?"),
                _ => {}
            }
        }
    }
    s
}

fn gen_alt(r: &mut Rng, depth: u32, bytes: bool, names: &mut u32) -> String {
    let n = 1 + r.below(3);
    (0..n)
        .map(|_| gen_concat(r, depth, bytes, names))
        .collect::<Vec<_>>()
        .join("|")
}

fn unescape(s: &str) -> Vec<u8> {
    let mut out = Vec::new();
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\'
            && i + 3 < b.len()
            && b[i + 1] == b'x'
            && let Ok(v) = u8::from_str_radix(&s[i + 2..i + 4], 16)
        {
            out.push(v);
            i += 4;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

/// The options of a case, as its `default` variant has them.
const fn opts_of(c: &TestCase) -> Options {
    let mut o = Options::new(c.kind);
    o.case_insensitive = c.case_insensitive;
    o.unicode = c.unicode;
    o.line_terminator = c.line_terminator;
    o
}

/// Number of shard crates.
pub(crate) const SHARDS: usize = 8;

/// The upstream corpus files.
const UPSTREAM: &[&str] = &[
    "anchored",
    "bytes",
    "crazy",
    "crlf",
    "earliest",
    "empty",
    "expensive",
    "flags",
    "iter",
    "line-terminator",
    "misc",
    "multiline",
    "no-unicode",
    "overlapping",
    "regression",
    "substring",
    "unicode",
    "utf8",
    "word-boundary",
    "word-boundary-special",
    "fowler/basic",
    "fowler/nullsubexpr",
    "fowler/repetition",
];

/// An upstream pattern that must not compile: its name, the pattern, and
/// whether it is a text pattern.
type MustFail = (String, String, bool);

/// The single-pattern leftmost-first tests of the upstream corpus, and the
/// patterns that must not compile.
fn upstream(corpus: &Path) -> (Vec<TestCase>, Vec<MustFail>) {
    let mut tests = regex_test::RegexTests::new();
    for g in UPSTREAM {
        let path = corpus.join("upstream").join(format!("{g}.toml"));
        let data = std::fs::read(&path).unwrap();
        tests.load_slice(g, &data).unwrap();
    }
    let mut cases = Vec::new();
    let mut must_fail = Vec::new();
    for t in tests.iter() {
        if t.regexes().len() != 1 {
            continue;
        }
        let pattern = t.regexes()[0].clone();
        let kind = if t.utf8() { Kind::Text } else { Kind::Bytes };
        if kind == Kind::Text && std::str::from_utf8(t.haystack()).is_err() {
            continue;
        }
        if !t.compiles() {
            must_fail.push((t.full_name().to_string(), pattern, kind == Kind::Text));
            continue;
        }
        // regex-test keeps the expected matches private; the upstream
        // engine, which passes this corpus in its own CI, is the oracle.
        if !matches!(t.match_kind(), regex_test::MatchKind::LeftmostFirst) {
            continue;
        }
        cases.push(TestCase {
            origin: format!("upstream:{}", t.full_name()),
            pattern,
            kind,
            case_insensitive: t.case_insensitive(),
            unicode: t.unicode(),
            line_terminator: t.line_terminator(),
            haystacks: vec![t.haystack().to_vec()],
            variants: VARIANTS_CORPUS,
        });
    }
    (cases, must_fail)
}

/// The cases of `corpus/patterns.toml`.
fn hand_written(corpus: &Path) -> Vec<TestCase> {
    let text = std::fs::read_to_string(corpus.join("patterns.toml")).unwrap();
    let table: toml::Table = text.parse().unwrap();
    let flag = |c: &toml::Table, key: &str, default: bool| {
        c.get(key).and_then(toml::Value::as_bool).unwrap_or(default)
    };
    let mut cases = Vec::new();
    for (i, c) in table["case"].as_array().unwrap().iter().enumerate() {
        let c = c.as_table().unwrap();
        let bytes = flag(c, "bytes", false);
        let haystacks = c
            .get("haystacks")
            .and_then(toml::Value::as_array)
            .map(|a| {
                a.iter()
                    .map(|h| {
                        let h = h.as_str().unwrap();
                        if bytes {
                            unescape(h)
                        } else {
                            h.as_bytes().to_vec()
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        cases.push(TestCase {
            origin: format!("hand:{i}"),
            pattern: c["pattern"].as_str().unwrap().replace("\\n", "\n"),
            kind: if bytes { Kind::Bytes } else { Kind::Text },
            case_insensitive: flag(c, "case_insensitive", false),
            unicode: flag(c, "unicode", true),
            line_terminator: c
                .get("line_terminator")
                .and_then(toml::Value::as_integer)
                .map_or(b'\n', |v| {
                    u8::try_from(v).expect("a line terminator is one byte")
                }),
            haystacks,
            variants: VARIANTS_ALL,
        });
    }
    cases
}

/// Random patterns from `TACHYSCAN_DIFF_SEED`, as many as
/// `TACHYSCAN_DIFF_COUNT`.
fn random() -> Vec<TestCase> {
    let seed: u64 = std::env::var("TACHYSCAN_DIFF_SEED")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0x5EED_2026_1206);
    let count: usize = std::env::var("TACHYSCAN_DIFF_COUNT")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(400);
    let mut r = Rng(seed);
    let mut drawn = std::collections::HashSet::new();
    let mut cases = Vec::new();
    while cases.len() < count {
        let bytes = r.below(4) == 0;
        let mut names = 0;
        let p = gen_alt(&mut r, 3, bytes, &mut names);
        if !drawn.insert((p.clone(), bytes)) {
            continue;
        }
        cases.push(TestCase {
            origin: format!("random:{seed}:{}", cases.len() + 1),
            pattern: p,
            kind: if bytes { Kind::Bytes } else { Kind::Text },
            case_insensitive: false,
            unicode: true,
            line_terminator: b'\n',
            haystacks: vec![],
            variants: VARIANTS_ALL,
        });
    }
    cases
}

/// The paths that the generated code of one kind of pattern names.
struct Paths {
    derive: &'static str,
    set_derive: &'static str,
    match_ty: &'static str,
    case_trait: &'static str,
    adapter: &'static str,
    set_adapter: &'static str,
}

const TEXT: Paths = Paths {
    derive: "tachyscan::Regex",
    set_derive: "tachyscan::RegexSet",
    match_ty: "tachyscan::Match",
    case_trait: "TextCase",
    adapter: "Text",
    set_adapter: "TextSet",
};

const BYTES: Paths = Paths {
    derive: "tachyscan::bytes::Regex",
    set_derive: "tachyscan::bytes::RegexSet",
    match_ty: "tachyscan::bytes::Match",
    case_trait: "BytesCase",
    adapter: "Bytes",
    set_adapter: "BytesSet",
};

/// The options that variant `v` adds to the `default` ones.
fn variant_options(v: &str) -> String {
    match v {
        "default" | "partial" => String::new(),
        "nopre" => ", accelerate = false, structured = false, minimize = false".to_string(),
        // TDFA captures as tables; small TDFAs are code by default.
        "dfa-table" => ", backend = \"dfa-table\", dfa_code_max_states = 1".to_string(),
        // Captures with the bit-set automaton on the span.
        "dfa-code" => ", backend = \"dfa-code\", tdfa = false".to_string(),
        // DFAs over code points for every text pattern; large ones as tables.
        "codepoints" => ", codepoints = \"always\", dfa_code_max_states = 16".to_string(),
        // A forward DFA that reads four bytes for each step, with no
        // prefilter and no structured code in front of it.
        "stride" => ", dfa_stride = 4, accelerate = false, structured = false".to_string(),
        // Each branch of a top-level alternation with searches of its own.
        "split" => ", split = \"always\"".to_string(),
        b => format!(", backend = {b:?}"),
    }
}

/// Whether variant `v` of case `c`, whose pattern has `groups` groups,
/// gives code of its own. A forced bit-set automaton does not compile when
/// the pattern has more positions than it holds, `partial` needs a group
/// to drop, a forced stride that builds no table gives the code of
/// `nopre`, and a pattern with no top-level alternation does not split.
fn variant_applies(v: &str, c: &TestCase, groups: usize) -> bool {
    let compiled = |set: fn(&mut Options)| {
        let mut o = opts_of(c);
        set(&mut o);
        compile(&c.pattern, &o)
    };
    match v {
        "bitset" => compiled(|o| o.force = Some(ForceBackend::BitSet)).is_ok(),
        "partial" => groups > 1,
        "stride" => compiled(|o| {
            o.dfa_stride = Some(4);
            o.accelerate = false;
            o.structured = false;
        })
        .is_ok_and(|p| {
            p.explain()
                .to_string()
                .contains("reads 4 bytes for each step")
        }),
        "split" => compiled(|o| o.split = Split::Always)
            .is_ok_and(|p| p.explain().to_string().contains("parts, below")),
        _ => true,
    }
}

/// What the types of every variant of case `i` read.
struct Attrs<'a> {
    i: usize,
    c: &'a TestCase,
    /// The options of the `regex` attribute.
    opts: &'a str,
    /// The groups of the pattern.
    all: &'a [Group],
    paths: &'static Paths,
}

/// The text of one shard's `cases.rs`, in parts.
#[derive(Default)]
struct Shard {
    /// The pattern and set types.
    types: String,
    /// The rows of `CASES`.
    table: String,
    /// The rows of `REJECTED`.
    rejected: String,
}

impl Shard {
    /// Writes the types of case `i` and its row of `CASES`, or its row of
    /// `REJECTED`.
    fn case(&mut self, i: usize, c: &TestCase) {
        if let Err(e) = compile(&c.pattern, &opts_of(c)) {
            writeln!(
                self.rejected,
                "    ({:?}, {:?}, {:?}),",
                c.origin, c.pattern, e.message
            )
            .unwrap();
            return;
        }
        let paths = if c.kind == Kind::Bytes { &BYTES } else { &TEXT };
        let opts = format!(
            "case_insensitive = {}, unicode = {}, line_terminator = {}",
            c.case_insensitive, c.unicode, c.line_terminator
        );
        let all = groups(&c.pattern, &opts_of(c)).unwrap();
        let attrs = Attrs {
            i,
            c,
            opts: &opts,
            all: &all,
            paths,
        };
        let partial: Vec<u32> = (0..u32::try_from(all.len()).expect("a group count"))
            .filter(|g| g % 2 == 0)
            .collect();
        let mut engines = String::new();
        for v in c
            .variants
            .iter()
            .filter(|v| variant_applies(v, c, all.len()))
        {
            if *v == "partial" {
                let mut o = opts_of(c);
                o.kept_groups = Some(partial.clone());
                if let Err(e) = compile(&c.pattern, &o) {
                    writeln!(
                        self.rejected,
                        "    ({:?}, {:?}, {:?}),",
                        format!("{} with groups {partial:?}", c.origin),
                        c.pattern,
                        e.message
                    )
                    .unwrap();
                    continue;
                }
            }
            let held: Vec<usize> = if *v == "partial" {
                partial.iter().map(|&g| g as usize).collect()
            } else {
                (0..all.len()).collect()
            };
            let name = self.pattern_type(&attrs, v, &held);
            write!(
                engines,
                "({v:?}, &tachyscan_fixture_diff::{}({name}Case) as &dyn tachyscan_fixture_diff::Dyn), ",
                paths.adapter
            )
            .unwrap();
        }
        let set_derive = paths.set_derive;
        writeln!(
            self.types,
            "#[derive({set_derive}, Clone, Copy, Debug, PartialEq, Eq)]\n#[regex({opts})]\nenum C{i}Set1 {{ #[regex({:?})] M0 }}\n#[derive({set_derive}, Clone, Copy, Debug, PartialEq, Eq)]\n#[regex({opts}, split = \"never\")]\nenum C{i}Set2 {{ #[regex(\"[ab]\")] M0, #[regex({:?})] M1 }}",
            c.pattern, c.pattern
        )
        .unwrap();
        let set_adapter = paths.set_adapter;
        let sets = format!(
            "&tachyscan_fixture_diff::{set_adapter}(&[C{i}Set1::M0]) as &dyn tachyscan_fixture_diff::DynSet, &tachyscan_fixture_diff::{set_adapter}(&[C{i}Set2::M0, C{i}Set2::M1])"
        );
        let hs: Vec<String> = c.haystacks.iter().map(|h| format!("&{h:?}")).collect();
        writeln!(
            self.table,
            "    tachyscan_fixture_diff::Case {{ origin: {:?}, pattern: {:?}, bytes: {}, case_insensitive: {}, unicode: {}, line_terminator: {}, haystacks: &[{}], engines: &[{}], sets: &[{}] }},",
            c.origin,
            c.pattern,
            c.kind == Kind::Bytes,
            c.case_insensitive,
            c.unicode,
            c.line_terminator,
            hs.join(", "),
            engines,
            sets
        )
        .unwrap();
    }

    /// Writes the pattern type of variant `v` of case `i`, with a field
    /// for each group of `held`, and returns its name.
    fn pattern_type(&mut self, a: &Attrs<'_>, v: &str, held: &[usize]) -> String {
        let Attrs {
            i,
            c,
            opts,
            all,
            paths,
        } = a;
        let name: String = format!("C{i}_{v}")
            .split(['_', '-'])
            .map(|w| {
                let mut w = w.to_string();
                w[..1].make_ascii_uppercase();
                w
            })
            .collect();
        let extra = variant_options(v);
        let fields: Vec<(String, String)> = held
            .iter()
            .map(|&g| field(g, &all[g], all, paths.match_ty))
            .collect();
        let decls: Vec<&str> = fields.iter().map(|f| f.0.as_str()).collect();
        let spans: Vec<String> = fields
            .iter()
            .map(|f| format!("tachyscan_fixture_diff::Field::span(&p.{})", f.1))
            .collect();
        writeln!(
            self.types,
            "#[derive({})]\n#[regex({:?}, {opts}{extra})]\nstruct {name}<'h> {{ {} }}\n#[derive(Debug)]\nstruct {name}Case;\nimpl tachyscan_fixture_diff::{} for {name}Case {{\n    type Pattern<'h> = {name}<'h>;\n    const GROUPS: &'static [usize] = &{held:?};\n    fn spans(p: &{name}<'_>) -> tachyscan_fixture_diff::Caps {{ vec![{}] }}\n}}",
            paths.derive,
            c.pattern,
            decls.join(", "),
            paths.case_trait,
            spans.join(", ")
        )
        .unwrap();
        name
    }
}

/// The rows of `MUST_FAIL`.
fn must_fail_rows(must_fail: &[MustFail]) -> String {
    let mut rows = String::new();
    for (name, p, text) in must_fail {
        let ours_rejects = compile(
            p,
            &Options::new(if *text { Kind::Text } else { Kind::Bytes }),
        )
        .is_err();
        writeln!(rows, "    ({name:?}, {p:?}, {text}, {ours_rejects}),").unwrap();
    }
    rows
}

/// Writes `cases.rs` for shard `shard` into `OUT_DIR`.
pub(crate) fn generate(shard: usize) {
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../../..");
    let corpus = root.join("corpus");
    println!("cargo:rerun-if-changed={}", corpus.display());
    println!("cargo:rerun-if-env-changed=TACHYSCAN_DIFF_SEED");
    println!("cargo:rerun-if-env-changed=TACHYSCAN_DIFF_COUNT");
    let (mut cases, must_fail) = upstream(&corpus);
    cases.extend(hand_written(&corpus));
    cases.extend(random());
    let mut out = Shard::default();
    for (i, c) in cases
        .iter()
        .enumerate()
        .filter(|(i, _)| i % SHARDS == shard)
    {
        out.case(i, c);
    }
    // The patterns that must fail are not split: shard 0 checks them all.
    let mf = if shard == 0 {
        must_fail_rows(&must_fail)
    } else {
        String::new()
    };
    let Shard {
        types,
        table,
        rejected,
    } = out;
    let all = format!(
        "{types}\n/// The cases of this shard.\npub static CASES: &[tachyscan_fixture_diff::Case] = &[\n{table}];\n\n/// Patterns that upstream compiles and this compiler rejects.\npub static REJECTED: &[(&str, &str, &str)] = &[\n{rejected}];\n\n/// Upstream corpus patterns that must not compile: name, pattern, text,\n/// and whether this compiler rejects it.\npub static MUST_FAIL: &[(&str, &str, bool, bool)] = &[\n{mf}];\n"
    );
    let dest = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("cases.rs");
    std::fs::write(dest, all).unwrap();
}
