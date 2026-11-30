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
event, verdict, seconds, the tree's answer) and prints the totals per label.

The tree's answer: where <goals dir> holds `T<goal>.rc`, the same question was put to the rule
that reads the function's tree alone (GuardReleaseTreeNone.v): `same` when the kernel evaluated
it to `true` too (an accepted frame is accepted on the tree alone, with the same certificates;
a frame with no certificate has none on the tree either), `not the same`, `out of time`, or
`-` when it was not asked.

The last column: for a frame the cutter left a call of with no event, the kernel's answer to
the certificates release_tree_propose.py made of what the tree offers each call (`TP_<n>.rc`):
`accepted` (on the tree, `release_tree_frame`), `refused`, `out of time`, `none proposed`, or
`-` when that was not asked.

With --replay, the labels must be `unpatched` and `defect`. The rule tells the modules apart
when no statement ran out of time and some function (by its position) is accepted in the
unpatched module and not in the defect module.
"""
import collections
import os
import sys

VERDICTS = ("accepted", "no certificate", "refused", "not placed", "out of time")


def main():
    goals, out_path = sys.argv[1], sys.argv[2]
    rest = sys.argv[3:]
    timeout_code = "124"
    if "--timeout-code" in rest:
        timeout_code = rest[rest.index("--timeout-code") + 1]
    answers, trees, proposed, out = {}, {}, {}, []
    tree_t = collections.Counter()
    own_t = collections.Counter()
    t = collections.defaultdict(collections.Counter)
    by_pos = collections.defaultdict(dict)
    for line in open(f"{goals}/index.tsv", encoding="utf-8"):
        goal, label, pos, func, calls, got, *more = line.rstrip("\n").split("\t")
        offers = more[0] if more else "-"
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
        on_tree = "-"
        if goal != "-":
            if goal not in trees:
                try:
                    trees[goal] = open(f"{goals}/T{goal}.rc", encoding="utf-8").read().split()
                except OSError:
                    trees[goal] = None
            if trees[goal] is not None:
                trc = trees[goal][0]
                on_tree = "same" if trc == "0" else "out of time" if trc in (timeout_code, "97", "98") else "not the same"
                if v in ("accepted", "no certificate"):
                    tree_t[(label, v, on_tree)] += 1
        # A frame the cutter left a call of with no event: was it accepted on the tree, with
        # certificates made of what the tree offers (release_tree_propose.py's `TP_<n>`)?
        own = "-"
        if offers != "-":
            if offers not in proposed:
                tp = f"{goals}/TP_{offers[3:]}"
                if os.path.exists(tp + ".rc"):
                    prc = open(tp + ".rc", encoding="utf-8").read().split()[0]
                    proposed[offers] = ("accepted" if prc == "0" else "out of time" if prc in (timeout_code, "97", "98")
                                        else "refused")
                else:
                    proposed[offers] = "none proposed" if os.path.exists(f"{goals}/tree-proposed.tsv") else "-"
            own = proposed[offers]
            if own != "-":
                own_t[(v, own)] += 1
        by_pos[label][pos] = (v, calls, got, on_tree, own)
        out.append((label, pos, func, calls, got, v, secs, on_tree, own))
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
        if tree_t:
            print("   the same question to the rule that reads the function's tree alone (GuardReleaseTreeNone.v):")
            for v, what in (("accepted", "accepted on the tree with the same certificates"),
                            ("no certificate", "with no certificates on the tree either")):
                c = {k: sum(n for (_, v2, k2), n in tree_t.items() if v2 == v and k2 == k)
                     for k in ("same", "not the same", "out of time")}
                print(f"   {v:<14} {sum(c.values()):>7} asked: {c['same']} {what}, {c['not the same']} not, "
                      f"{c['out of time']} out of time")
        if own_t:
            print("   frames the cutter left a call of with no event, put to the tree's rule with certificates made of "
                  "what the tree offers each call (release_tree_propose.py):")
            for v in ("no certificate", "not placed", "out of time"):
                c = {k: own_t[(v, k)] for k in ("accepted", "refused", "none proposed", "out of time")}
                if sum(c.values()):
                    print(f"   {v:<14} {sum(c.values()):>7}: {c['accepted']} accepted on the tree, {c['refused']} refused, "
                          f"{c['none proposed']} with no certificates to propose, {c['out of time']} out of time")
        return
    name = rest[rest.index("--replay") + 1]
    b, d = t["unpatched"], t["defect"]
    for label, c in (("unpatched", b), ("defect", d)):
        print(f"{label}: {c['frames']} frame(s) with a live release call ({c['calls']} call(s)): "
              + ", ".join(f"{c[v]} {v}" for v in VERDICTS))
    if b["out of time"] + d["out of time"]:
        print(f"VERDICT {name}: the release rule gives no verdict: a statement ran out of time")
        return
    lost = [(pos, base_tree, by_pos["defect"].get(pos, ("no live release call", "0", "0", "-", "-")))
            for pos, (v, _, _, base_tree, _) in sorted(by_pos["unpatched"].items(), key=lambda x: int(x[0]))
            if v == "accepted" and by_pos["defect"].get(pos, ("accepted",))[0] != "accepted"]
    if lost:
        on_tree = 0
        for pos, base_tree, (v, calls, got, bug_tree, bug_own) in lost:
            print(f"  function at position {pos}: accepted in the unpatched module; in the defect module {v} "
                  f"({got} of {calls} call(s) given an event)")
            if bug_own != "-":
                print(f"    the defect one, put to the tree's rule with certificates made of what the tree offers: {bug_own}")
            if base_tree != "-" or bug_tree != "-":
                # The rule that reads the tree alone: the unpatched function accepted with the
                # same certificates, and the defect function with no certificates there either.
                both = base_tree == "same" and v == "no certificate" and bug_tree == "same"
                on_tree += both
                print(f"    on the function's tree alone: the unpatched one accepted: {base_tree}; "
                      f"the defect one with no certificate: {bug_tree if v == 'no certificate' else 'not asked (' + v + ')'}")
        if any(t3 != "-" or d4[3] != "-" for _, t3, d4 in lost):
            print(f"  on the tree alone (GuardReleaseTreeNone.v): {on_tree} of the {len(lost)} function(s) accepted "
                  f"in the unpatched module and with no certificates in the defect module")
        print(f"VERDICT {name}: the release rule tells them apart: {len(lost)} function(s) accepted in the unpatched "
              f"module are not accepted in the defect module (frames accepted: unpatched {b['accepted']} of "
              f"{b['frames']}, defect {d['accepted']} of {d['frames']})")
    else:
        print(f"VERDICT {name}: the release rule does not tell them apart (frames accepted: unpatched {b['accepted']} of "
              f"{b['frames']}, defect {d['accepted']} of {d['frames']})")


if __name__ == "__main__":
    main()
