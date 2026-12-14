//! Pattern types defined through a renamed dependency (`nr`). The crate
//! exports the traits, so a user does not depend on tachyscan.

use nr::bytes;
pub use nr::bytes::Regex as BytesRegex;
pub use nr::{Regex, RegexSet};

/// A site code and a sequence number.
#[derive(Debug, Regex)]
#[regex(r"\A(?<site>[A-Z]{2})-(?<seq>[0-9]+)\z", crate = "nr")]
pub struct AssetId<'h> {
    /// The two letters of the site.
    pub site: &'h str,
    /// The digits after the dash.
    pub seq: &'h str,
}

/// A date with an optional day.
#[derive(Debug, Regex)]
#[regex(r"(?<year>\d{4})-(?<month>\d{2})(?:-(?<day>\d{2}))?", crate = "nr")]
pub struct Date<'h> {
    /// Four digits.
    pub year: &'h str,
    /// Two digits.
    pub month: &'h str,
    /// Two digits, when the date has a day.
    pub day: Option<&'h str>,
}

/// A run of lowercase hexadecimal digits.
#[derive(Debug, bytes::Regex)]
#[regex(r"(?-u:[0-9a-f]+)", crate = "nr")]
pub struct Hex;

#[derive(Regex)]
#[regex(r"\w+", crate = "nr")]
struct Word;

/// A kind of token.
#[derive(RegexSet, Debug, PartialEq, Eq)]
#[regex(crate = "nr")]
pub enum Kind {
    /// Digits.
    #[regex(r"\d+")]
    Number,
    /// Lowercase ASCII letters.
    #[regex("[a-z]+")]
    Word,
    /// One whitespace character.
    #[regex(r"\s")]
    Space,
}

/// Uppercase ASCII letters.
#[derive(Debug, Regex)]
#[regex("[A-Z]+", case_insensitive = false, crate = "nr")]
pub struct Upper;

/// Two pattern types in one function.
#[must_use]
pub fn first_word_and_number(s: &str) -> (Option<&str>, Option<&str>) {
    #[derive(Regex)]
    #[regex(r"[[:alpha:]]+", crate = "nr")]
    struct Alpha;

    #[derive(Regex)]
    #[regex(r"[0-9]+", crate = "nr")]
    struct Digits;

    (
        Alpha::find(s).map(|m| m.as_str()),
        Digits::find(s).map(|m| m.as_str()),
    )
}

/// Uses a private pattern type.
#[must_use]
pub fn words(s: &str) -> usize {
    Word::find_iter(s).count()
}
