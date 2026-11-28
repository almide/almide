#!/usr/bin/env python3
"""Read the kernel's answers for the release rule.

  release_verdicts.py <goals dir> <frames.tsv> [--timeout-code N]
  release_verdicts.py <goals dir> <frames.tsv> --replay <name>

<goals dir> holds index.tsv from release_goals.py and per goal `<goal>.rc` (`<exit code>
<seconds>`: 0 the statement's file compiled, so the kernel evaluated `release_ok ... = true`).
A frame with a live release call is

  accepted     the kernel found the calls itself, each has its own recorded event, and a
               named event's call is handed what its name stands for (GuardRelease.v's
               `release_sound`)
  refused      the kernel was asked and did not accept
  not placed   the proposer could give some call no event, so nothing was asked
  out of time

Writes one line per frame to <frames.tsv> (label, position, function, calls, calls given an
event, verdict, seconds) and prints the totals per label.

With --replay, the labels must be `unpatched` and `defect`. The rule tells the modules apart
when no statement ran out of time and some function (by its position) is accepted in the
unpatched module and not in the defect module.
"""
import collections
import sys


def main():
    goals, out_path = sys.argv[1], sys.argv[2]
    rest = sys.argv[3:]
    timeout_code = "124"
    if "--timeout-code" in rest:
        timeout_code = rest[rest.index("--timeout-code") + 1]
    answers, sig_answers, out = {}, {}, []
    t = collections.defaultdict(collections.Counter)
    by_pos = collections.defaultdict(dict)
    for line in open(f"{goals}/index.tsv", encoding="utf-8"):
        goal, label, pos, func, calls, got, sgoal = line.rstrip("\n").split("\t")
        secs = "0"
        if goal == "-":
            v = "not placed"
        else:
            if goal not in answers:
                answers[goal] = open(f"{goals}/{goal}.rc", encoding="utf-8").read().split()
            rc, secs = answers[goal]
            v = "accepted" if rc == "0" else "out of time" if rc in (timeout_code, "97", "98") else "refused"
            if v == "accepted" and sgoal != "-":
                # the signatures its windows use, read by the kernel from the module's sections
                if sgoal not in sig_answers:
                    sig_answers[sgoal] = open(f"{goals}/{sgoal}.rc", encoding="utf-8").read().split()
                src = sig_answers[sgoal][0]
                if src != "0":
                    v = "out of time" if src in (timeout_code, "97", "98") else "refused"
                t[label]["passing a call"] += 1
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
        for v in ("accepted", "refused", "not placed", "out of time"):
            print(f"   {v:<12} {tot[v]:>7}  {100.0 * tot[v] / n if n else 0:.2f}%")
        print(f"   release calls in accepted frames: {tot['calls judged']} of {tot['calls']}")
        bad = sum(1 for a in sig_answers.values() if a[0] != "0")
        print(f"   frames with a window that passes a call of another function: {tot['passing a call']}; "
              f"the signatures, read by the kernel from the module's sections: {len(sig_answers)} statement(s), "
              f"{len(sig_answers) - bad} accepted")
        return
    name = rest[rest.index("--replay") + 1]
    b, d = t["unpatched"], t["defect"]
    for label, c in (("unpatched", b), ("defect", d)):
        print(f"{label}: {c['frames']} frame(s) with a live release call ({c['calls']} call(s)): {c['accepted']} accepted, "
              f"{c['refused']} refused, {c['not placed']} not placed, {c['out of time']} out of time")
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
