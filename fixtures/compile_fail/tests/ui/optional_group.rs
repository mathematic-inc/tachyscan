#[derive(tachyscan::Regex)]
#[regex(r"(?<date>[0-9-]{10})(?:T(?<time>[0-9:]{8}))?")]
struct Stamp<'h> {
    date: &'h str,
    time: &'h str,
}
fn main() {}
