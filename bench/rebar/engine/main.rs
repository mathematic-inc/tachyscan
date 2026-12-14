//! The rebar runner for tachyscan.
//!
//! tachyscan compiles each pattern when this crate builds, so it has no
//! `compile` model. `patterns.rs` holds one derive for each pattern of the
//! benchmarks that list `tachyscan` (`bench/rebar/check` writes it), and
//! the runner finds the derive for the pattern and flags that rebar sends.

use std::io::Write;

use {
    anyhow::Context,
    bstr::ByteSlice,
    lexopt::Arg,
    tachyscan::bytes::{self, Regex},
};

include!("patterns.rs");

/// The searches of one pattern with its flags.
pub struct Entry {
    pattern: &'static str,
    case_insensitive: bool,
    unicode: bool,
    /// For `count`, `count-spans` and `grep`: a type with no groups.
    plain: Option<Plain>,
    /// For `count-captures` and `grep-captures`: a type with every group.
    captures: Option<Captures>,
}

pub struct Plain {
    count: fn(&[u8]) -> usize,
    spans: fn(&[u8]) -> usize,
    grep: fn(&[u8]) -> usize,
}

/// Each returns the number of groups that the matches set, group 0
/// included.
pub struct Captures {
    count: fn(&[u8]) -> usize,
    grep: fn(&[u8]) -> usize,
}

fn count<R: for<'h> Regex<'h>>(h: &[u8]) -> usize {
    R::find_iter(h).count()
}

fn spans<R: for<'h> Regex<'h>>(h: &[u8]) -> usize {
    R::find_iter(h).map(|m| m.len()).sum()
}

fn grep<R: for<'h> Regex<'h>>(h: &[u8]) -> usize {
    h.lines().filter(|line| R::is_match(line)).count()
}

fn main() -> anyhow::Result<()> {
    let mut p = lexopt::Parser::from_env();
    let (mut quiet, mut version) = (false, false);
    while let Some(arg) = p.next()? {
        match arg {
            Arg::Short('h') | Arg::Long("help") => {
                anyhow::bail!("main [--version | --quiet]")
            }
            Arg::Short('q') | Arg::Long("quiet") => {
                quiet = true;
            }
            Arg::Long("version") => {
                version = true;
            }
            _ => return Err(arg.unexpected().into()),
        }
    }
    if version {
        writeln!(std::io::stdout(), "{}", env!("CARGO_PKG_VERSION"))?;
        return Ok(());
    }
    let b = klv::Benchmark::read(std::io::stdin())
        .context("failed to read KLV data from <stdin>")?;
    let pattern = match &b.regex.patterns[..] {
        [one] => one.clone(),
        many => many
            .iter()
            .map(|p| format!("(?:{p})"))
            .collect::<Vec<_>>()
            .join("|"),
    };
    let entry = TABLE
        .iter()
        .find(|e| {
            e.pattern == pattern
                && e.case_insensitive == b.regex.case_insensitive
                && e.unicode == b.regex.unicode
        })
        .with_context(|| format!("no derive for the pattern of {}", b.name))?;
    let plain = || entry.plain.as_ref().context("no derive without groups");
    let captures = || entry.captures.as_ref().context("no derive with groups");
    let h = &*b.haystack;
    let samples = match b.model.as_str() {
        "count" => {
            let f = plain()?.count;
            timer::run(&b, || Ok(f(h)))?
        }
        "count-spans" => {
            let f = plain()?.spans;
            timer::run(&b, || Ok(f(h)))?
        }
        "grep" => {
            let f = plain()?.grep;
            timer::run(&b, || Ok(f(h)))?
        }
        "count-captures" => {
            let f = captures()?.count;
            timer::run(&b, || Ok(f(h)))?
        }
        "grep-captures" => {
            let f = captures()?.grep;
            timer::run(&b, || Ok(f(h)))?
        }
        _ => anyhow::bail!("unrecognized benchmark model '{}'", b.model),
    };
    if !quiet {
        let mut stdout = std::io::stdout().lock();
        for s in samples.iter() {
            writeln!(stdout, "{},{}", s.duration.as_nanos(), s.count)?;
        }
    }
    Ok(())
}
