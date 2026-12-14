//! Compiles each pattern of `benches.tsv` as `#[derive(bytes::Regex)]`
//! compiles it. Writes the engine's `patterns.rs` with one derive for each
//! pattern that compiles, `accepted.txt` with the benchmarks that tachyscan
//! runs, and `skipped.tsv` with each other benchmark and its error.
//!
//! Usage: `tachyscan_rebar_check BENCHES_TSV OUT_DIR`

use std::{collections::BTreeMap, fmt::Write as _, fs};

use tachyscan_compiler::{compile, groups, Kind, Options};

/// The pattern text and its two flags.
type Key = (String, bool, bool);

fn unhex(s: &str) -> String {
    let bytes = (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).expect("hex"))
        .collect();
    String::from_utf8(bytes).expect("rebar patterns are UTF-8")
}

/// The one pattern of `patterns`, as `regex-automata`'s `build_many`
/// searches them: leftmost-first, earlier patterns first. The runner
/// joins the patterns of a benchmark the same way.
fn join(patterns: &[String]) -> String {
    match patterns {
        [one] => one.clone(),
        many => many
            .iter()
            .map(|p| format!("(?:{p})"))
            .collect::<Vec<_>>()
            .join("|"),
    }
}

/// The number of groups, group 0 included, when the pattern compiles.
fn check(key: &Key, captures: bool) -> Result<usize, String> {
    let (pattern, ci, unicode) = key;
    let mut opts = Options::new(Kind::Bytes);
    opts.case_insensitive = *ci;
    opts.unicode = *unicode;
    let n = groups(pattern, &opts).map_err(|e| e.to_string())?.len();
    let last = u32::try_from(n).expect("few groups");
    opts.kept_groups = Some(if captures {
        (1..last).collect()
    } else {
        Vec::new()
    });
    compile(pattern, &opts).map_err(|e| e.to_string())?;
    Ok(n)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let [_, input, out] = &args[..] else {
        panic!("usage: tachyscan_rebar_check BENCHES_TSV OUT_DIR");
    };
    let mut plain: BTreeMap<Key, Result<usize, String>> = BTreeMap::new();
    let mut caps: BTreeMap<Key, Result<usize, String>> = BTreeMap::new();
    let (mut accepted, mut skipped) = (String::new(), String::new());
    for line in fs::read_to_string(input).expect("benches.tsv").lines() {
        let f: Vec<&str> = line.split('\t').collect();
        let (name, model) = (f[0], f[1]);
        let patterns: Vec<String> = f[4]
            .split(',')
            .filter(|p| !p.is_empty())
            .map(unhex)
            .collect();
        if patterns.is_empty() {
            writeln!(skipped, "{name}\tno pattern").unwrap();
            continue;
        }
        let key = (join(&patterns), f[2] == "true", f[3] == "true");
        let captures = model.ends_with("-captures");
        let table = if captures { &mut caps } else { &mut plain };
        let result = table
            .entry(key.clone())
            .or_insert_with(|| check(&key, captures));
        match result {
            Ok(_) => writeln!(accepted, "{name}").unwrap(),
            Err(e) => writeln!(skipped, "{name}\t{}", e.replace(['\n', '\t'], " ")).unwrap(),
        }
        eprintln!(
            "check: {name}: {}",
            if result.is_ok() { "ok" } else { "skipped" }
        );
    }
    fs::write(format!("{out}/patterns.rs"), code(&plain, &caps)).unwrap();
    fs::write(format!("{out}/accepted.txt"), accepted).unwrap();
    fs::write(format!("{out}/skipped.tsv"), skipped).unwrap();
}

/// The derives and the table of `patterns.rs`.
fn code(
    plain: &BTreeMap<Key, Result<usize, String>>,
    caps: &BTreeMap<Key, Result<usize, String>>,
) -> String {
    let mut s = String::from("// Written by `tachyscan_rebar_check` from `benches.tsv`.\n\n");
    let mut entries: BTreeMap<&Key, (Option<usize>, Option<usize>)> = BTreeMap::new();
    for (i, key) in plain
        .iter()
        .filter(|(_, r)| r.is_ok())
        .map(|(k, _)| k)
        .enumerate()
    {
        let (pattern, ci, unicode) = key;
        writeln!(s, "#[derive(Regex)]\n#[regex({pattern:?}, case_insensitive = {ci}, unicode = {unicode})]\npub struct P{i};\n").unwrap();
        entries.entry(key).or_default().0 = Some(i);
    }
    for (i, (key, n)) in caps
        .iter()
        .filter_map(|(k, r)| r.as_ref().ok().map(|n| (k, *n)))
        .enumerate()
    {
        let (pattern, ci, unicode) = key;
        let fields: Vec<String> = (1..n)
            .map(|g| format!("#[group({g})] Option<bytes::Match<'h>>"))
            .collect();
        let sum = (0..n - 1).fold(String::new(), |mut sum, f| {
            write!(sum, " + usize::from(c.{f}.is_some())").unwrap();
            sum
        });
        let (decl, count) = if n == 1 {
            (
                format!("pub struct C{i};"),
                format!("C{i}::captures_iter(h).count()"),
            )
        } else {
            (
                format!("pub struct C{i}<'h>({});", fields.join(", ")),
                format!("C{i}::captures_iter(h).map(|c| 1{sum}).sum()"),
            )
        };
        writeln!(
            s,
            "#[derive(Regex)]\n#[regex({pattern:?}, case_insensitive = {ci}, unicode = {unicode})]\n{decl}\n\n\
             fn c{i}(h: &[u8]) -> usize {{\n    {count}\n}}\n\n\
             fn c{i}_grep(h: &[u8]) -> usize {{\n    h.lines().map(c{i}).sum()\n}}\n"
        )
        .unwrap();
        entries.entry(key).or_default().1 = Some(i);
    }
    s.push_str("pub static TABLE: &[Entry] = &[\n");
    for ((pattern, ci, unicode), (p, c)) in entries {
        let plain = p.map_or_else(|| "None".to_string(), |i| {
            format!("Some(Plain {{ count: count::<P{i}>, spans: spans::<P{i}>, grep: grep::<P{i}> }})")
        });
        let captures = c.map_or_else(
            || "None".to_string(),
            |i| format!("Some(Captures {{ count: c{i}, grep: c{i}_grep }})"),
        );
        writeln!(
            s,
            "    Entry {{\n        pattern: {pattern:?},\n        case_insensitive: {ci},\n        unicode: {unicode},\n        plain: {plain},\n        captures: {captures},\n    }},"
        )
        .unwrap();
    }
    s.push_str("];\n");
    s
}
