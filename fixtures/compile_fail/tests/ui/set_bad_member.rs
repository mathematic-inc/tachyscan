#[derive(tachyscan::RegexSet)]
enum S {
    #[regex("ok")]
    Ok,
    #[regex("bad(")]
    Bad,
}
fn main() {}
