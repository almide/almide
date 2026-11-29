#!/usr/bin/env python3
"""Totals of own_goals.py's questions: the calls of the two ownership rules whose holder the
kernel showed on the function's tree (proofs/GuardOwnAdequate.v's `rtree_ok`; by
`release_adequate` the call is then handed the holder's value in every run of the function).

  own_verdicts.py <adq dir> [--timeout-code N]

Reads <adq dir>/own.tsv (label, function, `<call>@<start>` or the call byte, release | acquire,
named | unnamed, holder) and per function <adq dir>/<label>/O_<function>.rc (`<exit code>
<seconds>`) and O_<function>.adq (the `OWN ...` lines the kernel's proof printed). A call
counts as `run` only when its file compiled (every line it printed stands on a proof its `Qed`
checked again), the body is read as a tree, no two instructions start at one byte, and the
call's own line says `run`. The control (the same question with a holder the call is not
handed) is counted beside it: `refused` is the kernel computing that `rtree_ok` is false.
"""
import collections
import os
import sys


def main():
    adq = sys.argv[1]
    timeout_code = "124"
    if "--timeout-code" in sys.argv:
        timeout_code = sys.argv[sys.argv.index("--timeout-code") + 1]
    rows = [l.rstrip("\n").split("\t") for l in open(f"{adq}/own.tsv", encoding="utf-8") if l.strip()]
    state, said, ctl, secs = {}, {}, {}, []
    for label, func in sorted({(r[0], r[1]) for r in rows if r[4] == "named"}):
        base = f"{adq}/{label}/O_{func}"
        if not os.path.exists(base + ".rc"):
            state[(label, func)] = "no answer"
            continue
        rc, sec = open(base + ".rc", encoding="utf-8").read().split()
        secs.append(int(sec))
        if rc == timeout_code:
            state[(label, func)] = "out of time"
            continue
        if rc != "0":
            state[(label, func)] = "no answer"
            continue
        read = apart = False
        if os.path.exists(base + ".adq"):
            for line in open(base + ".adq", encoding="utf-8"):
                t = line.split()
                if t[:2] != ["OWN", func]:
                    continue
                if len(t) == 3:
                    read = read or t[2] == "read"
                    apart = apart or t[2] == "apart"
                elif len(t) == 4 and t[3] in ("run", "no"):
                    said[(label, func, t[2])] = t[3]
                elif len(t) == 4 and t[3] in ("ctl-refused", "ctl-accepted"):
                    ctl[(label, func, t[2])] = t[3]
        state[(label, func)] = "ok" if read and apart else "not a tree"
    order = ("run", "not shown on the tree", "not a tree", "out of time", "no answer")
    for rule in ("release", "acquire"):
        mine = [r for r in rows if r[3] == rule]
        if not mine:
            continue
        c, cc = collections.Counter(), collections.Counter()
        by_holder = collections.defaultdict(collections.Counter)
        unnamed = 0
        for label, func, key, _rule, kind, holder in mine:
            if kind != "named":
                unnamed += 1
                continue
            st = state[(label, func)]
            v = said.get((label, func, key), "no answer") if st == "ok" else st
            v = {"run": "run", "no": "not shown on the tree"}.get(v, v)
            c[v] += 1
            by_holder[holder.split()[0]][v] += 1
            if st == "ok":
                cc[{"ctl-refused": "refused", "ctl-accepted": "ACCEPTED"}.get(ctl.get((label, func, key)), "no answer")] += 1
        named = sum(c.values())
        what = ("release calls with a certificate (frames with every call certified)" if rule == "release"
                else "acquires with a holder and a call")
        print(f"== {what}: {len(mine)}"
              + (f"; {unnamed} of an event that names nothing (no holder to ask)" if rule == "release" else "")
              + f"; {named} with a holder, asked on the function's tree: " + "; ".join(f"{k} {c[k]}" for k in order)
              + (f" (run: {100.0 * c['run'] / named:.1f}%)" if named else ""))
        for h, name in (("RLocal", "what a local holds"), ("RWord", "a payload word of the block a local holds"),
                        ("RGlobal", "what a global holds")):
            hc = by_holder[h]
            if sum(hc.values()):
                print(f"   the holder is {name}: " + "; ".join(f"{k} {hc[k]}" for k in order))
        print(f"   the control (a holder the call is not handed): refused {cc['refused']}; ACCEPTED {cc['ACCEPTED']}; "
              f"no answer {cc['no answer']}")
    fc = collections.Counter(state.values())
    print(f"   functions asked: {len(state)}: " + "; ".join(f"{k} {fc[k]}" for k in ("ok", "not a tree", "out of time", "no answer"))
          + (f"; slowest file {max(secs)} s, {sum(secs)} s in all" if secs else ""))


if __name__ == "__main__":
    main()
