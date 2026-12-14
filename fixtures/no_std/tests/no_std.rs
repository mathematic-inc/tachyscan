//! The pattern types and functions of a `no_std` crate.

use tachyscan::bytes::Regex as _;
use tachyscan::Regex;
use tachyscan_fixture_no_std::*;

#[test]
fn works_without_std() {
    assert_eq!(first_pair("a=1 b=2"), Some(("a", "1")));
    assert_eq!(redact("a=1 b=22"), "a=* b=*");
    assert!(Id::is_match("US0042") && !Id::is_match("US0042x"));
    assert_eq!(word_pair("héllo wörld"), Some(("héllo", "wörld")));
    assert_eq!(kinds("x1"), [Kind::Digit, Kind::Letter]);
    assert_eq!(Ff::find(b"a\xFF\xFF").unwrap().range(), 1..3);
}
