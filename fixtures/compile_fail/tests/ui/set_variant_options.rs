#[derive(tachyscan::RegexSet)]
enum S {
    #[regex("a", case_insensitive = true)]
    A,
}
fn main() {}
