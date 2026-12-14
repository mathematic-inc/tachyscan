#[derive(tachyscan::RegexSet)]
#[regex("a")]
enum S {
    #[regex("b")]
    B,
}
fn main() {}
