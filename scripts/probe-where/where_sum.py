#!/usr/bin/env python3
"""sum_where.py <out dir>: totals of where_census.py over a corpus."""
import collections
import glob
import json
import sys

tot = collections.Counter()
n = 0
for p in glob.glob(sys.argv[1] + "/*.json"):
    s = open(p, encoding="utf-8").read().strip()
    if s:
        tot.update(json.loads(s))
        n += 1
acc = sum(v for k, v in tot.items() if k.startswith("acc | "))
hdr = sum(v for k, v in tot.items() if k.startswith("hdr | "))
print(f"{n} module(s); loads and stores {acc}; filed as a header word {hdr}; unread functions {tot['unread function']}")
print(f"{'kind of function':<54} {'functions':>10} {'loads+stores':>13} {'share':>7} {'header words':>13} {'of its own':>10}")
rows = sorted((k[6:] for k in tot if k.startswith("acc | ")), key=lambda c: -tot["acc | " + c])
for c in rows:
    a, h = tot["acc | " + c], tot["hdr | " + c]
    print(f"{c:<54} {tot['fn | ' + c]:>10} {a:>13} {100 * a / acc:>6.1f}% {h:>13} {100 * h / a if a else 0:>9.1f}%")
gate = {k: v for k, v in tot.items() if k.startswith("gate ")}
if gate:
    print("\nproposals of develop's three gates (one line of the kept dump each; the kernel judges them after), by kind of function:")
    for k, v in sorted(gate.items(), key=lambda kv: -kv[1]):
        print(f"  {v:8d}  {k[5:]}")
