#!/usr/bin/env python3
"""Read the kernel's answers for the header rule.

  header_verdicts.py <goals dir> <functions.tsv> [--timeout-code N]

<goals dir> holds index.tsv and acc.tsv from header_goals.py and per goal `<goal>.rc` (`<exit
code> <seconds>`: 0 the statement's file compiled, so the kernel evaluated `headers_ok ... =
true`). A listed access is `a header word` when its function's statement is accepted
(GuardHeader.v's `header_sound`: in every run of its window the address is the value the named
local holds, or what the named allocation returned, and the bytes touched are in the first
twelve from it), `refused` or `out of time` otherwise. This is a rule of POSITION ONLY: it does
not show that the local holds a block. Writes one line per function to <functions.tsv> (label,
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

    def verdict(goal):
        if goal not in answers:
            answers[goal] = open(f"{goals}/{goal}.rc", encoding="utf-8").read().split()
        rc = answers[goal][0]
        return "a header word" if rc == "0" else "out of time" if rc in (timeout_code, "97", "98") else "refused"

    for line in open(f"{goals}/index.tsv", encoding="utf-8"):
        goal, label, pos, func, count = line.rstrip("\n").split("\t")
        v = verdict(goal)
        acc[v] += int(count)
        fns[v] += 1
        labels.add(label)
        out.append((label, pos, func, count, v, answers[goal][1]))
    kinds = collections.Counter()
    for line in open(f"{goals}/acc.tsv", encoding="utf-8"):
        goal, label, pos, j, k = line.rstrip("\n").split("\t")[:5]
        if verdict(goal) == "a header word":
            kinds[k] += 1
    with open(out_path, "w", encoding="utf-8") as f:
        for r in out:
            f.write("\t".join(r) + "\n")
    n = sum(acc.values())
    print(f"header rule (position only): {n} access(es) to a header word through a local or a fresh block, in "
          f"{sum(fns.values())} function(s) of {len(labels)} module(s); {len(answers)} distinct statement(s)")
    for v in ("a header word", "refused", "out of time"):
        print(f"   {v:<14} {acc[v]:>7}  {100.0 * acc[v] / n if n else 0:.2f}%   ({fns[v]} function(s))")
    print(f"   accepted, by what the address is: the value a local holds {kinds['L']}, the low half of a 64-bit "
          f"local {kinds['W']}, a block the path allocated {kinds['F']}")


if __name__ == "__main__":
    main()
