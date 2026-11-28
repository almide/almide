#!/usr/bin/env python3
"""sum.py <out dir>: totals of header_census.py over a corpus."""
import collections
import glob
import json
import sys

tot = collections.Counter()
for p in glob.glob(sys.argv[1] + "/*.json"):
    s = open(p, encoding="utf-8").read().strip()
    if s:
        tot.update(json.loads(s))
allv = tot["all load"] + tot["all store"]
h = {k: v for k, v in tot.items() if k.startswith("h ")}
nh = sum(h.values())
print(f"loads and stores: {allv} (load {tot['all load']}, store {tot['all store']}); no path {tot['nopath load'] + tot['nopath store']}; "
      f"filed as a header word: {nh} ({100 * nh / allv:.1f}%); unread functions {tot['unread function']}")


def table(title, key):
    c = collections.Counter()
    for k, v in h.items():
        c[key(k.split(" | "))] += v
    print(f"\n{title}")
    for k, v in c.most_common(30):
        print(f"  {v:8d}  {100 * v / nh:5.1f}%  {k}")


table("by what the address is:", lambda p: p[1].split(" ")[0])
table("by what the address is, and whether the frame's record names a local holding it:",
      lambda p: p[1].split(" ")[0] + (" " + p[1].split(" ")[1] if p[1].startswith("local") else "") + " / " + p[2])
table("computed addresses, by the outer instruction:", lambda p: p[1] if p[1].startswith("computed") else "(not computed)")
table("loaded addresses, by where the word was read:", lambda p: p[1] if p[1].startswith("loaded") else "(not loaded)")
table("by load or store and static offset:", lambda p: p[0] + " " + p[3])
