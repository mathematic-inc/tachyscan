"""Writes OUT, a table of each benchmark that starts with PREFIX, as rebar
gives it to a runner (`rebar klv`), with its patterns in hex.

    python3 -I bench/rebar/benches.py REBAR_CHECKOUT PREFIX OUT
"""

import glob
import os
import subprocess
import sys
import tomllib

rebar, prefix, out = sys.argv[1:4]
defs = os.path.join(rebar, "benchmarks", "definitions")
names = []
for path in sorted(glob.glob(os.path.join(defs, "**", "*.toml"), recursive=True)):
    group = os.path.relpath(path, defs)[: -len(".toml")]
    with open(path, "rb") as f:
        doc = tomllib.load(f)
    for bench in doc.get("bench", []):
        name = f"{group}/{bench['name']}"
        if name.startswith(prefix) and bench["model"] not in ("compile", "regex-redux"):
            names.append(name)


def klv(data):
    """The keys and values of one KLV document, in order."""
    i, items = 0, []
    while i < len(data):
        k = data.index(b":", i)
        n = data.index(b":", k + 1)
        length = int(data[k + 1 : n])
        items.append((data[i:k].decode(), data[n + 1 : n + 1 + length]))
        i = n + 1 + length + 1
    return items


with open(out, "w") as f:
    for name in names:
        data = subprocess.run(
            ["rebar", "klv", name], cwd=rebar, check=True, capture_output=True
        ).stdout
        items = klv(data)
        one = {k: v.decode() for k, v in items if k in ("model", "case-insensitive", "unicode")}
        patterns = [v.hex() for k, v in items if k == "pattern"]
        f.write(
            f"{name}\t{one['model']}\t{one['case-insensitive']}\t{one['unicode']}\t{','.join(patterns)}\n"
        )
print(f"gen: {len(names)} benchmarks")
