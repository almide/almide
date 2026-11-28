#!/usr/bin/env python3
"""Read the kernel's answers for the field rule, frame by frame.

  field_verdicts.py <goals dir> <frames.tsv> [--timeout-code N]

<goals dir> holds index.tsv and miss.tsv from field_goals.py and per goal `<goal>.rc`
(`<exit code> <seconds>`: 0 the statement's file compiled, so the kernel evaluated
`fields_walk ... = true`). A frame is `accepted` (every located access of the frame is an access
of its field, inside its layout's payload), `out of time`, `not asked` (code 97 or 98: its
shard's budget ended or its answers are missing) or `refused`. Writes one line per frame to
<frames.tsv> and prints the totals: frames by verdict, and the located instructions of the
accepted frames by kind.
"""
import collections
import sys


def main():
    goals, out_path = sys.argv[1], sys.argv[2]
    rest = sys.argv[3:]
    timeout_code = rest[rest.index("--timeout-code") + 1] if "--timeout-code" in rest else "124"
    frames, kinds, allk = collections.Counter(), collections.Counter(), collections.Counter()
    secs_all, n_stmt = 0, 0
    out, refused = [], []
    for line in open(f"{goals}/index.tsv", encoding="utf-8"):
        goal, label, pos, func, s, a, v, t = line.rstrip("\n").split("\t")
        try:
            rc, secs = open(f"{goals}/{goal}.rc", encoding="utf-8").read().split()
        except OSError:
            rc, secs = "98", "0"
        verdict = "accepted" if rc == "0" else "out of time" if rc == timeout_code else "not asked" if rc in ("97", "98") else "refused"
        frames[verdict] += 1
        n_stmt += 1
        secs_all += int(secs)
        for k, n in (("site stores", s), ("accesses", a), ("variant fields past the tag", v), ("tag reads", t)):
            allk[k] += int(n)
            if verdict == "accepted":
                kinds[k] += int(n)
        if verdict == "refused":
            refused.append((label, pos, func))
        out.append((label, pos, func, s, a, v, t, verdict, secs))
    with open(out_path, "w", encoding="utf-8") as f:
        for r in out:
            f.write("\t".join(r) + "\n")
    miss = sum(1 for _ in open(f"{goals}/miss.tsv", encoding="utf-8"))
    nf = sum(frames.values())
    print(f"== field rule: {nf} frame(s) with a located field event; {miss} event(s) the cutter could not state")
    for v in ("accepted", "refused", "out of time", "not asked"):
        print(f"   {v:<12} {frames[v]:>8}  {100.0 * frames[v] / nf if nf else 0:.2f}%")
    tot_acc, tot_all = sum(kinds.values()), sum(allk.values())
    print(f"   located instructions in accepted frames: {tot_acc} of {tot_all}")
    for k in ("site stores", "accesses", "variant fields past the tag", "tag reads"):
        print(f"      {k:<28} {kinds[k]:>8} of {allk[k]}")
    print("      (a variant field past the tag is inside its layout by this rule; that it runs only under its tag test is not judged here)")
    print(f"   the kernel's work: {n_stmt} statement(s), {secs_all} s in all")
    for label, pos, func in refused[:60]:
        print(f"   refused: {label} frame {pos} fn {func}")


if __name__ == "__main__":
    main()
