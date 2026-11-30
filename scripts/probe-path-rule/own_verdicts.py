#!/usr/bin/env python3
"""Totals of own_goals.py's questions: the calls of the two ownership rules for which the kernel
checked `call_handed Wasm.wasm <function> <call> <holder>` (proofs/GuardOwnAdequate.v: in every
run of that function of the module, the call is handed the holder's value).

  own_verdicts.py <adq dir> [--timeout-code N]

Reads <adq dir>/own.tsv (label, function, `<call>@<start>` or the call byte, release | acquire,
named | unnamed, holder, the controls written) and per function <adq dir>/<label>/O_<function>.rc
(`<exit code> <seconds>`) and O_<function>.adq (the `OWN ...` lines the kernel's proof printed).
A call counts as `run` only when its file compiled (every line it printed stands on a proof its
`Qed` checked again), the function's line says `module` (the tree asked about is the kernel's
reading of the module's own bytes), and the call's own line says `run`.

The controls are counted beside: each is a question the check should NOT pass (another local of
the function, the same holder at another call, the body with one byte changed). `refused`: the
kernel computed that the check fails. `ACCEPTED`: it passes, and the script's reading of what
the call is handed and the kernel's differ; such a line is listed.
"""
import collections
import os
import sys

KINDS = (("local", "another local of the function"), ("call", "the same holder at another call"),
         ("body", "one byte of the body changed"),
         ("start", "a moved credit's path taken from the next instruction"))


