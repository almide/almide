#!/usr/bin/env python3
"""What the kernel answered to drop_goals.py's statements.

  drop_verdicts.py <dir>

Reads <dir>/index.tsv (DR_<number>, label, function index, loads and stores in it, position), and per
module <dir>/DR_<number>.rc (the compiler's exit code) and <dir>/DR_<number>.log (what it
printed). A module counts when its file compiled to the end (exit code 0): then `dec_ok`,
`free_ok` and `v_ok` were accepted, and the printed list `[(index, true|false); ...]` is the one
`v_ok` checked. Writes <dir>/bodies.tsv, one row per function answered `true`:

  DR_<number>  <label>  <function index>  <loads and stores in it>  <its position among the defined functions>

The rows read are counted against the functions asked about: a pair this does not read is
named, not lost.
"""
import collections
import glob
import os
import re
import sys

PAIR = re.compile(r"\((\d+),(true|false)\)")
OUT_OF_TIME = {"124", "137", "142"}


def main():
    d = sys.argv[1]
    asked = collections.defaultdict(dict)       # goal -> function index -> accesses
    label_of, position = {}, {}
    changed = collections.defaultdict(dict)     # goal -> number asked under -> kind of change
    ctl = collections.Counter()
    for line in open(f"{d}/index.tsv", encoding="utf-8"):
        t = line.rstrip("\n").split("\t")
        if len(t) >= 4:
            label_of[t[0]] = t[1]
            if len(t) > 5 and t[5] != "-":
                changed[t[0]][int(t[2])] = t[5]      # a body with one byte changed: a control
                continue
            asked[t[0]][int(t[2])] = int(t[3])
            if len(t) > 4:
                position[(t[0], int(t[2]))] = t[4]
    tot = collections.Counter()
    unread, bad = [], []
    with open(f"{d}/bodies.tsv", "w", encoding="utf-8") as out:
        for p in sorted(glob.glob(f"{d}/DR_*.v")):
            goal = os.path.basename(p)[:-2]
            try:
                rc = open(f"{d}/{goal}.rc", encoding="utf-8").read().split()[0]
            except (OSError, IndexError):
                rc = "98"
            tot["functions asked"] += len(asked[goal])
            tot["accesses asked"] += sum(asked[goal].values())
            if rc != "0":
                tot["out of time" if rc in OUT_OF_TIME else "no answer" if rc in ("97", "98") else "not accepted"] += 1
                bad.append((goal, rc))
                continue
            tot["accepted"] += 1
            try:
                text = "".join(open(f"{d}/{goal}.log", encoding="utf-8", errors="replace").read().split())
            except OSError:
                text = ""
            seen = set()
            pairs = [(int(i), v) for i, v in PAIR.findall(text)]
            truly = {i for i, v in pairs if v == "true" and i in asked[goal]}
            for i, v in pairs:
                if i in changed[goal]:
                    # counted only for a body the kernel read as one of the family unchanged
                    if i % 1000000 in truly:
                        ctl[(changed[goal][i], v)] += 1
                    continue
                if i not in asked[goal]:
                    tot["stray"] += 1
                    continue
                seen.add(i)
                if v == "true":
                    tot["bodies"] += 1
                    tot["accesses"] += asked[goal][i]
                    out.write(f"{goal}\t{label_of[goal]}\t{i}\t{asked[goal][i]}\t{position.get((goal, i), '-')}\n")
                else:
                    tot["not bodies"] += 1
                    tot["accesses not"] += asked[goal][i]
            tot["read"] += len(seen)
            tot["in accepted"] += len(asked[goal])
            if len(seen) != len(asked[goal]):
                unread.append((goal, len(asked[goal]) - len(seen)))
    n = len(glob.glob(f"{d}/DR_*.v"))
    print(f"== the release family (proofs/StructuralDrop.v): {n} module statement(s)")
    print(f"   accepted {tot['accepted']}; not accepted {tot['not accepted']}; out of time {tot['out of time']}; "
          f"no answer {tot['no answer']}  (accepted: the module's own `dec` and `free` decode to the proven trees, "
          f"and the list below is the kernel's)")
    print(f"   functions asked about (one parameter, opening like a release): {tot['functions asked']}, holding "
          f"{tot['accesses asked']} loads and stores")
    print(f"   of those, bodies of the family (`release_ok`: the five statements, a quiet tail that hands on only "
          f"loaded words and never calls the free, the free through the module's proven free, the floor the module's `dec` reads): {tot['bodies']}, holding {tot['accesses']}")
    print(f"   answered `false`: {tot['not bodies']}, holding {tot['accesses not']}")
    print(f"   pairs read from what the accepted statements printed: {tot['read']} of {tot['in accepted']} function(s) asked about there")
    if unread:
        print(f"   !! {sum(k for _, k in unread)} pair(s) of {len(unread)} accepted module(s) NOT READ (counted nowhere: the "
              f"reader's fault, not the kernel's): " + ", ".join(f"{g} {k}" for g, k in unread[:8]))
    if tot["stray"]:
        print(f"   !! {tot['stray']} pair(s) the kernel printed for a function the index does not have (not counted)")
    for g, rc in bad[:12]:
        print(f"   not counted: {g} ({label_of.get(g, '?')}), exit {rc}")
    if ctl:
        print("== a control: bodies of the family with ONE byte changed (its place kept), asked the same question")
        print(f"   {'the change':<14} {'made':>7} {'refused':>8} {'STILL A BODY':>13}")
        for kind in ("count-test", "free-callee", "count-store", "trap-test", "floor-test", "decrement", "field", "child"):
            no, yes = ctl[(kind, "false")], ctl[(kind, "true")]
            note = "   (the family does not look at which word is handed on, nor to which routine: a stated limit)" if kind in ("field", "child") else ""
            print(f"   {kind:<14} {no + yes:>7} {no:>8} {yes:>13}{note}")
        broken = sum(ctl[(k, "true")] for k in ("count-test", "free-callee", "count-store", "trap-test", "floor-test", "decrement"))
        print(f"   changes of the count's discipline or of the free still read as a body: {broken}")
        if broken:
            sys.exit(1)


if __name__ == "__main__":
    main()
