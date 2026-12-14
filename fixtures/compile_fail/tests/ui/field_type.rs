#[derive(tachyscan::Regex)]
#[regex("(a)(b)")]
struct R<'h>(&'h [u8], String);
fn main() {}
