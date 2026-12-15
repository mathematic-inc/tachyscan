//! Host-side compiler for `tachyscan`.
//!
//! Pipeline: `regex-syntax` AST and HIR → `regex-automata` Thompson NFA →
//! `ir::Nfa` (the semantic IR) → analyses and backend selection (`plan`) →
//! Rust tokens ([`codegen`]). The derive macros, the tests and the
//! `tachyscan` inspection command all call [`compile`] and [`codegen`], so
//! they run exactly the same pipeline.

mod analysis;
mod bitset;
mod class_repeat;
pub mod codegen;
mod cp;
mod dfa;
mod inner;
mod ir;
mod num;
mod options;
mod parse;
mod plan;
mod prefilter;
mod share;
mod stride;
mod structured;
mod tdfa;

pub use crate::options::{CodePoints, ForceBackend, Kind, OptionError, Options, Split, Value};
pub use crate::parse::CompileError;
pub use crate::plan::{Compiled, Explain, Group, compile, groups};
