//! The shard number is the last character of the package name.
#[path = "../gen/cases.rs"]
mod cases;

fn main() {
    let name = std::env::var("CARGO_PKG_NAME").unwrap();
    let shard = name[name.len() - 1..].parse().unwrap();
    cases::generate(shard);
}
