//! A consumer with only `core` and `alloc`.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{borrow::Cow, format, vec::Vec};
use tachyscan::{bytes, Regex, RegexSet};

/// A `key=value` pair.
#[derive(Debug, Regex)]
#[regex(r"(?<key>[a-z]+)=(?<value>[0-9]+)")]
pub struct Pair<'h> {
    /// Lowercase ASCII letters.
    pub key: &'h str,
    /// Digits.
    pub value: &'h str,
}

/// A fixed record id.
#[derive(Debug, Regex)]
#[regex(r"\A[A-Z]{2}[0-9]{4}\z")]
pub struct Id;

/// A Unicode word pair; its captures run on the bit-set automaton.
#[derive(Debug, Regex)]
#[regex(r"(\w+)\s+(\w+)|(\w+)!", tdfa = false)]
pub struct WordPair<'h>(pub Option<&'h str>, pub Option<&'h str>);

/// A kind of token.
#[derive(RegexSet, Debug, PartialEq, Eq)]
pub enum Kind {
    /// An ASCII digit.
    #[regex("[0-9]")]
    Digit,
    /// A lowercase ASCII letter.
    #[regex("[a-z]")]
    Letter,
}

/// A byte pattern.
#[derive(Debug, bytes::Regex)]
#[regex(r"(?-u:\xFF+)")]
pub struct Ff;

/// Splits the first pair.
#[must_use]
pub fn first_pair(s: &str) -> Option<(&str, &str)> {
    Pair::captures(s).map(|p| (p.key, p.value))
}

/// Hides every value.
#[must_use]
pub fn redact(s: &str) -> Cow<'_, str> {
    Pair::replace_all(s, |p| format!("{}=*", p.key))
}

/// The words of the first word pair.
#[must_use]
pub fn word_pair(s: &str) -> Option<(&str, &str)> {
    let w = WordPair::captures(s)?;
    Some((w.0?, w.1?))
}

/// The kinds that match.
#[must_use]
pub fn kinds(s: &str) -> Vec<Kind> {
    Kind::matches(s).into_iter().collect()
}
