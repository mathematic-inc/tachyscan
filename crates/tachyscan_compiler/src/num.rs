//! Checked conversions between integer types.

use core::fmt::Debug;

/// `n` as a `T`. A budget of `Options`, or the limit of 256 symbols in an
/// alphabet, keeps each converted count, index and id in range. A value out
/// of range is a bug, so the conversion panics instead of truncating.
#[track_caller]
pub(crate) fn narrow<T, U>(n: U) -> T
where
    T: TryFrom<U>,
    T::Error: Debug,
{
    T::try_from(n).expect("a budget keeps the value in range")
}
