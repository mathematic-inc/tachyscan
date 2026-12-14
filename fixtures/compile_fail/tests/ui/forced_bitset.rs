// The default plan answers with DFAs; the bit-set automaton alone has 2,500
// positions.
#[derive(tachyscan::Regex)]
#[regex(r"^.{1,2500}", backend = "bitset")]
struct R;
fn main() {}
