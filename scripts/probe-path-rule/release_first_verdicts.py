#!/usr/bin/env python3
"""Total the kernel's answers to release_goals.py's `FD_` statements.

  release_first_verdicts.py <goals dir> [--timeout-code N]

<goals dir>/index.tsv lists every frame with a live release call (the goal D_<n> / N_<n> / `-`,
label, position, function, calls, calls given an event, ...); <goals dir>/index-first.tsv lists
the frames the cut left a call of with no event and placed every call of when the calls of the
functions that hand back their first parameter are read as leaving it (FD_<n>, label, position,
function, calls, those callees); FD_<n>.rc holds `<exit code> <seconds>`.

An `FD_` file states proofs/GuardReleaseFirst.v's `release_frame_first` (the tree read under the
changed signatures is the module's tree rewritten; the frozen rule and the tree's rule accept
the frame under them; each callee's tree is one `returns_first_ok` accepts) and, as a second
statement, that the frozen rule REFUSES the same certificates under the module's own
signatures. It counts as accepted only when the whole file compiled.
"""
import collections
import os
import sys


def main():
    goals = sys.argv[1]
    timeout_code = "124"
    if "--timeout-code" in sys.argv:
        timeout_code = sys.argv[sys.argv.index("--timeout-code") + 1]
    left = 0
    for line in open(f"{goals}/index.tsv", encoding="utf-8"):
        t = line.rstrip("\n").split("\t")
        if len(t) >= 6 and t[4] != t[5]:
            left += 1
    rows = []
    path = f"{goals}/index-first.tsv"
    if os.path.exists(path):
        rows = [l.rstrip("\n").split("\t") for l in open(path, encoding="utf-8") if l.strip()]
    c = collections.Counter()
    lines = []
    for goal, label, pos, func, calls, callees in rows:
        rc, sec = "98", "-"
        try:
            rc, sec = open(f"{goals}/{goal}.rc", encoding="utf-8").read().split()
        except (OSError, ValueError):
            pass
        ans = ("accepted" if rc == "0" else "out of time" if rc in (timeout_code, "137") else
               "no answer" if rc == "98" else "not accepted")
        c[ans] += 1
        lines.append(f"   {label} position {pos} fn {func} ({calls} call(s)), callee(s) {callees}: {ans} ({sec} s)")
    print(f"== release rule, the {left} frame(s) the cut left a call of with no event: {len(rows)} placed every call "
          f"when the calls of functions that hand back their first parameter are read as leaving it, and of those: "
          + "; ".join(f"{k} {c[k]}" for k in ("accepted", "not accepted", "out of time", "no answer")))
    print("   (accepted: the kernel checked the callee's tree, the rewritten tree, the frozen rule and the tree's "
          "rule under the changed signatures, and that the same certificates are REFUSED under the module's own)")
    for l in lines:
        print(l)


if __name__ == "__main__":
    main()