def main():
    adq = sys.argv[1]
    timeout_code = "124"
    if "--timeout-code" in sys.argv:
        timeout_code = sys.argv[sys.argv.index("--timeout-code") + 1]
    rows = [l.rstrip("\n").split("\t") for l in open(f"{adq}/own.tsv", encoding="utf-8") if l.strip()]
    state, said, saidm, ctl, secs = {}, {}, {}, {}, []
    frames = {}
    for label, func in sorted({(r[0], r[1]) for r in rows if r[4] in ("named", "moved", "frame")}):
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
        module = False
        if os.path.exists(base + ".adq"):
            for line in open(base + ".adq", encoding="utf-8"):
                t = line.split()
                if t[:2] != ["OWN", func]:
                    continue
                if len(t) == 3:
                    module = module or t[2] == "module"
                elif len(t) == 4 and t[2] in ("frame-release", "frame-acquire", "refusal-release", "refusal-acquire"):
                    frames[(label, func, t[2])] = t[3]
                elif len(t) == 4 and t[3] in ("run", "no"):
                    said[(label, func, t[2])] = t[3]
                elif len(t) == 4 and t[3] in ("moved-run", "moved-no"):
                    saidm[(label, func, t[2])] = t[3][6:]
                elif len(t) == 4 and t[3].startswith("ctl-"):
                    _, kind, how = t[3].split("-")
                    ctl[(label, func, t[2], kind)] = how
        state[(label, func)] = "ok" if module else "not the module's tree"
    order = ("run", "not shown on the tree", "not the module's tree", "out of time", "no answer")
    accepted = []
    for rule in ("release", "acquire"):
        mine = [r for r in rows if r[3] == rule]
        if not mine:
            continue
        c = collections.Counter()
        cc = {k: collections.Counter() for k, _ in KINDS}
        by_holder = collections.defaultdict(collections.Counter)
        unnamed = moved = 0
        mc = collections.Counter()
        for r in mine:
            label, func, key, _rule, kind, holder = r[:6]
            wrote = r[6].split(",") if len(r) > 6 and r[6] != "-" else []
            if kind == "moved":
                # a moved credit: `call_moved` (what the local held where the record's stretch
                # starts), counted apart from the holders
                moved += 1
                st = state.get((label, func), "no answer")
                v = saidm.get((label, func, key), "no answer") if st == "ok" else st
                mc[{"run": "run", "no": "not shown on the tree"}.get(v, v)] += 1
                for k in wrote:
                    how = ctl.get((label, func, key, k), "no answer") if st == "ok" else "no answer"
                    cc[k][how] += 1
                    if how == "accepted":
                        accepted.append((rule, label, func, key, holder, k))
                continue
            if kind != "named":
                unnamed += kind == "unnamed"
                continue
            st = state[(label, func)]
            v = said.get((label, func, key), "no answer") if st == "ok" else st
            v = {"run": "run", "no": "not shown on the tree"}.get(v, v)
            c[v] += 1
            by_holder[holder.split()[0]][v] += 1
            for k in wrote:
                how = ctl.get((label, func, key, k), "no answer") if st == "ok" else "no answer"
                cc[k][how] += 1
                if how == "accepted":
                    accepted.append((rule, label, func, key, holder, k))
        named = sum(c.values())
        what = ("release calls with a certificate (frames with every call certified)" if rule == "release"
                else "acquires with a holder and a call")
        print(f"== {what}: {len(mine)}"
              + (f"; {unnamed} of an event that names nothing (no holder to ask); {moved} of a moved credit "
                 f"(asked what the local held where the record's stretch starts: "
                 + "; ".join(f"{k} {mc[k]}" for k in order) + ")"
                 if rule == "release" else "")
              + f"; {named} with a holder, asked on the tree of the module's function: "
              + "; ".join(f"{k} {c[k]}" for k in order)
              + (f" (run: {100.0 * c['run'] / named:.1f}%)" if named else ""))
        for h, name in (("RLocal", "what a local holds"), ("RWord", "a payload word of the block a local holds"),
                        ("RGlobal", "what a global holds")):
            hc = by_holder[h]
            if sum(hc.values()):
                print(f"   the holder is {name}: " + "; ".join(f"{k} {hc[k]}" for k in order))
        for k, name in KINDS:
            n = sum(cc[k].values())
            print(f"   the control, {name}: written for {n} call(s): refused {cc[k]['refused']}; "
                  f"ACCEPTED {cc[k]['accepted']}; no answer {cc[k]['no answer']}")
    # The frame as a whole, on the tree of the module's own bytes (GuardReleaseTreeClosed.v's
    # `tree_accepts`, `tree_accepts_acquires`): the rule that reads the tree alone accepts every
    # call's certificate at once, and the events (the calls) two of them share.
    for rule, key, what in (("release-frame", "frame-release", "release frames with every call given a certificate"),
                            ("acquire-frame", "frame-acquire",
                             "acquire frames with every acquire given a certificate of the one-window kind")):
        mine = [r for r in rows if r[3] == rule]
        if not mine:
            continue
        c = collections.Counter()
        # the same by CALL: a frame holds as many calls as it has rows of the rule's own kind
        kind = "release" if rule == "release-frame" else "acquire"
        ncalls = collections.Counter((r[0], r[1]) for r in rows if r[3] == kind)
        calls = collections.Counter()
        for r in mine:
            st = state.get((r[0], r[1]), "no answer")
            v = frames.get((r[0], r[1], key), "no answer") if st == "ok" else st
            ans = {"tree-accepts": "accepted", "tree-no": "not accepted"}.get(v, v)
            c[ans] += 1
            calls[ans] += ncalls[(r[0], r[1])]
        print(f"== {what}: {len(mine)}, asked whole of the rule that reads the tree of the module's function alone: "
              + "; ".join(f"{k} {c[k]}" for k in ("accepted", "not accepted", "not the module's tree", "out of time", "no answer"))
              + f" (accepted: {100.0 * c['accepted'] / len(mine):.1f}%)")
        other = sum(calls.values()) - calls["accepted"] - calls["not accepted"] - calls["out of time"]
        print(f"   the {kind} calls those frames hold ({sum(calls.values())}): in a frame accepted {calls['accepted']}; "
              f"not accepted {calls['not accepted']}; out of time {calls['out of time']}; no answer {other}")
    # A frame the cutter could not certify, with the refusal it proposed: no certificates at all
    # make the tree's rule accept it (`tree_refuses`, `tree_refuses_acquires`), on the tree of the
    # module's own bytes. In a healthy module such a refusal is the rule's own shortfall; in a
    # module with a defect put back it is the rule telling the defect.
    for rule, key, what in (("release-refusal", "refusal-release", "release frames with a call given no event and a refusal proposed"),
                            ("acquire-refusal", "refusal-acquire", "acquire frames with an acquire not placed and a refusal proposed")):
        mine = [r for r in rows if r[3] == rule]
        if not mine:
            continue
        c = collections.Counter()
        for r in mine:
            st = state.get((r[0], r[1]), "no answer")
            v = frames.get((r[0], r[1], key), "no answer") if st == "ok" else st
            c[{"tree-refuses": "refused", "tree-no": "not refused"}.get(v, v)] += 1
            print(f"   REFUSAL {rule} {r[0]} function {r[1]}: "
                  + {"tree-refuses": "no certificates make the tree's rule accept it", "tree-no": "not refused on the tree"}.get(v, v))
        print(f"== {what}: {len(mine)}, asked of the rule that reads the tree of the module's function alone: "
              + "; ".join(f"{k} {c[k]}" for k in ("refused", "not refused", "not the module's tree", "out of time", "no answer")))
    fc = collections.Counter(state.values())
    print(f"   functions asked: {len(state)}: "
          + "; ".join(f"{k} {fc[k]}" for k in ("ok", "not the module's tree", "out of time", "no answer"))
          + (f"; slowest file {max(secs)} s, {sum(secs)} s in all" if secs else ""))
    if accepted:
        print(f"== controls the kernel's check PASSED ({len(accepted)}), first 40 (rule, label, function, call@start, holder, control):")
        for a in accepted[:40]:
            print("   " + " ".join(a))


if __name__ == "__main__":
    main()
