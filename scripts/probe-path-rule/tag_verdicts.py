#!/usr/bin/env python3
"""Read the kernel's answers for the tag rule.

  tag_verdicts.py <goals dir> <frames.tsv> [--timeout-code N]

<goals dir> holds index.tsv from tag_goals.py and per goal `<goal>.rc` (`<exit code>
<seconds>`: 0 the statement's file compiled, so the kernel evaluated `tags_ok ... = true`).
An access of a variant's field past the tag is

  under its tag test   the cutter gave it a window and the kernel accepted the frame's
                       statement: in every run of the window that reaches the access, the
                       block's tag word is the field's case (GuardTag.v's `tag_sound`)
  refused              its frame's statement was written and the kernel does not accept it
  out of time          the kernel did not answer in time
  not placed           the cutter found no window that holds the test (nothing to ask)

Writes one line per frame to <frames.tsv> (label, position, function, accesses, placed,
verdict, seconds) and prints the totals over accesses.
"""
import collections
import sys


def main():
    goals, out_path = sys.argv[1], sys.argv[2]
    rest = sys.argv[3:]
    timeout_code = "124"
    if "--timeout-code" in rest:
        timeout_code = rest[rest.index("--timeout-code") + 1]
    out, acc, frames = [], collections.Counter(), collections.Counter()
    for line in open(f"{goals}/index.tsv", encoding="utf-8"):
        goal, label, pos, func, total, placed = line.rstrip("\n").split("\t")
        total, placed = int(total), int(placed)
        secs = "0"
        if goal == "-":
            v = "not placed"
        else:
            rc, secs = open(f"{goals}/{goal}.rc", encoding="utf-8").read().split()
            v = "accepted" if rc == "0" else "out of time" if rc == timeout_code else "refused"
        frames[v] += 1
        acc["accesses"] += total
        acc["not placed"] += total - placed
        if v == "accepted":
            acc["under its tag test"] += placed
        elif v != "not placed":
            acc[v] += placed
        out.append((label, pos, func, str(total), str(placed), v, secs))
    with open(out_path, "w", encoding="utf-8") as f:
        for r in out:
            f.write("\t".join(r) + "\n")
    n = acc["accesses"]
    print(f"tag rule: {n} access(es) of a variant's field past the tag, in {sum(frames.values())} frame(s) "
          f"(statements: {frames['accepted']} accepted, {frames['refused']} refused, {frames['out of time']} out of time; "
          f"{frames['not placed']} frame(s) with no access placed)")
    for k in ("under its tag test", "refused", "out of time", "not placed"):
        print(f"   {k:<20} {acc[k]:>6}  {100.0 * acc[k] / n if n else 0.0:.2f}%")
    for r in out:
        if r[5] in ("refused", "out of time"):
            print(f"  {r[0]}: function {r[2]}: {r[5]} ({r[4]} of {r[3]} access(es) placed)")


if __name__ == "__main__":
    main()
