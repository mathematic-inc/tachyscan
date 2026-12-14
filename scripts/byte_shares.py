"""Prints the table `SHARE_PPM` of `crates/tachyscan_compiler/src/share.rs`
from the haystacks of a rebar checkout: for each byte, its share of each
kind of haystack, in parts per million.

    python3 scripts/byte_shares.py REBAR_CHECKOUT
"""

import pathlib
import sys

KINDS = {
    "English text": [
        "sherlock.txt",
        "opensubtitles/en-sampled.txt",
        "imported/leipzig-3200.txt",
    ],
    "source code": [
        "rust-src-tools-3b0d4813.txt",
        "wild/cpython-226484e4.py",
    ],
    "text in other scripts": [
        "opensubtitles/ru-sampled.txt",
        "opensubtitles/zh-sampled.txt",
    ],
    "logs and tables": [
        "wild/unstructured-to-json.log",
        "wild/UnicodeData-15.0.0.txt",
    ],
}

rebar = pathlib.Path(sys.argv[1])


def shares(path):
    data = (rebar / "benchmarks/haystacks" / path).read_bytes()
    return [data.count(bytes([b])) / len(data) for b in range(256)]


def mean(rows):
    return [sum(col) / len(rows) for col in zip(*rows)]


kinds = [mean([shares(p) for p in paths]) for paths in KINDS.values()]

print("const SHARE_PPM: [[u32; KINDS]; 256] = [")
for b in range(256):
    name = repr(chr(b)) if 32 <= b < 127 else f"'\\x{b:02x}'"
    row = ", ".join(f"{round(kind[b] * 1e6):_}" for kind in kinds)
    print(f"    [{row}], // {name}")
print("];")
