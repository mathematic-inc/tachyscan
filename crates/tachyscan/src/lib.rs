//! Regular expressions compiled to Rust at build time. A pattern is a type,
//! and a value of the type holds the groups of a match.
//!
//! ```
//! use tachyscan::Regex;
//!
//! #[derive(Regex)]
//! #[regex(r"(?<y>[0-9]{4})-(?<m>[0-9]{2})-(?<d>[0-9]{2})")]
//! struct Date<'h> {
//!     y: &'h str,
//!     m: &'h str,
//!     d: &'h str,
//! }
//!
//! let date = Date::captures("on 2026-12-07").unwrap();
//! assert_eq!((date.y, date.m, date.d), ("2026", "12", "07"));
//! ```
//!
//! `#[derive(Regex)]` parses the pattern and writes the code that searches
//! for it, so rustc compiles each pattern like hand-written code. An
//! invalid pattern is a compile error, and so is a field that names no
//! group. The pattern language and the matches are those of
//! [`regex`](https://docs.rs/regex/1.13.2) 1.13.2.
//!
//! - [`Regex`]: a pattern for `&str` haystacks.
//! - [`RegexSet`]: an enum of patterns that reports which ones match.
//! - [`bytes`]: the same for `&[u8]` haystacks.
//!
//! This crate holds the traits and the searches that do not depend on a
//! pattern; it has no regex engine. Parts of it are ported from `regex`
//! 1.13.2 and `regex-automata` 0.4.19 (MIT OR Apache-2.0).
#![no_std]
#![deny(unsafe_code)]
#![warn(missing_docs, missing_debug_implementations)]

extern crate alloc;
#[cfg(feature = "std")]
extern crate std;

mod bitset;
mod byteset;
mod imp;
mod packed;
mod pair;
mod regex;
mod regexset;
mod shuffle_dfa;
mod simd;
mod unicode;

pub use crate::regex::string::{CaptureMatches, Match, Matches, Regex, Split, SplitN};
pub use crate::regexset::string::RegexSet;
pub use crate::regexset::{SetMatches, SetMatchesIntoIter, SetMatchesIter};
/// Derives [`Regex`](trait@Regex) for a struct.
pub use tachyscan_macros::Regex;
/// Derives [`RegexSet`](trait@RegexSet) for an enum.
pub use tachyscan_macros::RegexSet;

/// Searches `&[u8]` haystacks.
pub mod bytes {
    pub use crate::regex::bytes::{CaptureMatches, Match, Matches, Regex, Split, SplitN};
    pub use crate::regexset::bytes::RegexSet;
    pub use crate::regexset::{SetMatches, SetMatchesIntoIter, SetMatchesIter};
    /// Derives [`bytes::Regex`](trait@Regex) for a struct.
    pub use tachyscan_macros::BytesRegex as Regex;
    /// Derives [`bytes::RegexSet`](trait@RegexSet) for an enum.
    pub use tachyscan_macros::BytesRegexSet as RegexSet;
}

#[doc(hidden)]
pub mod __private {
    pub use crate::imp::NONE;
    pub use crate::regex::bytes::Group as BytesGroup;
    pub use crate::regex::string::Group;
    pub use crate::regexset::Members;
    #[cfg(target_arch = "x86_64")]
    pub use crate::simd::FinderCell;
    pub use alloc::vec;
    pub use memchr;
    pub mod bitset {
        pub use crate::bitset::*;
    }
    pub mod byteset {
        pub use crate::byteset::*;
    }
    pub mod imp {
        pub use crate::imp::*;
    }
    pub mod pair {
        pub use crate::pair::*;
    }
    pub mod shuffle_dfa {
        pub use crate::shuffle_dfa::*;
    }
    pub mod packed {
        pub use crate::packed::*;
    }
    pub mod unicode {
        pub use crate::unicode::*;
    }
}
