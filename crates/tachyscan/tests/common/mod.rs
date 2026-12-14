//! Pattern types whose fields hold every group, for comparison with
//! `regex`.

use std::ops::Range;

/// The span of each group of a `regex` match.
#[allow(
    dead_code,
    reason = "each test crate includes this module and uses a part of it"
)]
pub(crate) fn ranges(c: &regex::Captures<'_>) -> Vec<Option<Range<usize>>> {
    c.iter().map(|g| g.map(|m| m.range())).collect()
}

/// The span of each group of a `regex::bytes` match.
#[allow(
    dead_code,
    reason = "each test crate includes this module and uses a part of it"
)]
pub(crate) fn byte_ranges(c: &regex::bytes::Captures<'_>) -> Vec<Option<Range<usize>>> {
    c.iter().map(|g| g.map(|m| m.range())).collect()
}

/// `groups!(Name = "pattern", options; 0 1 2)` declares a text pattern type
/// whose tuple field `i` holds group `i` as `Option<Match>`, and `ranges`
/// gives their spans. List every group of the pattern.
macro_rules! groups {
    ($name:ident = $pat:literal $(, $opt:ident = $val:expr)*; $($g:tt)+) => {
        #[derive(tachyscan::Regex)]
        #[regex($pat $(, $opt = $val)*)]
        struct $name<'h>($(#[group($g)] Option<tachyscan::Match<'h>>),+);

        impl $name<'_> {
            #[allow(dead_code, reason = "a test reads the spans of some pattern types only")]
            fn ranges(&self) -> Vec<Option<std::ops::Range<usize>>> {
                vec![$(self.$g.map(|m| m.range())),+]
            }
        }
    };
}

/// `groups!` for byte patterns.
#[allow(
    unused_macros,
    reason = "each test crate includes this module and uses a part of it"
)]
macro_rules! byte_groups {
    ($name:ident = $pat:literal $(, $opt:ident = $val:expr)*; $($g:tt)+) => {
        #[derive(tachyscan::bytes::Regex)]
        #[regex($pat $(, $opt = $val)*)]
        struct $name<'h>($(#[group($g)] Option<tachyscan::bytes::Match<'h>>),+);

        impl $name<'_> {
            #[allow(dead_code, reason = "a test reads the spans of some pattern types only")]
            fn ranges(&self) -> Vec<Option<std::ops::Range<usize>>> {
                vec![$(self.$g.map(|m| m.range())),+]
            }
        }
    };
}
