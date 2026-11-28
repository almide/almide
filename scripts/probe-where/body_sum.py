#!/usr/bin/env python3
"""sum_body.py <out dir> <all loads+stores of the corpus> [<top N>]
Totals of body_census.py: the functions with no record of their own, by body (same hash = same
body up to renumbered calls, globals and data addresses), ranked by the loads and stores they
carry over the corpus."""
import collections
import glob
import os
import sys

out, allacc = sys.argv[1], int(sys.argv[2])
top = int(sys.argv[3]) if len(sys.argv) > 3 else 40
inst = collections.Counter()      # hash -> instances
progs = collections.defaultdict(set)
acc = collections.Counter()       # hash -> loads+stores carried
size = {}
cls_of = collections.defaultdict(collections.Counter)
example = {}
cls_acc, cls_fn = collections.Counter(), collections.Counter()
for p in glob.glob(out + "/*.bodies"):
    name = os.path.basename(p)[:-7]
    for line in open(p, encoding="utf-8"):
        cls, h, n_ins, n_acc, k = line.split()
        inst[h] += 1
        progs[h].add(name)
        acc[h] += int(n_acc)
        size[h] = (int(n_ins), int(n_acc))
        cls_of[h][cls] += 1
        example.setdefault(h, (name, k))
        cls_acc[cls] += int(n_acc)
        cls_fn[cls] += 1
total = sum(acc.values())
print(f"functions with no record of their own: {sum(inst.values())} instance(s), {len(inst)} distinct bodies, "
      f"{total} loads and stores ({100 * total / allacc:.1f}% of the corpus's {allacc})")
for c, n in cls_acc.most_common():
    print(f"   {c:<18} {cls_fn[c]:>7} function(s) {n:>8} loads and stores ({100 * n / allacc:.1f}%)")
print("\nbodies by how many programs hold them:")
for lo, hi in ((1000, 10 ** 9), (500, 999), (100, 499), (10, 99), (2, 9), (1, 1)):
    hs = [h for h in inst if lo <= len(progs[h]) <= hi]
    a = sum(acc[h] for h in hs)
    print(f"   in {lo}{'+' if hi > 10 ** 8 else '-' + str(hi) if hi != lo else ''} program(s): {len(hs):>6} bodies, "
          f"{a:>7} loads and stores ({100 * a / allacc:.1f}% of the corpus)")
print(f"\nthe {top} bodies that carry the most loads and stores (cumulative share of the corpus):")
cum = 0
for i, (h, a) in enumerate(acc.most_common(top)):
    cum += a
    cl = "/".join(c for c, _ in cls_of[h].most_common(2))
    print(f"  {i + 1:>3} {h} {cl:<22} programs {len(progs[h]):>5} instances {inst[h]:>5} ins {size[h][0]:>5} "
          f"acc/each {size[h][1]:>3} carries {a:>6} cum {100 * cum / allacc:>5.1f}%  e.g. {example[h][0][16:46]}#{example[h][1]}")
