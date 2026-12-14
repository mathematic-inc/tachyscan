#[derive(tachyscan::Regex)]
#[regex(r"(?<y>[0-9]{4})-(?<m>[0-9]{2})")]
struct Date<'h> {
    yaer: &'h str,
}
fn main() {}
