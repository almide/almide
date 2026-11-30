#!/usr/bin/env python3
"""Total the kernel's answers to release_goals.py's `FD_` and `GD_` statements.

  release_first_verdicts.py <goals dir> [--timeout-code N]

<goals dir>/index.tsv lists every frame with a live release call (the goal D_<n> / N_<n> / `-`,
label, position, function, calls, calls given an event, ...); <goals dir>/index-first.tsv lists
the frames the cut left a call of with no event and placed every call of when it read

  * the calls of the functions that hand back their first parameter as leaving it (FD_<n>:
    proofs/GuardReleaseFirst.v's `release_frame_first`), or
  * a global the record names as a local no instruction of the body names (GD_<n>:
    proofs/GuardReleaseGlobal.v's `release_frame_global`)

(goal, label, position, function, calls, which reading); <goal>.rc holds `<exit code> <seconds>`.

Each file states the frame's acceptance under the reading (the rewritten tree is the module's
tree rewritten; the frozen rule and the tree's rule accept; for a callee, its tree is one
`returns_first_ok` accepts) and, as a second statement, that the frozen rule REFUSES the same
certificates under the body, the record and the signatures as they are. It counts as accepted
only when the whole file compiled.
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
    c = {"FD": collections.Counter(), "GD": collections.Counter()}
    lines = []
    for goal, label, pos, func, calls, what in rows:
        rc, sec = "98", "-"
        try:
            rc, sec = open(f"{goals}/{goal}.rc", encoding="utf-8").read().split()
        except (OSError, ValueError):
            pass
        ans = ("accepted" if rc == "0" else "out of time" if rc in (timeout_code, "137") else
               "no answer" if rc == "98" else "not accepted")
        c[goal[:2]][ans] += 1
        lines.append(f"   {label} position {pos} fn {func} ({calls} call(s)), {what}: {ans} ({sec} s)")
    order = ("accepted", "not accepted", "out of time", "no answer")
    print(f"== release rule, the {left} frame(s) the cut left a call of with no event: {len(rows)} placed every call "
          f"under another reading of the body, and of those:")
    print(f"   calls of functions that hand back their first parameter read as leaving it "
          f"({sum(c['FD'].values())}): " + "; ".join(f"{k} {c['FD'][k]}" for k in order))
    print(f"   a global the record names read as a local no instruction of the body names "
          f"({sum(c['GD'].values())}): " + "; ".join(f"{k} {c['GD'][k]}" for k in order))
    print("   (accepted: the kernel checked that the rewritten tree is the module's tree rewritten, that the "
          "frozen rule and the tree's rule accept the frame under the reading, for a callee that its own tree "
          "hands back its first parameter, and that the same certificates are REFUSED under the frame as it is; "
          "and the file's last term, `whole`, is the frame and those facts put through proofs/GuardReleaseExec.v: "
          "what the certificates say, of every execution through the calls of the frame's function (`exec_r`), "
          "with no premise left about what the calls answered.)")
    for l in lines:
        print(l)


if __name__ == "__main__":
    main()
