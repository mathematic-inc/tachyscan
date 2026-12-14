//! The share of each byte in typical haystacks, and what a search for
//! some bytes costs.

use crate::plan::Encoding;

/// The share of its bytes at which a jump takes as long as a step of the
/// four-byte table. `bench/examples/tune/skip.rs` measures it: 4% to 5% on
/// Graviton4, and 7% to 9% on a Ryzen 9 9955HX, for one to eight bytes. At
/// 6%, the two machines lose about the same share of their time on each
/// side.
const SKIP_MAX: f64 = 0.06;

/// The share of its bytes at which a jump takes as long as a step of a
/// static table. `bench/examples/tune/skip.rs` measures it: 31% or more on
/// Graviton4, and over 50% on the Ryzen, for one to eight bytes. A
/// static table waits on the load of each entry, so it steps 2.6 times as
/// slowly as the four-byte table on Graviton4, and 2.4 times on the Ryzen.
const SKIP_MAX_TABLE: f64 = 0.3;

/// The cost of a jump grows as the share of its bytes to this power.
/// Between shares of 1% and 10%, `bench/examples/tune/skip.rs` measures
/// 0.66 to 0.74 on Graviton4 and 0.75 to 0.84 on the Ryzen: for each byte
/// that it finds, a jump costs less where those bytes are close.
const COST_EXPONENT: f64 = 0.75;

/// The kinds of haystack in `SHARE_PPM`.
pub(crate) const KINDS: usize = 4;

/// The probability of each kind of haystack: each is as likely.
const PROBABILITY: [f64; KINDS] = [0.25; KINDS];

/// The least share of a UTF-8 lead byte of a letter in text of its own
/// script. In the Russian and Chinese subtitles of `SHARE_PPM`, such a
/// byte is 1.8% (`E9`) to 30% (`D0`) of the text.
const LEAD_MIN: f64 = 0.018;

/// The share of `bytes` in each kind of haystack.
fn shares(bytes: impl IntoIterator<Item = u8>) -> [f64; KINDS] {
    let mut ppm = [0u32; KINDS];
    for b in bytes {
        for (s, k) in ppm.iter_mut().zip(SHARE_PPM[usize::from(b)]) {
            *s += k;
        }
    }
    ppm.map(|s| f64::from(s) / 1e6)
}

/// The share of the bytes of a literal of the pattern in each kind of
/// haystack. A haystack likely holds text in the script of the literal,
/// where its lead bytes start many characters. So a UTF-8 lead byte counts
/// as `LEAD_MIN` at least. The kinds hold no Greek text, where `CE` or
/// `CF` starts each letter.
pub(crate) fn literal_shares(bytes: impl IntoIterator<Item = u8>) -> [f64; KINDS] {
    let mut total = [0.0; KINDS];
    for b in bytes {
        let least = if (0xC2..=0xF4).contains(&b) {
            LEAD_MIN
        } else {
            0.0
        };
        for (t, s) in total.iter_mut().zip(shares([b])) {
            *t += s.max(least);
        }
    }
    total
}

/// The expected value of `per_kind` over the kinds of haystack.
pub(crate) fn expected(per_kind: [f64; KINDS]) -> f64 {
    per_kind.iter().zip(PROBABILITY).map(|(v, p)| p * v).sum()
}

/// The expected cost of a jump to the next of `bytes`, as a share of the
/// cost of a step of the four-byte table. The cost is concave in the share, so the expected cost
/// is at most the cost at the mean share. Bytes common in one kind only,
/// as digits, cost less than their mean share gives.
pub(crate) fn cost(bytes: impl IntoIterator<Item = u8>) -> f64 {
    jump_cost(shares(bytes))
}

/// The expected cost of a jump to bytes with the share `per_kind` in each
/// kind of haystack (`cost`).
pub(crate) fn jump_cost(per_kind: [f64; KINDS]) -> f64 {
    jump_cost_over(per_kind, Encoding::Code)
}

/// The expected cost of a jump to bytes with the share `per_kind` in each
/// kind of haystack, as a share of the cost of the steps that it replaces:
/// those of a DFA as code or of the four-byte table, or those of a static
/// table.
fn jump_cost_over(per_kind: [f64; KINDS], steps: Encoding) -> f64 {
    let max = match steps {
        Encoding::Code => SKIP_MAX,
        Encoding::Table => SKIP_MAX_TABLE,
    };
    expected(per_kind.map(|s| (s / max).powf(COST_EXPONENT)))
}

