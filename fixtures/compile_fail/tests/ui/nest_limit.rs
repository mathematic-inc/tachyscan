#[derive(tachyscan::Regex)]
#[regex("((((a))))", nest_limit = 2)]
struct R;
fn main() {}
