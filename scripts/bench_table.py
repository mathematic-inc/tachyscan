"""Prints criterion's median estimates as one Markdown table per group."""

import json
import pathlib
import sys

root = pathlib.Path(sys.argv[1])
groups = {}
for est in sorted(root.glob("*/*/new/estimates.json")):
    group, engine = est.parts[-4], est.parts[-3]
    bench = json.loads((est.parent / "benchmark.json").read_text())
    median = json.loads(est.read_text())["median"]
    tp = bench.get("throughput") or {}
    groups.setdefault(group, []).append((engine, median, tp))

for group, rows in sorted(groups.items()):
    best = min(m["point_estimate"] for _, m, _ in rows)
    print(f"### {group}\n")
    print("| engine | median | 95% CI | throughput | vs fastest |")
    print("|---|---:|---:|---:|---:|")
    for engine, m, tp in sorted(rows, key=lambda r: r[1]["point_estimate"]):
        ns = m["point_estimate"]
        lo, hi = m["confidence_interval"]["lower_bound"], m["confidence_interval"]["upper_bound"]
        if "Bytes" in tp:
            throughput = f"{tp['Bytes'] / ns:.2f} GB/s"
        elif "Elements" in tp:
            throughput = f"{tp['Elements'] / ns * 1e3:.1f} M/s"
        else:
            throughput = ""
        fmt = lambda v: f"{v / 1e6:.3f} ms" if v >= 1e6 else f"{v / 1e3:.1f} µs"
        print(f"| {engine} | {fmt(ns)} | {fmt(lo)}–{fmt(hi)} | {throughput} | {ns / best:.2f}× |")
    print()
