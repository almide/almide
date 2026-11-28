#!/usr/bin/env python3
"""body_census.py <tools dir> <module.wasm> <anchors> <proved dump>

A reading aid (untrusted, drafting): one line per defined function that has NO ownership record
of its own in the `rc` line (the runtime side of the two-track count):

  <class> <hash> <instructions> <loads+stores> <position>

<hash> is over the instruction sequence with the indices a later pass renumbers hidden: a call's
function index, a global's index, and an i32/i64 constant of 1024 or more (a data address).
Everything else (opcode, local index, memarg, small constant, block type, branch depth) is in.
Two functions with the same hash are the same body up to those three renumberings."""
import hashlib
import sys

sys.path.insert(0, sys.argv[1])
import wasm_read as W
import cut_paths as CP


def main():
    m = W.Module(sys.argv[2])
    frames, selfhost, rcfn, helpers = set(), set(), set(), set()
    for line in open(sys.argv[3], encoding="utf-8"):
        s = line.rstrip("\n")
        t = s.split(" ")
        if t[0] == "rc" and " " in s:
            for part in s.split(" ", 1)[1].split(";"):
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
    for k in range(len(m.bodies)):
        f = k + m.nimp
        if f in proven:
            cls = "proven-" + proven[f]
        elif f in rcfn:
            cls = "release"
        elif k in helpers:
            cls = "helper"
        elif k in frames:
            continue
        else:
            cls = "norecord-stdlib" if k in selfhost else "norecord"
        try:
            ins = W.instructions(m, k)
        except W.Unread:
            print(f"{cls} unread 0 0 {k}")
            continue
        parts = [f"p{m.nparams(k)}"]
        n = 0
        for x in ins:
            imm = getattr(x, "imm", None)
            sub = getattr(x, "sub", None)
            if x.op in (0x10, 0x12):
                imm = "F"
            elif x.op in (0x23, 0x24):
                imm = "G"
            elif x.op in (0x41, 0x42) and isinstance(imm, int) and imm >= 1024:
                imm = "K"
            parts.append(f"{x.op}.{sub}.{imm}")
            if CP.kind_of(x)[0] in ("load", "store"):
                n += 1
        h = hashlib.sha256(" ".join(parts).encode()).hexdigest()[:16]
        print(f"{cls} {h} {len(ins)} {n} {k}")


if __name__ == "__main__":
    main()
