#!/usr/bin/env python3
"""Every load and store of one module, with the kind of function it sits in (a reader that only
lists: nothing here is a verdict).

  access_list.py <tools dir> <module.wasm> <anchors> <proved dump>

Prints one line per load or store:

  <position> <function index> <instruction> <load|store> <kind of function> <body>

<position> counts the defined functions, <function index> the imports too, <instruction> the
function's instructions from 0. <body> is a hash of the function's declared locals and its
instruction bytes, a call's function index left out (the same routine is linked at another
index in another module): the same body shipped in two modules has the same one. The kind of
function is

  proven:<name>     one of the routines the `--proved-bytes` dump names (`SHIPPED <name>
                    <function index> ...`): the bodies proofs/check-shipped-routines.sh has the
                    kernel decode to the proven trees
  release           another routine of the anchor file's `rcfns` line (function indices)
  helper            a signed helper of the `rchelpers` line (positions)
  recorded          a function the `rc` line has an ownership record for
  recorded-stdlib   the same, linked from the standard library (`selfhost` line)
  norecord          any other function

and, once a function, the locals its instructions assign:

  ASSIGNS <position> <local,local,... | ->
"""
import hashlib
import os
import sys

sys.path.insert(0, sys.argv[1])
import wasm_read as W

LOAD, STORE = range(0x28, 0x36), range(0x36, 0x3F)


def main():
    m = W.Module(sys.argv[2])
    frames, selfhost, rcfn, helpers = set(), set(), set(), set()
    for line in open(sys.argv[3], encoding="utf-8"):
        s = line.rstrip("\n")
        t = s.split(" ")
        if t[0] == "rc" and " " in s:
            for part in s.split(" ", 1)[1].split(";"):
                if "|" in part and part.split("|", 1)[0].strip().isdigit():
                    frames.add(int(part.split("|", 1)[0]))
        elif t[0] == "selfhost":
            selfhost |= {int(p.split(":")[0]) for p in t[1:] if p.split(":")[0].isdigit()}
        elif t[0] == "rcfns":
            rcfn |= {int(x) for x in t[1:] if x.isdigit()}
        elif t[0] == "rchelpers":
            helpers |= {int(p.split(":")[0]) for p in t[1:] if p.split(":")[0].isdigit()}
    proven = {}
    if os.path.exists(sys.argv[4]):
        for line in open(sys.argv[4], encoding="utf-8"):
            t = line.split()
            if len(t) > 2 and t[0] == "SHIPPED" and t[2].isdigit():
                proven[int(t[2])] = t[1]
    for k in range(len(m.bodies)):
        f = k + m.nimp
        if f in proven:
            cls = "proven:" + proven[f]
        elif f in rcfn:
            cls = "release"
        elif k in helpers:
            cls = "helper"
        elif k in frames:
            cls = "recorded-stdlib" if k in selfhost else "recorded"
        else:
            cls = "norecord"
        try:
            ins = W.instructions(m, k)
        except W.Unread as e:
            print(f"UNREAD {k} {e}")
            continue
        h = hashlib.sha256(f"{m.bodies[k][0]}:".encode())
        for x in ins:
            # which index a call names differs from module to module for the same routine
            h.update(bytes([x.op]) if x.op in (0x10, 0x12) else m.bytes[x.at:x.end])
        body = h.hexdigest()[:16]
        # The locals an instruction of the function assigns (`local.set`, `local.tee`): a local
        # not among them holds, at every instruction, what the function was entered with.
        assigned = sorted({x.imm for x in ins if x.op in (0x21, 0x22)})
        print(f"ASSIGNS {k} {','.join(str(a) for a in assigned) or '-'}")
        for j, x in enumerate(ins):
            if x.op in LOAD:
                print(f"{k} {f} {j} load {cls} {body}")
            elif x.op in STORE:
                print(f"{k} {f} {j} store {cls} {body}")


if __name__ == "__main__":
    main()
