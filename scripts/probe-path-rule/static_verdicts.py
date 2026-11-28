#!/usr/bin/env python3
"""Read the kernel's answers for the static-area rule.

  static_verdicts.py <goals dir> <functions.tsv> [--timeout-code N]

<goals dir> holds index.tsv from static_goals.py and per goal `<goal>.rc` (`<exit code>
<seconds>`: 0 the statement's file compiled, so the kernel evaluated `statics_ok ... = true`).
A listed access is `below the heap` when its function's statement is accepted (GuardStatic.v's
`static_sound`: in every run of its window the bytes it touches lie under the heap's start),
`refused` or `out of time` otherwise. Writes one line per function to <functions.tsv> (label,
position, function, accesses, verdict, seconds) and prints the totals over accesses.
"""
import collections
import sys


def main():
    goals, out_path = sys.argv[1], sys.argv[2]
    rest = sys.argv[3:]
    timeout_code = "124"
    if "--timeout-code" in rest:
        timeout_code = rest[rest.index("--timeout-code") + 1]
    answers, out = {}, []
    acc, fns, labels = collections.Counter(), collections.Counter(), set()
    for line in open(f"{goals}/index.tsv", encoding="utf-8"):
        goal, label, pos, func, count = line.rstrip("\n").split("\t")
        if goal not in answers:
            answers[goal] = open(f"{goals}/{goal}.rc", encoding="utf-8").read().split()
        rc, secs = answers[goal]
        v = "below the heap" if rc == "0" else "out of time" if rc == timeout_code else "refused"
        acc[v] += int(count)
        fns[v] += 1
        labels.add(label)
        out.append((label, pos, func, count, v, secs))
    with open(out_path, "w", encoding="utf-8") as f:
        for r in out:
            f.write("\t".join(r) + "\n")
    n = sum(acc.values())
    print(f"static-area rule: {n} access(es) at a constant address, in {sum(fns.values())} function(s) of {len(labels)} "
          f"module(s); {len(answers)} distinct statement(s)")
    for k in ("below the heap", "refused", "out of time"):
        print(f"   {k:<16} {acc[k]:>7}  {100.0 * acc[k] / n if n else 0.0:.2f}%   ({fns[k]} function(s))")
    shown = 0
    for r in out:
        if r[4] != "below the heap" and shown < 20:
            print(f"  {r[0]}: function {r[2]}: {r[4]} ({r[3]} access(es))")
            shown += 1


if __name__ == "__main__":
    main()
