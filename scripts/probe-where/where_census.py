#!/usr/bin/env python3
"""where_census.py <tools dir> <module.wasm> <anchors> <proved dump>

A reading aid (untrusted, drafting): the loads and stores of one module by the kind of function
they sit in, and for each kind how many the path cutter files as a header word.

  proven routine   one of the functions the kept `--proved-bytes` dump names (`SHIPPED <name>
                   <function index> ...`): the bodies proofs/check-shipped-routines.sh has the
                   kernel decode to the proven trees
  rc routine       another function of the anchor file's `rcfns` / `rchelpers` lines
  recorded frame   a function the `rc` line has a record for (split: linked stdlib by the
                   `selfhost` line, or not)
  no record        any other function
Prints one JSON object of counters."""
import collections
import json
import sys

sys.path.insert(0, sys.argv[1])
import wasm_read as W
import cut_paths as CP


def main():
    m = W.Module(sys.argv[2])
    # `rcfns` holds FUNCTION INDICES (the rc_inc routine, then every release routine);
    # `rchelpers` holds POSITIONS among the defined functions (the signed helpers), as the
    # `rc` and `selfhost` lines do (crates/almide-anchor-check/src/anchors.rs).
    alloc, frames, selfhost, rcfn, helpers = None, set(), set(), set(), set()
    for line in open(sys.argv[3], encoding="utf-8"):
        t = line.rstrip("\n").split(" ")
        if t[0] == "alloc" and len(t) > 1 and t[1].isdigit():
            alloc = int(t[1])
        elif t[0] == "rc":
            for part in line.rstrip("\n").split(" ", 1)[1].split(";") if " " in line.rstrip("\n") else []:
                if "|" in part:
                    frames.add(int(part.split("|", 1)[0]))
        elif t[0] == "selfhost":
            for part in t[1:]:
                p = part.split(":", 2)
                if p[0].isdigit():
                    selfhost.add(int(p[0]))
        elif t[0] == "rcfns":
            rcfn |= {int(x) for x in t[1:] if x.isdigit()}
        elif t[0] == "rchelpers":
            helpers |= {int(p.split(":")[0]) for p in t[1:] if p.split(":")[0].isdigit()}
    proven = {}
    for line in open(sys.argv[4], encoding="utf-8"):
        t = line.split()
        if t and t[0] == "SHIPPED":
            proven[int(t[2])] = t[1]
    cp_alloc = CP.NONE if alloc is None else alloc
    c = collections.Counter()
    cls_of = {}
    for k in range(len(m.bodies)):
        f = k + m.nimp
        try:
            ins = W.instructions(m, k)
        except W.Unread:
            c["unread function"] += 1
            continue
        if f in proven:
            cls = "proven routine " + proven[f]
        elif f in rcfn:
            cls = "release routine (rcfns, not one of the proven four)"
        elif k in helpers:
            cls = "signed helper (rchelpers)" + ("" if k in frames else ", no record")
        elif k in frames:
            cls = "recorded frame, linked stdlib" if k in selfhost else "recorded frame, other"
        else:
            cls = "no record, linked stdlib" if k in selfhost else "no record, other"
        sh = None
        n = h = 0
        for j, x in enumerate(ins):
            kind, operands = CP.kind_of(x)
            if kind not in ("load", "store"):
                continue
            n += 1
            if x.imm >= 12:
                continue
            if sh is None:
                sh = CP.Shape(ins)
            us = CP.units(ins, sh, j, cp_alloc, 400)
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
                continue
            run = CP.Run(ins, sh, best, j, cp_alloc)
            addr = run.stk[-1] if kind == "load" else run.stk[-2]
            if len(CP.addends(addr)) == 1:
                h += 1
        c["fn | " + cls] += 1
        c["acc | " + cls] += n
        c["hdr | " + cls] += h
        cls_of[k] = cls
    # The kept dumps of develop's three gates beside the module (`WINDOW|FRESH|LOOP <position>
    # ...`, one proposal a line): which kind of function each proposal sits in.
    base = sys.argv[2][:-5] if sys.argv[2].endswith(".wasm") else sys.argv[2]
    for ext, word in ((".windows", "WINDOW"), (".fresh", "FRESH"), (".loops", "LOOP")):
        try:
            f = open(base + ext, encoding="utf-8")
        except OSError:
            continue
        for line in f:
            t = line.split()
            if len(t) > 1 and t[0] == word and t[1].isdigit():
                c[f"gate {word.lower()} | " + cls_of.get(int(t[1]), "?")] += 1
    print(json.dumps(c))


if __name__ == "__main__":
    main()
