#!/usr/bin/env python3
"""Read the kernel's answers for the view rule.

  view_verdicts.py <goals dir> <functions.tsv> [--timeout-code N]
  view_verdicts.py <goals dir> <functions.tsv> --replay <name> <label>=<sha> <label>=<sha> <summary.tsv>

<goals dir> holds index.tsv from view_goals.py and per goal `<goal>.rc` (`<exit code>
<seconds>`: 0 the statement's file compiled, so the kernel evaluated the statement to true).
Per label (a module):

  the lists       the counted globals whose list of the functions that may rebind them the
                  kernel found closed over every function body (`W_`), of how many
  the functions   with a call that may rebind a counted global, each `accepted` (the kernel
                  evaluated `views_ok` to true), `refused`, `out of time`, or `not counted`
                  (the kernel's own count of those calls is not the cutter's: `C_`)

A function is only judged under a list the kernel found closed. Writes one line per function
and global to <functions.tsv> and prints the totals. With --replay, the two labels must be
`unpatched` and `defect`: the rule tells the modules apart when every list is closed in both,
none ran out of time, and the defect module has a refused function while the unpatched one
has none.
"""
import collections
import sys


def main():
    goals, out_path = sys.argv[1], sys.argv[2]
    rest = sys.argv[3:]
    timeout_code = "124"
    if "--timeout-code" in rest:
        timeout_code = rest[rest.index("--timeout-code") + 1]
    lists = collections.defaultdict(dict)          # label -> g -> closed?
    answers = collections.defaultdict(dict)        # label -> (pos, func, g) -> {kind: (rc, secs, points)}
    labels = []
    for line in open(f"{goals}/index.tsv", encoding="utf-8"):
        goal, label, kind, pos, func, g, n = line.rstrip("\n").split("\t")
        if label not in labels:
            labels.append(label)
        rc, secs = open(f"{goals}/{goal}.rc", encoding="utf-8").read().split()
        if kind == "closed":
            lists[label][g] = "closed" if rc == "0" else "out of time" if rc == timeout_code else "not closed"
        else:
            answers[label].setdefault((pos, func, g), {})[kind] = (rc, secs, n)
    out, totals, points = [], collections.defaultdict(collections.Counter), collections.Counter()
    for label in labels:
        for (pos, func, g), a in answers[label].items():
            rc, secs, n = a["views"]
            crc = a["count"][0]
            if lists[label].get(g) != "closed":
                v = "list not closed"
            elif crc != "0":
                v = "out of time" if crc == timeout_code else "not counted"
            else:
                v = "accepted" if rc == "0" else "out of time" if rc == timeout_code else "refused"
            totals[label][v] += 1
            points[label] += int(n)
            out.append((label, pos, func, g, n, v, secs))
    with open(out_path, "w", encoding="utf-8") as f:
        for r in out:
            f.write("\t".join(r) + "\n")
    for label in labels:
        t, ls = totals[label], lists[label]
        closed = sum(1 for v in ls.values() if v == "closed")
        print(f"{label}: {closed} of {len(ls)} counted global(s) with a closed list of the functions that may rebind it; "
              f"{sum(t.values())} function(s) with a call that may ({points[label]} call(s)): {t['accepted']} accepted, "
              f"{t['refused']} refused, {t['out of time']} out of time, {t['not counted']} not counted, "
              f"{t['list not closed']} under a list that is not closed")
    for r in out:
        if r[5] != "accepted":
            print(f"  {r[0]}: function {r[2]}, global {r[3]}: {r[5]} ({r[4]} call(s) that may rebind it)")
    if "--replay" not in rest:
        return
    i = rest.index("--replay")
    replay = rest[i + 1]
    shas = dict(a.split("=", 1) for a in rest[i + 2:i + 4])
    with open(rest[i + 4], "a", encoding="utf-8") as f:
        for label in shas:
            t, ls = totals[label], lists[label]
            f.write(f"{replay}\t{label}\t{shas[label]}\t{len(ls)}\t{sum(1 for v in ls.values() if v == 'closed')}\t"
                    f"{sum(t.values())}\t{points[label]}\t{t['accepted']}\t{t['refused']}\t{t['out of time']}\n")
    b, d = totals["unpatched"], totals["defect"]
    open_lists = [v for label in ("unpatched", "defect") for v in lists[label].values() if v != "closed"]
    if b["out of time"] + d["out of time"] or "out of time" in open_lists:
        print(f"VERDICT {replay}: no verdict: a statement ran out of time")
    elif open_lists or b["not counted"] + d["not counted"]:
        print(f"VERDICT {replay}: no verdict: a list of the functions that may rebind a global is not closed, or a count differs")
    elif d["refused"] > 0 and b["refused"] == 0:
        print(f"VERDICT {replay}: the view rule tells them apart: {d['refused']} function(s) refused in the defect module, "
              f"none in the unpatched module (functions with a call that may rebind a counted global: unpatched "
              f"{sum(b.values())}, defect {sum(d.values())})")
    else:
        print(f"VERDICT {replay}: the view rule does not tell them apart (functions refused: unpatched {b['refused']} of "
              f"{sum(b.values())}, defect {d['refused']} of {sum(d.values())})")


if __name__ == "__main__":
    main()
