#!/usr/bin/env python3
"""Read the kernel's answers for the release rule.

  release_verdicts.py <goals dir> <frames.tsv> [--timeout-code N]
  release_verdicts.py <goals dir> <frames.tsv> --replay <name>

<goals dir> holds index.tsv from release_goals.py and per goal `<goal>.rc` (`<exit code>
<seconds>`: 0 the statement's file compiled, so the kernel evaluated it to `true`).
A frame with a live release call is

  accepted        the kernel found the calls itself, each has its own recorded event, and a
                  named event's call is handed what its name stands for, by a window within the
                  bound (GuardReleaseNone.v's `release_frame_sound`, GuardRelease.v's
                  `release_sound`)
  no certificate  the kernel tried every window within the bound itself and found the calls
                  listed need more events than they may take: no certificates make the rule
                  accept the frame (`release_refused_sound`)
  refused         the kernel was asked about certificates and did not accept them
  not placed      the proposer could give some call no event, and either proposed no refusal
                  or the kernel did not confirm the one it proposed: nobody's verdict
  out of time

Writes one line per frame to <frames.tsv> (label, position, function, calls, calls given an
event, verdict, seconds) and prints the totals per label.

With --replay, the labels must be `unpatched` and `defect`. The rule tells the modules apart
when no statement ran out of time and some function (by its position) is accepted in the
unpatched module and not in the defect module.
"""
import collections
import sys

VERDICTS = ("accepted", "no certificate", "refused", "not placed", "out of time")


def main():
    goals, out_path = sys.argv[1], sys.argv[2]
    rest = sys.argv[3:]
    timeout_code = "124"
    if "--timeout-code" in rest:
        timeout_code = rest[rest.index("--timeout-code") + 1]
    answers, out = {}, []
    t = collections.defaultdict(collections.Counter)
    by_pos = collections.defaultdict(dict)
    for line in open(f"{goals}/index.tsv", encoding="utf-8"):
        goal, label, pos, func, calls, got = line.rstrip("\n").split("\t")
        secs = "0"
        if goal == "-":
            v = "not placed"
        else:
            if goal not in answers:
                answers[goal] = open(f"{goals}/{goal}.rc", encoding="utf-8").read().split()
            rc, secs = answers[goal]
            late = rc in (timeout_code, "97", "98")
            if goal.startswith("N_"):
                # the refusal the proposer named: confirmed by the kernel, or nobody's verdict
                v = "no certificate" if rc == "0" else "out of time" if late else "not placed"
                if rc != "0" and not late:
                    t[label]["refusals not confirmed"] += 1
            else:
                v = "accepted" if rc == "0" else "out of time" if late else "refused"
        t[label][v] += 1
        t[label]["frames"] += 1
        t[label]["calls"] += int(calls)
        if v == "accepted":
            t[label]["calls judged"] += int(calls)
        by_pos[label][pos] = (v, calls, got)
        out.append((label, pos, func, calls, got, v, secs))
    with open(out_path, "w", encoding="utf-8") as f:
        for r in out:
            f.write("\t".join(r) + "\n")
    if "--replay" not in rest:
        tot = collections.Counter()
        for c in t.values():
            tot.update(c)
        n = tot["frames"]
        print(f"release rule: {n} frame(s) with a live release call ({tot['calls']} call(s)) in {len(t)} module(s); "
              f"{len(answers)} distinct statement(s)")
        for v in VERDICTS:
            print(f"   {v:<14} {tot[v]:>7}  {100.0 * tot[v] / n if n else 0:.2f}%")
        print(f"   release calls in accepted frames: {tot['calls judged']} of {tot['calls']}")
        print(f"   refusals the proposer named and the kernel did not confirm (counted under not placed): "
              f"{tot['refusals not confirmed']}")
        return
    name = rest[rest.index("--replay") + 1]
    b, d = t["unpatched"], t["defect"]
    for label, c in (("unpatched", b), ("defect", d)):
        print(f"{label}: {c['frames']} frame(s) with a live release call ({c['calls']} call(s)): "
              + ", ".join(f"{c[v]} {v}" for v in VERDICTS))
    if b["out of time"] + d["out of time"]:
        print(f"VERDICT {name}: the release rule gives no verdict: a statement ran out of time")
        return
    lost = [(pos, by_pos["defect"].get(pos, ("no live release call", "0", "0")))
            for pos, (v, _, _) in sorted(by_pos["unpatched"].items(), key=lambda x: int(x[0]))
            if v == "accepted" and by_pos["defect"].get(pos, ("accepted",))[0] != "accepted"]
    if lost:
        for pos, (v, calls, got) in lost:
            print(f"  function at position {pos}: accepted in the unpatched module; in the defect module {v} "
                  f"({got} of {calls} call(s) given an event)")
        print(f"VERDICT {name}: the release rule tells them apart: {len(lost)} function(s) accepted in the unpatched "
              f"module are not accepted in the defect module (frames accepted: unpatched {b['accepted']} of "
              f"{b['frames']}, defect {d['accepted']} of {d['frames']})")
    else:
        print(f"VERDICT {name}: the release rule does not tell them apart (frames accepted: unpatched {b['accepted']} of "
              f"{b['frames']}, defect {d['accepted']} of {d['frames']})")


if __name__ == "__main__":
    main()
