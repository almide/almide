#!/usr/bin/env python3
"""Read the kernel's answers for the field rule or the tag rule on a pair of modules, the
unpatched one and the one with a defect put back, and say whether the rule tells them apart.

  two_sided.py field <goals dir> <name> [--timeout-code N]
  two_sided.py tag   <goals dir> <name> [--timeout-code N]

<goals dir> holds index.tsv from field_goals.py or tag_goals.py (labels `unpatched` and
`defect`) and per goal `<goal>.rc` (`<exit code> <seconds>`: 0 the statement's file compiled).

field: per module, the frames with a located field event: accepted, refused, out of time, and
the located instructions in accepted frames; and the events the cutter could not state
(miss.tsv). The rule tells the modules apart when none ran out of time and the defect module
has a refused frame or an event that could not be stated while the unpatched one has neither.

tag: per module, the accesses of a variant's field past the tag: under their tag test (placed,
in an accepted frame), refused, not placed. The rule tells the modules apart when none ran out
of time, both hold as many such accesses, and fewer of them are under their tag test in the
defect module (or it has a refused frame and the unpatched one has none); or, read as a gate,
when every such access of the unpatched module is under its tag test and some access of the
defect module is not. The verdict line says which.
"""
import collections
import os
import sys


def main():
    mode, goals, name = sys.argv[1], sys.argv[2], sys.argv[3]
    rest = sys.argv[4:]
    timeout_code = "124"
    if "--timeout-code" in rest:
        timeout_code = rest[rest.index("--timeout-code") + 1]
    t = collections.defaultdict(collections.Counter)
    for line in open(f"{goals}/index.tsv", encoding="utf-8"):
        r = line.rstrip("\n").split("\t")
        goal, label = r[0], r[1]
        if goal == "-":
            v = "not placed"
        else:
            rc = open(f"{goals}/{goal}.rc", encoding="utf-8").read().split()[0]
            v = "accepted" if rc == "0" else "out of time" if rc == timeout_code else "refused"
        t[label]["frames"] += 1
        t[label][v] += 1
        if mode == "field":
            n = sum(int(x) for x in r[4:8])
            t[label]["located"] += n
            if v == "accepted":
                t[label]["judged"] += n
        else:
            total, placed = int(r[4]), int(r[5])
            t[label]["accesses"] += total
            if v == "accepted":
                t[label]["under test"] += placed
    if mode == "field" and os.path.exists(f"{goals}/miss.tsv"):
        for line in open(f"{goals}/miss.tsv", encoding="utf-8"):
            t[line.split("\t")[0]]["not stated"] += 1
    b, d = t["unpatched"], t["defect"]
    for label, c in (("unpatched", b), ("defect", d)):
        if mode == "field":
            print(f"{label}: {c['frames']} frame(s) with a located field event: {c['accepted']} accepted, {c['refused']} refused, "
                  f"{c['out of time']} out of time; located instructions judged {c['judged']} of {c['located']}; "
                  f"{c['not stated']} event(s) the cutter could not state")
        else:
            print(f"{label}: {c['accesses']} access(es) of a variant's field past the tag: {c['under test']} under their tag test, "
                  f"{c['refused']} frame(s) refused, {c['out of time']} out of time, {c['not placed']} frame(s) with none placed")
    rule = "field" if mode == "field" else "tag"
    if b["out of time"] + d["out of time"]:
        print(f"VERDICT {name}: the {rule} rule gives no verdict: a statement ran out of time")
    elif mode == "field":
        if (d["refused"] + d["not stated"] > 0) and (b["refused"] + b["not stated"] == 0):
            print(f"VERDICT {name}: the field rule tells them apart: {d['refused']} frame(s) refused and {d['not stated']} event(s) "
                  f"not stated in the defect module, none in the unpatched module")
        else:
            print(f"VERDICT {name}: the field rule does not tell them apart (frames refused: unpatched {b['refused']} of "
                  f"{b['frames']}, defect {d['refused']} of {d['frames']}; events not stated: {b['not stated']} and {d['not stated']})")
    else:
        if b["accesses"] == d["accesses"] and d["under test"] < b["under test"]:
            print(f"VERDICT {name}: the tag rule tells them apart: {b['under test']} of {b['accesses']} access(es) under their tag "
                  f"test in the unpatched module, {d['under test']} in the defect module")
        elif d["refused"] > 0 and b["refused"] == 0:
            print(f"VERDICT {name}: the tag rule tells them apart: {d['refused']} frame(s) refused in the defect module, none in "
                  f"the unpatched module")
        elif b["under test"] == b["accesses"] and d["under test"] < d["accesses"]:
            # the rule read as a gate: every access of a variant's field past the tag must be
            # under its tag test
            print(f"VERDICT {name}: the tag rule tells them apart, read as a gate: every such access is under its tag test "
                  f"in the unpatched module ({b['under test']} of {b['accesses']}), {d['accesses'] - d['under test']} of "
                  f"{d['accesses']} in the defect module have no accepted statement that they are")
        else:
            print(f"VERDICT {name}: the tag rule does not tell them apart (under their tag test: unpatched {b['under test']} of "
                  f"{b['accesses']}, defect {d['under test']} of {d['accesses']})")


if __name__ == "__main__":
    main()
