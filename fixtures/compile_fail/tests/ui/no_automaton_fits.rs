// No DFA within the budget, and 602 positions: over the 512 of the bit-set
// automaton. `regex` accepts the pattern.
#[derive(tachyscan::Regex)]
#[regex(r"[ab]*a[ab]{600}", dfa_size_limit = 1)]
struct R;
fn main() {}
