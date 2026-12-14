"""Adds `tachyscan` to the `engines` list of each benchmark in ACCEPTED,
a file with the name of one benchmark on each line.

    python3 -I bench/rebar/add_engine.py REBAR_CHECKOUT ACCEPTED
"""

import pathlib
import re
import sys

rebar, accepted = sys.argv[1:3]
defs = pathlib.Path(rebar, "benchmarks", "definitions")
by_file = {}
for line in pathlib.Path(accepted).read_text().splitlines():
    group, _, name = line.strip().rpartition("/")
    by_file.setdefault(group, set()).add(name)
added = 0
for group, names in by_file.items():
    path = defs / f"{group}.toml"
    blocks = re.split(r"(?m)^(?=\[\[bench\]\])", path.read_text())
    for i, block in enumerate(blocks):
        m = re.search(r"(?m)^name = ['\"]([^'\"]+)['\"]", block)
        if not m or m.group(1) not in names:
            continue
        new, n = re.subn(r"(?m)^engines = \[\n", "engines = [\n  'tachyscan',\n", block, count=1)
        assert n == 1, (path, m.group(1))
        blocks[i] = new
        added += 1
    path.write_text("".join(blocks))
print(f"add-engine: tachyscan in {added} benchmarks")
