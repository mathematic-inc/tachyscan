//! Serializes dense DFAs at build time: the "ahead-of-time table" baseline,
//! loaded at run time with zero-copy `DFA::from_bytes`.
use regex_automata::dfa::{dense, regex::Regex, StartKind};
use regex_automata::nfa::thompson;
use std::path::PathBuf;

fn main() {
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let full = dense::Builder::new()
        .configure(
            dense::Config::new()
                .start_kind(StartKind::Anchored)
                .minimize(true),
        )
        .build(r"\A[A-Z]{2}[0-9]{4}\z")
        .unwrap();
    std::fs::write(out.join("asset_fwd.dfa"), full.to_bytes_little_endian().0).unwrap();
    for (name, pat) in [
        ("literal", "Sherlock Holmes"),
        ("alternation", "Holmes|Watson|Moriarty|Lestrade"),
    ] {
        let re = Regex::builder()
            .thompson(thompson::Config::new())
            .dense(dense::Config::new().minimize(true))
            .build(pat)
            .unwrap();
        std::fs::write(
            out.join(format!("{name}_fwd.dfa")),
            re.forward().to_bytes_little_endian().0,
        )
        .unwrap();
        std::fs::write(
            out.join(format!("{name}_rev.dfa")),
            re.reverse().to_bytes_little_endian().0,
        )
        .unwrap();
    }
    if std::env::var_os("CARGO_FEATURE_HYPERSCAN").is_some() {
        if let Some(dir) = std::env::var_os("HYPERSCAN_LIB_DIR") {
            println!("cargo:rustc-link-search=native={}", dir.to_string_lossy());
        }
    }
    println!("cargo:rerun-if-env-changed=HYPERSCAN_LIB_DIR");
    println!("cargo:rerun-if-changed=build.rs");
}
