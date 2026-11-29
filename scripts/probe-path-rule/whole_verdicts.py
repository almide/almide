#!/usr/bin/env python3
"""Read what the kernel printed about whole functions (proofs/GuardWrites.v).

  whole_verdicts.py <adq dir> <whole-out.tsv> [--timeout-code N]

<adq dir> holds adequacy_goals.py's whole.tsv (label, function, how many writing instructions,
`asked` | `asked-held` | `no-writes` | `no-statement`, the file) and writes.tsv (label,
function, instruction, the ways asked), and per module <label>/<file>.rc (`<exit code>
<seconds>`), <label>/<file>.adq (the `WHOLE ...` and `WRITE ...` lines) and <label>/Mod.mod.

A function with a writing instruction is

  theorem         <label>/T_<function>.v compiled: ONE closed theorem, `function_keeps_through`
                  (proofs/GuardCalls.v), about this function of this module -- the module
                  has one 32-bit unshared memory, the kernel reads the function's tree from the
                  module's own bytes, and that tree keeps every byte outside the blocks its own
                  calls of the allocator returned and at or above the heap's start, but through
                  the calls it makes. `Print Assumptions` said it rests on no axiom
  theorem-args    the same for `function_keeps_args_through`: besides, the function may write the
                  twelve bytes at an address a named local held WHEN IT WAS ENTERED (every
                  named local is one the tree never assigns)
  theorem-given   the same for `function_keeps_given` (proofs/GuardBlocks.v): besides, the
                  function may write inside the payload of the block at an address a named
                  local held when it was entered, by the length that block's header holds in a
                  memory the run had
  kept-placed     no closed theorem; write by write the kernel proved `keeps_but_placed`: as
                  `kept-held`, with a write into the payload of the block a local it assigns holds
  kept-held       no closed theorem; write by write (K_<function>.v) the kernel proved
                  `keeps_but_held`: some write lies in the twelve bytes at what a named local
                  holds, and the function ASSIGNS that local (a position it moves): this says
                  little, and is not counted with the two above
  kept            (should not occur) write by write `keeps_others`, and no closed theorem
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
THEOREMS = {"kept": "theorem", "kept-args": "theorem-args", "kept-given": "theorem-given"}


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

    rows, wstate, secs, tsecs = [], {}, [], []
    calls = {}
    for label, func, nw, status, name in wholes:
        if status == "no-statement":
            rows.append((label, func, nw, "not asked"))
            continue
        # The closed theorem first: its file compiled, it printed its line, and it rests on
        # no axiom.
        tbase = f"{adq}/{label}/T_{func}"
        if status in ("asked", "asked-held", "asked-given") and os.path.exists(tbase + ".rc"):
            trc, tsec = open(tbase + ".rc", encoding="utf-8").read().split()
            tsecs.append(int(tsec))
            said_t, closed, axioms = None, False, False
            if trc == "0" and os.path.exists(tbase + ".adq"):
                for line in open(tbase + ".adq", encoding="utf-8"):
                    t = line.split()
                    if len(t) == 3 and t[0] == "THM" and t[1] == func:
                        said_t = t[2]
                    elif len(t) == 3 and t[0] == "CALLS" and t[1] == func:
                        calls[(label, func)] = t[2]
                    elif line.startswith("Closed under the global context"):
                        closed = True
                    elif line.startswith("Axioms:"):
                        axioms = True
            if said_t in THEOREMS and closed and not axioms:
                rows.append((label, func, nw, THEOREMS[said_t]))
                continue
        base = f"{adq}/{label}/{name}"
        if not os.path.exists(base + ".rc"):
            rows.append((label, func, nw, "no answer"))
            continue
        rc, sec = open(base + ".rc", encoding="utf-8").read().split()
        if status in ("asked", "asked-held", "asked-given"):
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
        elif said in ("kept", "kept-held", "kept-placed"):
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
    order = ("theorem", "theorem-args", "theorem-given", "kept-held", "kept-placed", "kept", "a write not judged",
             "not covered", "not asked") + BAD
    sc = collections.Counter(r[3] for r in some)
    nc = collections.Counter(r[3] for r in none)
    both = sc["theorem"] + sc["theorem-args"]
    three = both + sc["theorem-given"]
    print(f"== whole functions with a writing instruction: {len(some)}: " + "; ".join(f"{k} {sc[k]}" for k in order)
          + (f" (a closed theorem `function_keeps_through`: {100.0 * sc['theorem'] / len(some):.1f}%; that or "
             f"`function_keeps_args_through`: {100.0 * both / len(some):.1f}%; those or `function_keeps_given`: "
             f"{100.0 * three / len(some):.1f}%; `kept-held` and `kept-placed` are not closed theorems and are not "
             "counted)" if some else "")
          + (f"; closed-theorem files: slowest {max(tsecs)} s, {sum(tsecs)} s in all" if tsecs else "")
          + (f"; write-by-write files: slowest {max(secs)} s, {sum(secs)} s in all" if secs else ""))
    # Of the functions asked, apart by which statement was asked of them.
    for st, name in (("asked", "no write of theirs named with a local (`function_keeps_through` asked)"),
                     ("asked-held", "a write of theirs named with a local (`function_keeps_args_through` asked)"),
                     ("asked-given", "a write of theirs into the payload of the block a local holds "
                                     "(`function_keeps_given` asked)")):
        c = collections.Counter(r[3] for r in some if status_of[(r[0], r[1])] == st)
        print(f"   {name}: {sum(c.values())}: " + "; ".join(f"{k} {c[k]}" for k in order if c[k]))
    # What the functions with a closed theorem call (`calls_only`, the kernel's computation):
    # the theorem's premise about what calls leave in memory is, for `none`, empty; for
    # `allocator`, about the allocator alone; for `others`, about every callee.
    for v in ("theorem", "theorem-args", "theorem-given"):
        c = collections.Counter(calls.get((r[0], r[1]), "not said") for r in some if r[3] == v)
        if sum(c.values()):
            print(f"   {v}: {sum(c.values())}: calls nothing {c['none']}; nothing but the allocator {c['allocator']}; "
                  f"other functions {c['others']}" + (f"; not said {c['not said']}" if c["not said"] else ""))
    print(f"== whole functions with no writing instruction (asked in their first file): {len(none)}: "
          + "; ".join(f"{k} {nc[k]}" for k in ("kept", "not covered") + BAD))
    # The writes of the functions asked in a file of their own, by how each got its statement.
    asked = {(l, fn) for l, fn, _nw, st, _name in wholes if st in ("asked", "asked-held", "asked-given")}
    proved = {(r[0], r[1]) for r in rows if r[3] in THEOREMS.values()}
    wc, wk = collections.Counter(), collections.Counter()
    for (label, func, instr), w in ways.items():
        if (label, func) in proved:
            # Its writes are in the closed theorem; the write-by-write file was not run. What
            # was asked of each (the first way listed is the one a proof takes when it holds).
            wc["in a closed theorem"] += 1
            wk[w] += 1
        elif (label, func) in asked:
            wc[wstate.get((label, func, instr), "no answer")] += 1
    kinds = ("in a closed theorem", "path", "through", "header", "static", "held", "pay", "no", "no answer")
    print(f"== their writes: {sum(wc.values())} asked: " + "; ".join(f"{k} {wc[k]}" for k in kinds)
          + f"; the writes in a closed theorem, by the ways asked of each: "
          + ", ".join(f"{k} {v}" for k, v in sorted(wk.items())))
    # The writes of the functions not asked, by what could be asked of them.
    na = collections.Counter()
    for (label, func, instr), w in ways.items():
        if status_of.get((label, func)) == "no-statement":
            na["none" if w == "none" else "some"] += 1
    print(f"== writes of the functions not asked: {sum(na.values())}: with a statement to ask {na['some']}, "
          f"with none {na['none']}")


if __name__ == "__main__":
    main()
