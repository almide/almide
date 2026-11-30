#!/usr/bin/env python3
"""What the kernel answered to part_goals.py's statements.

  part_verdicts.py <dir>

Reads <dir>/index.tsv (PT_<number>, label, print|copy|concat, function, position, loads and
stores in it), and per module <dir>/PT_<number>.rc (the compiler's exit code) and
<dir>/PT_<number>.log (what it printed: the list PV of `(function, descriptor, area's address,
true|false)`, the list CV of `(function, true|false)` and the list JV of `(function, the function
it calls, true|false)`). A function counts when its module's file compiled to the end and its list
has it with `true`: then, by proofs/GuardPartPrint.v's `prints_all_sound`, proofs/GuardPartCopy.v's
`copies_all_sound` or proofs/GuardPartConcat.v's `concats_all_sound`, the tree the kernel reads
from the module for that function IS the tree the routine's theorem is proved about.

Writes <dir>/bodies-print.tsv, <dir>/bodies-copy.tsv and <dir>/bodies-concat.tsv:
  <label>  <function>  <loads and stores>  <position>
per such function (the shape yard_sum.py reads a row of bodies in).

With the one-byte changes (<dir>/PT_<number>_M<j>.*, part_goals.py --mutants): prints, per
routine and change, how many candidates were asked again and how many were still answered
`true`, and ends with exit code 1 if any was.
"""
import collections
import glob
import os
import re
import sys

PROW = re.compile(r"\((\d+),(\d+),(\d+),(true|false)\)")
CROW = re.compile(r"\((\d+),(true|false)\)")
JROW = re.compile(r"\((\d+),(\d+),(true|false)\)")
OUT_OF_TIME = {"124", "137", "142"}
KINDS = {"print": ["chunk", "length-offset", "branch", "callee", "newline-offset"],
         "copy": ["threshold", "eight", "load-offset", "branch", "step"],
         "concat": ["length-offset", "header", "threshold", "branch", "second-length"]}
WHAT = {"print": "the routine that prints a line (proofs/GuardPartPrint.v, `print_hands`)",
        "copy": "the routine that copies bytes (proofs/GuardPartCopy.v, `copy_ends`)",
        "concat": "the routine that joins two strings (proofs/GuardPartConcat.v, `concat_ends`)"}


def answers(d, goal):
    """(exit code, {(kind, function): bool}) of one statement file."""
    try:
        rc = open(f"{d}/{goal}.rc", encoding="utf-8").read().split()[0]
    except (OSError, IndexError):
        rc = "98"
    if rc != "0":
        return rc, {}
    try:
        text = "".join(open(f"{d}/{goal}.log", encoding="utf-8", errors="replace").read().split())
    except OSError:
        text = ""
    out = {("print", int(m.group(1))): m.group(4) == "true" for m in PROW.finditer(text)}
    out.update({("copy", int(m.group(1))): m.group(2) == "true" for m in CROW.finditer(text)})
    out.update({("concat", int(m.group(1))): m.group(3) == "true" for m in JROW.finditer(text)})
    return rc, out


def main():
    d = sys.argv[1]
    asked = collections.defaultdict(list)       # goal -> [(label, kind, function, position, accesses)]
    for line in open(f"{d}/index.tsv", encoding="utf-8"):
        t = line.rstrip("\n").split("\t")
        if len(t) == 6:
            asked[t[0]].append((t[1], t[2], int(t[3]), int(t[4]), int(t[5])))
    tot = collections.Counter()
    outs = {k: open(f"{d}/bodies-{k}.tsv", "w", encoding="utf-8") for k in KINDS}
    for goal in sorted(asked):
        rc, ans = answers(d, goal)
        if rc != "0":
            tot["out of time" if rc in OUT_OF_TIME else "no answer" if rc in ("95", "97", "98")
                else "not accepted"] += 1
            tot["asked in a module with no answer"] += len(asked[goal])
            continue
        tot["accepted"] += 1
        for label, kind, f, k, acc in asked[goal]:
            tot[(kind, "asked")] += 1
            tot[(kind, "asked accesses")] += acc
            if (kind, f) not in ans:
                tot[(kind, "not read")] += 1
            elif ans[(kind, f)]:
                tot[(kind, "true")] += 1
                tot[(kind, "true accesses")] += acc
                outs[kind].write(f"{label}\t{f}\t{acc}\t{k}\n")
            else:
                tot[(kind, "false")] += 1
                tot[(kind, "false accesses")] += acc
    for o in outs.values():
        o.close()
    print(f"== runtime routines whose BODY is proved on the reference run: {len(asked)} module statement(s)")
    print(f"   accepted {tot['accepted']}; not accepted {tot['not accepted']}; out of time {tot['out of time']}; "
          f"no answer {tot['no answer']}  (accepted: the lists below are the kernel's own computation on the "
          f"module's bytes); functions asked in a module whose statement has no answer: "
          f"{tot['asked in a module with no answer']}")
    for kind in KINDS:
        print(f"   {WHAT[kind]}")
        print(f"      functions asked about: {tot[(kind, 'asked')]}, holding {tot[(kind, 'asked accesses')]} loads and stores")
        print(f"      of those, the routine (the tree the kernel reads from the module is the proved tree, instruction "
              f"by instruction): {tot[(kind, 'true')]}, holding {tot[(kind, 'true accesses')]}")
        print(f"      answered `false`: {tot[(kind, 'false')]}, holding {tot[(kind, 'false accesses')]}; asked and not in "
              f"what the statement printed: {tot[(kind, 'not read')]}")
    # the one-byte changes
    muts = sorted(glob.glob(f"{d}/PT_*_M*.v"))
    bad = 0
    if muts:
        c = collections.Counter()
        for p in muts:
            goal = os.path.basename(p)[:-2]
            base, j = goal.rsplit("_M", 1)
            rc, ans = answers(d, goal)
            for _label, kind, f, _k, _acc in asked.get(base, []):
                name = KINDS[kind][int(j)] if j.isdigit() and int(j) < 5 else j
                c[(kind, name, "made")] += 1
                if rc != "0":
                    c[(kind, name, "no answer")] += 1
                elif ans.get((kind, f)) is True:
                    c[(kind, name, "still")] += 1
                    bad += 1
                elif ans.get((kind, f)) is False:
                    c[(kind, name, "refused")] += 1
                else:
                    c[(kind, name, "no answer")] += 1
        print("== a control: each routine's body with ONE byte changed (its place kept), asked the same question")
        print(f"   {'routine':<8} {'the change':<16} {'made':>6} {'refused':>8} {'STILL THE ROUTINE':>18} {'no answer':>10}")
        for kind in KINDS:
            for name in KINDS[kind]:
                if c[(kind, name, "made")]:
                    print(f"   {kind:<8} {name:<16} {c[(kind, name, 'made')]:>6} {c[(kind, name, 'refused')]:>8} "
                          f"{c[(kind, name, 'still')]:>18} {c[(kind, name, 'no answer')]:>10}")
        print(f"   changes still read as the routine: {bad}")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
