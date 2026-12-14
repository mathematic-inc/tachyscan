#[derive(tachyscan::Regex)]
#[regex(r"(\w+)=(\w+)")]
struct Kv<'h>(&'h str, &'h str, &'h str);
fn main() {}
