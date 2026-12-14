#[derive(tachyscan::RegexSet)]
enum S {
    #[regex("a")]
    A(u8),
}
fn main() {}
