// In a byte matcher, only the bit-set walk decodes a Unicode `\b` next to
// invalid UTF-8 as `regex` does, so the pattern has no tagged DFA.
#[derive(tachyscan::bytes::Regex)]
#[regex(r"\b(\w+)", backend = "tdfa")]
struct R<'h>(&'h [u8]);
fn main() {}
