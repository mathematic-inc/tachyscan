//! `tachyscan`: inspect what the compiler generates for a pattern.
//!
//! ```text
//! tachyscan explain [options] PATTERN   # the backends and why
//! tachyscan expand [options] PATTERN    # the search functions that the derive writes
//! ```
//! Options: --bytes, and --flag KEY[=VALUE] (repeatable) with the keys of
//! `#[regex(...)]`, such as `--flag backend=bitset` or `--flag i`.

use std::io::Write;
use std::process::{Command, Stdio};

use quote::quote;
use tachyscan_compiler::{Kind, Options, Value, codegen, compile};

fn usage() -> ! {
    eprintln!("usage: tachyscan <explain|expand> [--bytes] [--flag KEY[=VALUE]]... PATTERN");
    std::process::exit(2)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = args.first() else { usage() };
    let mut kind = Kind::Text;
    let mut flags = Vec::new();
    let mut pattern = None;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--bytes" => kind = Kind::Bytes,
            "--flag" => {
                i += 1;
                flags.push(args.get(i).cloned().unwrap_or_else(|| usage()));
            }
            p if pattern.is_none() => pattern = Some(p.to_string()),
            _ => usage(),
        }
        i += 1;
    }
    let Some(pattern) = pattern else { usage() };
    let mut opts = Options::new(kind);
    for f in &flags {
        let (key, value) = match f.split_once('=') {
            None => (f.as_str(), Value::Absent),
            Some((k, "true")) => (k, Value::Bool(true)),
            Some((k, "false")) => (k, Value::Bool(false)),
            Some((k, v)) => (k, v.parse().map_or(Value::Str(v), Value::Int)),
        };
        if let Err(e) = opts.set(key, value) {
            if e.in_value {
                eprintln!("error: {key}: {}", e.message);
            } else {
                eprintln!("error: {}", e.message);
            }
            std::process::exit(2);
        }
    }
    let c = match compile(&pattern, &opts) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
    };
    match cmd.as_str() {
        "explain" => print!("{}", c.explain()),
        "expand" => print!(
            "{}",
            pretty(&codegen::regex(&c, &quote!(::tachyscan)).items)
        ),
        _ => usage(),
    }
}

/// Formats tokens with rustfmt when it is installed.
fn pretty(ts: &proc_macro2::TokenStream) -> String {
    let src = ts.to_string();
    let Ok(mut child) = Command::new("rustfmt")
        .args(["--edition", "2024"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
    else {
        return src;
    };
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(src.as_bytes())
        .expect("write");
    let out = child.wait_with_output().expect("rustfmt");
    if out.status.success() {
        String::from_utf8(out.stdout).unwrap_or(src)
    } else {
        src
    }
}
