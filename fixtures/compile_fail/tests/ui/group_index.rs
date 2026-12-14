#[derive(tachyscan::Regex)]
#[regex(r"(a)(b)")]
struct R<'h> {
    #[group(3)]
    c: &'h str,
}
fn main() {}