/// Whether a search that jumps to the next of `bytes` costs less than the
/// `steps` that it replaces.
pub(crate) fn skips(bytes: impl IntoIterator<Item = u8>, steps: Encoding) -> bool {
    jump_cost_over(shares(bytes), steps) <= 1.0
}

/// The share of each byte in four kinds of haystack in rebar
/// (github.com/BurntSushi/rebar, commit 463d00f31887), in parts per
/// million, each the mean over its haystacks. English text:
/// `sherlock.txt`, `opensubtitles/en-sampled.txt`,
/// `imported/leipzig-3200.txt`. Source code: `rust-src-tools-3b0d4813.txt`,
/// `wild/cpython-226484e4.py`. Text in other scripts:
/// `opensubtitles/ru-sampled.txt`, `opensubtitles/zh-sampled.txt`. Logs
/// and tables: `wild/unstructured-to-json.log`,
/// `wild/UnicodeData-15.0.0.txt`. `scripts/byte_shares.py` prints this
/// table.
const SHARE_PPM: [[u32; KINDS]; 256] = [
    [0, 0, 0, 0],                       // '\x00'
    [0, 0, 0, 0],                       // '\x01'
    [0, 0, 0, 0],                       // '\x02'
    [0, 0, 0, 0],                       // '\x03'
    [0, 0, 0, 0],                       // '\x04'
    [0, 0, 0, 0],                       // '\x05'
    [0, 0, 0, 0],                       // '\x06'
    [0, 0, 0, 0],                       // '\x07'
    [0, 0, 0, 0],                       // '\x08'
    [0, 50, 0, 0],                      // '\x09'
    [24_725, 29_948, 27_990, 11_212],   // '\x0a'
    [0, 0, 0, 0],                       // '\x0b'
    [0, 1, 0, 0],                       // '\x0c'
    [13_605, 6, 0, 0],                  // '\x0d'
    [0, 0, 0, 0],                       // '\x0e'
    [0, 0, 0, 0],                       // '\x0f'
    [0, 0, 0, 0],                       // '\x10'
    [0, 0, 0, 0],                       // '\x11'
    [0, 0, 0, 0],                       // '\x12'
    [0, 0, 0, 0],                       // '\x13'
    [0, 0, 0, 0],                       // '\x14'
    [0, 0, 0, 0],                       // '\x15'
    [0, 0, 0, 0],                       // '\x16'
    [0, 0, 0, 0],                       // '\x17'
    [0, 0, 0, 0],                       // '\x18'
    [0, 0, 0, 0],                       // '\x19'
    [0, 0, 0, 0],                       // '\x1a'
    [0, 0, 0, 0],                       // '\x1b'
    [0, 0, 0, 0],                       // '\x1c'
    [0, 0, 0, 0],                       // '\x1d'
    [0, 0, 0, 0],                       // '\x1e'
    [0, 0, 0, 0],                       // '\x1f'
    [164_679, 281_120, 46_186, 64_523], // ' '
    [1_518, 1_291, 1_300, 0],           // '!'
    [4_204, 6_973, 799, 1_712],         // '"'
    [49, 2_774, 39, 0],                 // '#'
    [30, 186, 6, 0],                    // '$'
    [9, 310, 11, 0],                    // '%'
    [7, 1_767, 0, 0],                   // '&'
    [5_442, 7_459, 248, 2_171],         // "'"
    [149, 15_138, 127, 7_850],          // '('
    [153, 15_126, 228, 7_850],          // ')'
    [40, 1_076, 53, 0],                 // '*'
    [0, 583, 1, 0],                     // '+'
    [12_071, 13_047, 5_163, 5_834],     // ','
    [4_475, 2_857, 3_716, 12_125],      // '-'
    [15_600, 13_074, 11_744, 5_803],    // '.'
    [23, 7_052, 6, 9_843],              // '/'
    [355, 3_980, 1_575, 40_334],        // '0'
    [267, 2_888, 961, 27_559],          // '1'
    [144, 2_364, 583, 26_656],          // '2'
    [84, 1_390, 369, 14_807],           // '3'
    [77, 1_033, 234, 20_583],           // '4'
    [99, 804, 234, 15_638],             // '5'
    [64, 771, 171, 18_765],             // '6'
    [61, 479, 111, 14_822],             // '7'
    [99, 754, 283, 14_584],             // '8'
    [64, 564, 135, 16_041],             // '9'
    [337, 11_765, 126, 27_075],         // ':'
    [711, 3_627, 3, 127_746],           // ';'
    [0, 1_414, 0, 1_018],               // '<'
    [0, 6_712, 10, 939],                // '='
    [0, 2_982, 0, 1_018],               // '>'
    [2_569, 290, 2_694, 0],             // '?'
    [3, 166, 4, 0],                     // '@'
    [2_208, 3_059, 158, 27_814],        // 'A'
    [1_194, 1_263, 114, 7_093],         // 'B'
    [1_209, 2_482, 154, 11_563],        // 'C'
    [981, 1_464, 116, 9_448],           // 'D'
    [1_305, 4_552, 112, 26_564],        // 'E'
    [667, 1_544, 885, 6_373],           // 'F'
    [900, 670, 67, 7_170],              // 'G'
    [2_499, 721, 546, 8_229],           // 'H'
    [6_949, 2_899, 201, 21_400],        // 'I'
    [432, 68, 59, 746],                 // 'J'
    [314, 671, 56, 2_917],              // 'K'
    [1_061, 2_308, 75, 29_240],         // 'L'
    [1_630, 1_336, 121, 8_974],         // 'M'
    [1_342, 2_570, 75, 24_352],         // 'N'
    [1_359, 1_967, 70, 12_172],         // 'O'
    [772, 1_627, 74, 5_755],            // 'P'
    [48, 114, 2, 512],                  // 'Q'
    [919, 2_404, 66, 15_194],           // 'R'
    [2_291, 3_275, 198, 13_409],        // 'S'
    [3_209, 4_224, 154, 19_628],        // 'T'
    [386, 1_080, 18, 5_373],            // 'U'
    [239, 626, 27, 1_729],              // 'V'
    [2_212, 658, 92, 2_857],            // 'W'
    [48, 397, 9, 529],                  // 'X'
    [1_569, 281, 82, 4_304],            // 'Y'
    [32, 148, 11, 622],                 // 'Z'
    [192, 1_909, 51, 2_589],            // '['
    [4, 1_424, 927, 271],               // '\\'
    [191, 1_908, 51, 2_589],            // ']'
    [1, 72, 3, 0],                      // '^'
    [21, 18_020, 20, 0],                // '_'
    [10, 1_708, 7, 0],                  // '`'
    [57_444, 33_481, 1_677, 17_998],    // 'a'
    [10_066, 6_949, 366, 7_992],        // 'b'
    [16_552, 18_818, 896, 17_512],      // 'c'
    [29_499, 16_566, 766, 9_820],       // 'd'
    [88_825, 61_743, 2_156, 32_013],    // 'e'
    [14_290, 17_314, 515, 6_042],       // 'f'
    [14_828, 7_676, 419, 4_310],        // 'g'
    [43_676, 10_272, 970, 5_079],       // 'h'
    [44_944, 31_593, 1_231, 5_870],     // 'i'
    [866, 566, 38, 0],                  // 'j'
    [7_142, 3_510, 291, 431],           // 'k'
    [29_692, 26_135, 814, 8_353],       // 'l'
    [18_329, 13_475, 478, 6_205],       // 'm'
    [49_071, 30_974, 1_391, 6_224],     // 'n'
    [59_270, 28_605, 1_747, 13_143],    // 'o'
    [11_236, 16_126, 294, 3_162],       // 'p'
    [558, 1_445, 13, 1_473],            // 'q'
    [41_027, 33_215, 1_113, 20_773],    // 'r'
    [43_548, 39_145, 1_226, 17_490],    // 's'
    [65_489, 46_457, 1_472, 17_282],    // 't'
    [23_384, 15_342, 636, 8_258],       // 'u'
    [6_975, 3_417, 172, 3_331],         // 'v'
    [16_669, 4_468, 326, 373],          // 'w'
    [963, 7_116, 68, 2_154],            // 'x'
    [16_929, 6_166, 533, 2_902],        // 'y'
    [394, 1_004, 33, 0],                // 'z'
    [11, 3_858, 453, 2_943],            // '{'
    [3, 1_038, 3, 0],                   // '|'
    [13, 3_851, 548, 2_943],            // '}'
    [12, 39, 10, 0],                    // '~'
    [0, 0, 1, 0],                       // '\x7f'
    [7, 22, 16_889, 0],                 // '\x80'
    [0, 18, 15_359, 0],                 // '\x81'
    [0, 8, 19_016, 0],                  // '\x82'
    [1, 21, 9_673, 0],                  // '\x83'
    [2, 1, 6_931, 0],                   // '\x84'
    [0, 1, 4_462, 0],                   // '\x85'
    [0, 1, 5_341, 0],                   // '\x86'
    [0, 1, 6_769, 0],                   // '\x87'
    [0, 2, 14_170, 0],                  // '\x88'
    [4, 2, 5_926, 0],                   // '\x89'
    [0, 1, 3_710, 0],                   // '\x8a'
    [0, 2, 8_454, 0],                   // '\x8b'
    [0, 3, 10_131, 0],                  // '\x8c'
    [0, 1, 6_365, 0],                   // '\x8d'
    [0, 0, 5_387, 0],                   // '\x8e'
    [0, 1, 8_647, 0],                   // '\x8f'
    [0, 2, 4_862, 0],                   // '\x90'
    [0, 2, 8_972, 0],                   // '\x91'
    [0, 1, 2_280, 0],                   // '\x92'
    [5, 2, 2_734, 0],                   // '\x93'
    [4, 8, 3_760, 0],                   // '\x94'
    [0, 0, 2_562, 0],                   // '\x95'
    [1, 1, 3_700, 0],                   // '\x96'
    [1, 1, 4_249, 0],                   // '\x97'
    [0, 23, 5_990, 0],                  // '\x98'
    [46, 7, 4_157, 0],                  // '\x99'
    [0, 1, 8_264, 0],                   // '\x9a'
    [0, 1, 3_460, 0],                   // '\x9b'
    [0, 3, 8_007, 0],                   // '\x9c'
    [3, 4, 4_489, 0],                   // '\x9d'
    [0, 0, 2_482, 0],                   // '\x9e'
    [0, 3, 6_174, 0],                   // '\x9f'
    [2, 3, 6_127, 0],                   // '\xa0'
    [6, 4, 3_505, 0],                   // '\xa1'
    [5, 1, 2_917, 0],                   // '\xa2'
    [3, 1, 2_581, 0],                   // '\xa3'
    [5, 3, 3_201, 0],                   // '\xa4'
    [0, 1, 6_429, 0],                   // '\xa5'
    [0, 4, 3_491, 0],                   // '\xa6'
    [1, 1, 3_141, 0],                   // '\xa7'
    [4, 3, 3_651, 0],                   // '\xa8'
    [15, 4, 2_185, 0],                  // '\xa9'
    [47, 0, 3_109, 0],                  // '\xaa'
    [1, 2, 1_947, 0],                   // '\xab'
    [0, 1, 3_448, 0],                   // '\xac'
    [3, 1, 3_433, 0],                   // '\xad'
    [0, 3, 3_891, 0],                   // '\xae'
    [1, 4, 8_799, 0],                   // '\xaf'
    [0, 3, 21_999, 0],                  // '\xb0'
    [1, 2, 6_575, 0],                   // '\xb1'
    [0, 2, 9_660, 0],                   // '\xb2'
    [1, 3, 5_377, 0],                   // '\xb3'
    [25, 1, 9_286, 0],                  // '\xb4'
    [0, 2, 19_932, 0],                  // '\xb5'
    [11, 12, 4_507, 0],                 // '\xb6'
    [0, 0, 6_334, 0],                   // '\xb7'
    [0, 2, 22_716, 0],                  // '\xb8'
    [0, 1, 8_008, 0],                   // '\xb9'
    [0, 1, 15_341, 0],                  // '\xba'
    [1, 1, 17_841, 0],                  // '\xbb'
    [1, 3, 14_994, 0],                  // '\xbc'
    [0, 3, 22_084, 0],                  // '\xbd'
    [0, 1, 26_784, 0],                  // '\xbe'
    [9, 2, 11_033, 0],                  // '\xbf'
    [0, 0, 0, 0],                       // '\xc0'
    [0, 0, 0, 0],                       // '\xc1'
    [56, 4, 92, 0],                     // '\xc2'
    [52, 22, 23, 0],                    // '\xc3'
    [0, 1, 3, 0],                       // '\xc4'
    [1, 2, 0, 0],                       // '\xc5'
    [0, 0, 6, 0],                       // '\xc6'
    [0, 0, 10, 0],                      // '\xc7'
    [0, 0, 0, 0],                       // '\xc8'
    [0, 0, 0, 0],                       // '\xc9'
    [0, 0, 0, 0],                       // '\xca'
    [0, 0, 1, 0],                       // '\xcb'
    [0, 1, 0, 0],                       // '\xcc'
    [0, 8, 0, 0],                       // '\xcd'
    [1, 1, 23, 0],                      // '\xce'
    [0, 1, 5, 0],                       // '\xcf'
    [0, 11, 151_328, 0],                // '\xd0'
    [0, 4, 64_676, 0],                  // '\xd1'
    [0, 3, 0, 0],                       // '\xd2'
    [0, 0, 0, 0],                       // '\xd3'
    [0, 0, 0, 0],                       // '\xd4'
    [0, 0, 0, 0],                       // '\xd5'
    [0, 0, 0, 0],                       // '\xd6'
    [0, 0, 0, 0],                       // '\xd7'
    [0, 0, 6, 0],                       // '\xd8'
    [0, 0, 0, 0],                       // '\xd9'
    [0, 0, 0, 0],                       // '\xda'
    [0, 0, 0, 0],                       // '\xdb'
    [0, 0, 0, 0],                       // '\xdc'
    [0, 0, 0, 0],                       // '\xdd'
    [0, 0, 0, 0],                       // '\xde'
    [0, 0, 0, 0],                       // '\xdf'
    [0, 1, 0, 0],                       // '\xe0'
    [0, 4, 0, 0],                       // '\xe1'
    [54, 38, 383, 0],                   // '\xe2'
    [0, 23, 1_215, 0],                  // '\xe3'
    [0, 1, 28_699, 0],                  // '\xe4'
    [0, 2, 38_205, 0],                  // '\xe5'
    [0, 3, 29_330, 0],                  // '\xe6'
    [0, 1, 17_061, 0],                  // '\xe7'
    [0, 2, 16_174, 0],                  // '\xe8'
    [0, 1, 8_795, 0],                   // '\xe9'
    [0, 0, 0, 0],                       // '\xea'
    [0, 0, 0, 0],                       // '\xeb'
    [0, 0, 0, 0],                       // '\xec'
    [0, 0, 0, 0],                       // '\xed'
    [0, 0, 564, 0],                     // '\xee'
    [1, 3, 5_337, 0],                   // '\xef'
    [0, 3, 0, 0],                       // '\xf0'
    [0, 0, 0, 0],                       // '\xf1'
    [0, 0, 0, 0],                       // '\xf2'
    [0, 0, 0, 0],                       // '\xf3'
    [0, 0, 0, 0],                       // '\xf4'
    [0, 0, 0, 0],                       // '\xf5'
    [0, 0, 0, 0],                       // '\xf6'
    [0, 0, 0, 0],                       // '\xf7'
    [0, 0, 0, 0],                       // '\xf8'
    [0, 0, 0, 0],                       // '\xf9'
    [0, 0, 0, 0],                       // '\xfa'
    [0, 0, 0, 0],                       // '\xfb'
    [0, 0, 0, 0],                       // '\xfc'
    [0, 0, 0, 0],                       // '\xfd'
    [0, 0, 0, 0],                       // '\xfe'
    [0, 0, 0, 0],                       // '\xff'
];

#[cfg(test)]
mod tests {
    use super::skips;
    use crate::plan::Encoding::{Code, Table};

    #[test]
    fn a_jump_pays_for_bytes_common_in_one_kind_of_haystack_only() {
        // Digits are 21% of logs and tables and at most 1.5% of the other
        // kinds: 6.2% in the mean with `H` and `W`, but the cost is concave.
        assert!(skips(*b"HW0123456789", Code));
        assert!(skips(*b"\"\\", Code));
        // Common in each kind.
        assert!(!skips(*b" ", Code));
        assert!(!skips(*b"ABCDEFGHIJKLMNOPQRSTUVWXYZ", Code));
    }

    #[test]
    fn a_jump_out_of_a_static_table_pays_for_more_bytes() {
        // A static table steps more slowly than the four-byte table.
        assert!(skips(*b"ABCDEFGHIJKLMNOPQRSTUVWXYZ", Table));
        assert!(!skips(*b"abcdefghijklmnopqrstuvwxyz", Table));
    }
}
