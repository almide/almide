#!/usr/bin/env python3
"""header_census.py <tools dir> <module.wasm> <anchors>

A reading aid (untrusted, drafting): for every load and store of one module that the path
cutter files as `h` (a static offset below 12 on an address that is not an i32 sum), say what
the address IS at the access, as the cutter's own symbolic run sees it, and whether the frame's
ownership record names a local that holds it. Prints one JSON object of counters.

  kind      what the address term is: local / fresh (the allocator's result on this path) /
            loaded (a word read from memory) / global / const / merged (a value an if, a block
            or a loop left) / select / computed (arithmetic: NOT a block's base as written)
  tracked   a local holding that very term is named by an event of the frame's `rc` record
  param     the term is a parameter the path has not assigned
"""
import collections
import json
import sys

tools = sys.argv[1]
sys.path.insert(0, tools)
import wasm_read as W
import cut_paths as CP


def read_rc(path):
    alloc, frames = None, {}
    for line in open(path, encoding="utf-8"):
        t = line.rstrip("\n").split(" ", 1)
        rest = t[1] if len(t) > 1 else ""
        if t[0] == "alloc" and rest.split() and rest.split()[0].isdigit():
            alloc = int(rest.split()[0])
        elif t[0] == "rc" and rest:
            for part in rest.split(";"):
                if "|" not in part:
                    continue
                pos, evs = part.split("|", 1)
                named = set()
                for tok in evs.split():
                    if tok[0] in "oadmhr" and len(tok) > 1:
                        name = tok[1:].split("@")[0]
                        if name.isdigit() and int(name) < 0xA0000000:
                            named.add(int(name))
                frames[int(pos)] = named
    return alloc, frames


KIND = {"L": "local", "A": "fresh", "M": "loaded", "G": "global", "K": "const", "J": "merged",
        "H": "merged", "S": "select", "U": "computed", "B": "computed"}


def main():
    m = W.Module(sys.argv[2])
    alloc, frames = read_rc(sys.argv[3])
    alloc = CP.NONE if alloc is None else alloc
    c = collections.Counter()
    for k in range(len(m.bodies)):
        try:
            ins = W.instructions(m, k)
        except W.Unread:
            c["unread function"] += 1
            continue
        sh = CP.Shape(ins)
        npar = m.nparams(k)
        named = frames.get(k)
        for j, x in enumerate(ins):
            kind, operands = CP.kind_of(x)
            if kind not in ("load", "store"):
                continue
            c[f"all {kind}"] += 1
            us = CP.units(ins, sh, j, alloc, 400)
            best = None
            for cut in range(len(us), 0, -1):
                depth, ok = 0, True
                for first, eff, need in reversed(us[:cut]):
                    if depth < need:
                        ok = False
                        break
                    depth += eff
                if ok and depth >= operands:
                    best = us[cut - 1][0]
                    break
            if best is None:
                c[f"nopath {kind}"] += 1
                continue
            run = CP.Run(ins, sh, best, j, alloc)
            addr = run.stk[-1] if kind == "load" else run.stk[-2]
            if not (x.imm < 12 and len(CP.addends(addr)) == 1):
                c[f"not-h {kind}"] += 1
                continue
            what = KIND.get(addr[0], addr[0])
            now = {v: run.look(v) for v in run.seen}
            holders = {v for v, t in now.items() if t == addr}
            if addr[0] == "L":
                holders.add(addr[1])
            tracked = "no-record" if named is None else "tracked" if holders & named else "untracked"
            sub = ""
            if addr[0] == "L":
                sub = " param" if addr[1] < npar else " own-local"
            elif addr[0] == "M":
                inner = addr[4]
                ih = {v for v, t in now.items() if t == inner}
                if inner[0] == "L":
                    ih.add(inner[1])
                through = "a tracked local" if named and ih & named else KIND.get(inner[0], inner[0])
                sub = f" +{addr[3]} of {through}"
            elif addr[0] in ("U", "B"):
                sub = f" op{addr[1]:x}"
            c[f"h {kind} | {what}{sub} | {tracked} | +{x.imm}"] += 1
    print(json.dumps(c))


if __name__ == "__main__":
    main()
