#!/usr/bin/env python3
"""What the kernel answered to prov_goals.py's statements.

  prov_verdicts.py <dir>

Reads <dir>/index.tsv, and per module <dir>/PV_<number>.rc (the compiler's exit code) and
<dir>/PV_<number>.log (what it printed). A module counts when its file compiled to the end
(exit code 0): then `sums` and every `c_<k>` were accepted, and each printed

  (k, [bytes: no source], [bytes: parameters only], [bytes: allocations only], [bytes: both])

lists accesses the accepted `c_<k>` names. Writes <dir>/acc.tsv, one row per such access:

  PV_<number>  <label>  <position>  <instruction>  N | P | F | M

  N  no source: the statement says the run never stands there
  P  what one of the function's locals held at entry
  F  what a call of the allocator left in the execution
  M  one or the other

the shape yard_sum.py reads every rule's answers in. An access of the index the kernel listed in
no list is not written: nothing was said of it.
"""
import collections
import glob
import os
import re
import sys

OUT_OF_TIME = {"124", "137", "142"}
LIST = r"(\[[^\]]*\]|nil)"
ROW = re.compile(r"= \((\d+), " + ", ".join([LIST] * 4) + r"\)")
SIZES = re.compile(r"= \((\d+)%nat, (\d+)%nat\)")


def nums(s):
    return [int(x) for x in re.findall(r"\d+", s)]


def main():
    d = sys.argv[1]
    where = collections.defaultdict(dict)       # goal -> (position, byte) -> instruction
    label_of = {}
    for line in open(f"{d}/index.tsv", encoding="utf-8"):
        t = line.split()
        if len(t) == 5:
            where[t[0]][(int(t[2]), int(t[3]))] = int(t[4])
            label_of[t[0]] = t[1]
    tot = collections.Counter()
    listed = sum(len(v) for v in where.values())
    goals = sorted(glob.glob(f"{d}/PV_*.v"))
    slow = []
    with open(f"{d}/acc.tsv", "w", encoding="utf-8") as acc:
        for p in goals:
            goal = os.path.basename(p)[:-2]
            try:
                t = open(f"{d}/{goal}.rc", encoding="utf-8").read().split()
                rc, secs = t[0], int(t[1]) if len(t) > 1 and t[1].isdigit() else 0
            except (OSError, IndexError):
                rc, secs = "98", 0
            slow.append((secs, goal, rc))
            if rc != "0":
                tot["out of time" if rc in OUT_OF_TIME else "no answer" if rc in ("97", "98") else "not accepted"] += 1
                continue
            tot["accepted"] += 1
            try:
                text = " ".join(open(f"{d}/{goal}.log", encoding="utf-8", errors="replace").read().split())
            except OSError:
                text = ""
            ms = SIZES.search(text)
            if ms:
                tot["functions with one result"] += int(ms.group(1))
                tot["summaries kept"] += int(ms.group(2))
            for mt in ROW.finditer(text):
                k = int(mt.group(1))
                for kind, s in zip("NPFM", mt.groups()[1:]):
                    for byte in nums(s):
                        j = where[goal].get((k, byte))
                        if j is None:
                            tot["stray"] += 1
                            continue
                        acc.write(f"{goal}\t{label_of[goal]}\t{k}\t{j}\t{kind}\n")
                        tot[kind] += 1
    print(f"== where a header word's address came from, over joins and through calls (proofs/GuardProv.v): "
          f"{len(goals)} module statement(s)")
    print(f"   accepted {tot['accepted']}; not accepted {tot['not accepted']}; out of time {tot['out of time']}; "
          f"no answer {tot['no answer']}")
    print(f"   in the accepted modules: {tot['functions with one result']} function(s) with one result, "
          f"{tot['summaries kept']} summary(ies) the kernel proposed and then checked")
    named = tot["N"] + tot["P"] + tot["F"] + tot["M"]
    print(f"   loads and stores of the first twelve bytes past their address, as the script lists them: {listed}; "
          f"of those the accepted statements name {named}:")
    print(f"      {tot['P']:>8}  what one of the function's locals held at entry")
    print(f"      {tot['F']:>8}  what a call of the allocator left in the execution")
    print(f"      {tot['M']:>8}  one or the other")
    print(f"      {tot['N']:>8}  no source (the statement says the run never stands there)")
    if tot["stray"]:
        print(f"   !! {tot['stray']} access(es) the kernel listed at a byte the index does not have (not counted)")
    slow.sort(reverse=True)
    print("   slowest: " + "; ".join(f"{g} {s} s (exit {rc})" for s, g, rc in slow[:5]))
    bad = [(g, rc) for s, g, rc in slow if rc != "0"]
    for g, rc in sorted(bad)[:12]:
        print(f"   not counted: {g} ({label_of.get(g, '?')}), exit {rc}")


if __name__ == "__main__":
    main()
