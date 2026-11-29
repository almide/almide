#!/usr/bin/env python3
"""Read what the kernel printed about whole functions (proofs/GuardWrites.v).

  whole_verdicts.py <adq dir> <whole-out.tsv> [--timeout-code N]

<adq dir> holds adequacy_goals.py's whole.tsv (label, function, how many writing instructions,
`asked` | `asked-held` | `no-writes` | `no-statement`, the file) and writes.tsv (label,
function, instruction, the ways asked), and per module <label>/<file>.rc (`<exit code>
<seconds>`), <label>/<file>.adq (the `WHOLE ...` and `WRITE ...` lines) and <label>/Mod.mod.

A function is

  kept            the kernel proved `keeps_others` of it: every writing instruction its tree
                  has is named (`covered`) and each has its statement about every run
                  (`judged`), so `writes_kept` says the function changes no byte outside the
                  blocks its own calls of the allocator returned and at or above the heap's
                  start, but through the calls it makes
  kept-held       the kernel proved `keeps_but_held` of it: the same, with some of its writes
                  shown to lie in the twelve bytes at what a named local holds
                  (`writes_kept_held`): it changes, besides, only such header bytes
  a write not judged
                  its writes are all named, one of them did not get its statement
  not covered     the tree has a writing instruction the list does not name as what it is
  not asked       a write of it has no statement of the three kinds to ask (it writes through
                  a pointer it was handed, or the cutter named no block): outside the class
  not the module's bytes, out of time, out of memory, no answer
                  as for a path (adequacy_verdicts.py)

Writes one line per function (label, function, writing instructions, verdict) and prints the
totals: functions with no writing instruction apart from those with some.
"""
import collections
import os
import sys

BAD = ("not the module's bytes", "out of time", "out of memory", "no answer")


def main():
    adq, out_path = sys.argv[1:3]
    rest = sys.argv[3:]
    timeout_code = "124"
    if "--timeout-code" in rest:
        timeout_code = rest[rest.index("--timeout-code") + 1]
    if not os.path.exists(f"{adq}/whole.tsv"):
        print("== whole functions: none asked (no whole.tsv)")
        return
    wholes = [tuple(l.rstrip("\n").split("\t")) for l in open(f"{adq}/whole.tsv", encoding="utf-8") if l.strip()]
    ways = {}
    if os.path.exists(f"{adq}/writes.tsv"):
        for l in open(f"{adq}/writes.tsv", encoding="utf-8"):
            t = l.rstrip("\n").split("\t")
            if len(t) == 4:
                ways[(t[0], t[1], t[2])] = t[3]
    mods = {}

    def mod(label):
        if label not in mods:
            said = set()
            path = f"{adq}/{label}/Mod.mod"
            if os.path.exists(path):
                for line in open(path, encoding="utf-8"):
                    t = line.split()
                    if t[:1] == ["MOD"]:
                        said.add(tuple(t[1:]))
            mods[label] = said
        return mods[label]

    rows, wstate, secs = [], {}, []
    for label, func, nw, status, name in wholes:
        if status == "no-statement":
            rows.append((label, func, nw, "not asked"))
            continue
        base = f"{adq}/{label}/{name}"
        if not os.path.exists(base + ".rc"):
            rows.append((label, func, nw, "no answer"))
            continue
        rc, sec = open(base + ".rc", encoding="utf-8").read().split()
        if status in ("asked", "asked-held"):
            secs.append(int(sec))
        if rc == timeout_code:
            rows.append((label, func, nw, "out of time"))
            continue
        if rc == "96":
            rows.append((label, func, nw, "out of memory"))
            continue
        if rc != "0":
            rows.append((label, func, nw, "no answer"))
            continue
        said = None
        if os.path.exists(base + ".adq"):
            for line in open(base + ".adq", encoding="utf-8"):
                t = line.split()
                if len(t) == 3 and t[0] == "WHOLE" and t[1] == func:
                    said = t[2]
                elif len(t) == 4 and t[0] == "WRITE" and t[1] == func:
                    wstate[(label, func, t[2])] = t[3]
        if not (("sections",) in mod(label) and (func, "body") in mod(label)):
            v = "not the module's bytes"
        elif said in ("kept", "kept-held"):
            v = said
        elif said == "covered":
            v = "a write not judged"
        elif said in ("not-covered", "not-apart"):
            v = "not covered"
        else:
            v = "no answer"
        rows.append((label, func, nw, v))
    with open(out_path, "w", encoding="utf-8") as f:
        for r in rows:
            f.write("\t".join(r) + "\n")
    status_of = {(l, fn): st for l, fn, _nw, st, _name in wholes}
    some = [r for r in rows if status_of[(r[0], r[1])] != "no-writes"]
    none = [r for r in rows if status_of[(r[0], r[1])] == "no-writes"]
    order = ("kept", "kept-held", "a write not judged", "not covered", "not asked") + BAD
    sc = collections.Counter(r[3] for r in some)
    nc = collections.Counter(r[3] for r in none)
    both = sc["kept"] + sc["kept-held"]
    print(f"== whole functions with a writing instruction: {len(some)}: " + "; ".join(f"{k} {sc[k]}" for k in order)
          + (f" (kept: {100.0 * sc['kept'] / len(some):.1f}%; kept or kept-held: {100.0 * both / len(some):.1f}%)"
             if some else "")
          + (f"; slowest file {max(secs)} s, {sum(secs)} s in all" if secs else ""))
    # Of the functions asked, apart by which statement was asked of them.
    for st, name in (("asked", "no write of theirs named with a local (`keeps_others` asked)"),
                     ("asked-held", "a write of theirs named with a local (`keeps_but_held` asked)")):
        c = collections.Counter(r[3] for r in some if status_of[(r[0], r[1])] == st)
        print(f"   {name}: {sum(c.values())}: " + "; ".join(f"{k} {c[k]}" for k in order if c[k]))
    print(f"== whole functions with no writing instruction (asked in their first file): {len(none)}: "
          + "; ".join(f"{k} {nc[k]}" for k in ("kept", "not covered") + BAD))
    # The writes of the functions asked in a file of their own, by how each got its statement.
    asked = {(l, fn) for l, fn, _nw, st, _name in wholes if st in ("asked", "asked-held")}
    kept = {(r[0], r[1]) for r in rows if r[3] in ("kept", "kept-held")}
    wc, wk = collections.Counter(), collections.Counter()
    for (label, func, instr), _w in ways.items():
        if (label, func) in asked:
            how = wstate.get((label, func, instr), "no answer")
            wc[how] += 1
            if (label, func) in kept:
                wk[how] += 1
    kinds = ("path", "header", "static", "held", "no", "no answer")
    print(f"== their writes: {sum(wc.values())} asked: " + "; ".join(f"{k} {wc[k]}" for k in kinds)
          + f"; in the functions kept or kept-held: {sum(wk.values())} ("
          + ", ".join(f"{k} {wk[k]}" for k in kinds[:4]) + ")")
    # The writes of the functions not asked, by what could be asked of them.
    na = collections.Counter()
    for (label, func, instr), w in ways.items():
        if status_of.get((label, func)) == "no-statement":
            na["none" if w == "none" else "some"] += 1
    print(f"== writes of the functions not asked: {sum(na.values())}: with a statement to ask {na['some']}, "
          f"with none {na['none']}")


if __name__ == "__main__":
    main()
