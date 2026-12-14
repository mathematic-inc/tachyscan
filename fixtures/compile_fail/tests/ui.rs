//! Diagnostics are snapshots: run with `TRYBUILD=overwrite` after a
//! deliberate change and review the `.stderr` diff.
#[test]
fn diagnostics() {
    let t = trybuild::TestCases::new();
    t.compile_fail("tests/ui/*.rs");
}
