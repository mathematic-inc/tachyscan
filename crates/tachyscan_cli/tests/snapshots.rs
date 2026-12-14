//! `explain` and `expand` output for representative patterns. After a
//! deliberate change, run with `UPDATE_SNAPSHOTS=1` and review the diff.

use std::path::PathBuf;
use std::process::Command;

fn run(args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_tachyscan"))
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn snapshot(name: &str, got: &str) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/snapshots")
        .join(name);
    if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
        std::fs::write(&path, got).unwrap();
        return;
    }
    let want = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        want == got,
        "snapshot {name} differs; run with UPDATE_SNAPSHOTS=1 and review the diff"
    );
}

#[test]
fn explain_plans() {
    for (name, args) in [
        (
            "explain_structured.txt",
            vec!["explain", r"\A[A-Z]{2}[0-9]{4}\z"],
        ),
        ("explain_tdfa.txt", vec!["explain", r"(a|ab)(c|bcd)(d*)"]),
        (
            "explain_exponential.txt",
            vec!["explain", r"\A[ab]*a[ab]{20}\z"],
        ),
        ("explain_unicode_word.txt", vec!["explain", r"\b\w+\b"]),
        ("explain_literal.txt", vec!["explain", "Sherlock Holmes"]),
        (
            "explain_forced_bitset.txt",
            vec!["explain", "--flag", "backend=bitset", "a+b"],
        ),
    ] {
        snapshot(name, &run(&args));
    }
}

#[test]
fn expanded_structured_code() {
    let src = run(&["expand", r"\A[A-Z]{2}[0-9]{4}\z"]);
    // The structured search is a length check plus byte-range checks.
    assert!(src.contains("fn __st_at"), "{src}");
    assert!(
        src.contains("b'A'..=b'Z'") && src.contains("b'0'..=b'9'"),
        "{src}"
    );
    snapshot("expand_structured.rs.txt", &src);
}
