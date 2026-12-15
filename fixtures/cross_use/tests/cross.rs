//! Pattern types of another crate, used through the traits that it exports.

use tachyscan_fixture_cross_def::{
    AssetId, BytesRegex as _, Date, Hex, Kind, Regex, RegexSet, Upper, first_word_and_number, words,
};

#[test]
fn types_across_crates() {
    let c = AssetId::captures("US-0042").unwrap();
    assert_eq!((c.site, c.seq), ("US", "0042"));
    let d = Date::captures("on 2026-12").unwrap();
    assert_eq!((d.year, d.month, d.day), ("2026", "12", None));
    assert_eq!(Date::captures("2026-12-06").unwrap().day, Some("06"));
    assert_eq!(Hex::find(b"zz\xffbeef").unwrap().as_bytes(), b"beef");
    assert_eq!(Upper::find("abCD").unwrap().as_str(), "CD");
    assert_eq!(AssetId::PATTERN, r"\A(?<site>[A-Z]{2})-(?<seq>[0-9]+)\z");
}

#[test]
fn sets_and_local_types_across_crates() {
    assert_eq!(
        Kind::matches("abc 1").iter().collect::<Vec<_>>(),
        [Kind::Number, Kind::Word, Kind::Space]
    );
    assert_eq!(first_word_and_number("x1 ab 22"), (Some("x"), Some("1")));
    assert_eq!(words("é, ok"), 2);
}
