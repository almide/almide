#!/usr/bin/env python3
"""Propose, per load and store of a block's header word, what its address is (untrusted: it only
proposes and reads the module; proofs/GuardHeader.v's `headers_ok` is evaluated by the kernel on
what this prints).

  cut_headers.py <module.wasm> <anchors>

Every function of the module is read, recorded or not. For each load and store whose own offset
and width keep it in a block's first twelve bytes, the longest run of bytes before it that
GuardPath's `pdec` reads is run as `prun` runs it; the access is listed when its address is,
with nothing added, the value a local holds there (`L<local>`), the low 32 bits of the 64-bit
value a local holds there (`W<local>`), or what an allocation of the path returned (`F<k>`).

Prints

  HEADER <position> <function> <allocator> <accesses listed> | <base>:<start byte>:<access byte>:<instruction> ... | <body bytes>
"""
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import wasm_read as W
import cut_paths as CP

WIDTH = {0x28: 4, 0x29: 8, 0x2A: 4, 0x2B: 8, 0x2C: 1, 0x2D: 1, 0x2E: 2, 0x2F: 2, 0x30: 1, 0x31: 1, 0x32: 2,
         0x33: 2, 0x34: 4, 0x35: 4, 0x36: 4, 0x37: 8, 0x38: 4, 0x39: 8, 0x3A: 1, 0x3B: 2, 0x3C: 1, 0x3D: 2, 0x3E: 4}


def base_of(run, a):
    """The certificate's base for an address term, or None."""
    if a[0] == "A":
        return f"F{a[1]}"
    held = sorted(x for x in run.seen if run.look(x) == a)
    if held:
        return f"L{held[0]}"
    if a[0] == "L" and run.look(a[1]) == a:
        return f"L{a[1]}"
    if a[0] == "U" and a[1] == 0xA7:
        inner = a[2]
        held = sorted(x for x in run.seen if run.look(x) == inner)
        if held:
            return f"W{held[0]}"
        if inner[0] == "L" and run.look(inner[1]) == inner:
            return f"W{inner[1]}"
    return None


def main():
    m = W.Module(sys.argv[1])
    alloc = None
    for l in open(sys.argv[2], encoding="utf-8"):
        t = l.split()
        if t and t[0] == "alloc" and len(t) > 1 and t[1].isdigit():
            alloc = int(t[1])
    alloc = CP.NONE if alloc is None else alloc
    for k in range(len(m.bodies)):
        try:
            ins = W.instructions(m, k)
        except W.Unread:
            continue
        sh = CP.Shape(ins)
        base = ins[0].at
        certs = []
        for j, x in enumerate(ins):
            if not (W.is_load(x.op) or W.is_store(x.op)):
                continue
            wd = WIDTH.get(x.op)
            if wd is None or x.imm + wd > 12:
                continue
            need = 2 if W.is_store(x.op) else 1
            us = CP.units(ins, sh, j, alloc, 200)
            best = None
            for cut in range(len(us), 0, -1):
                depth, ok = 0, True
                for first, eff, nd in reversed(us[:cut]):
                    if depth < nd:
                        ok = False
                        break
                    depth += eff
                if ok and depth >= need:
                    best = us[cut - 1][0]
                    break
            if best is None:
                continue
            try:
                whole = CP.Run(ins, sh, best, j, alloc)
            except IndexError:
                continue
            if len(whole.stk) < need:
                continue
            b = base_of(whole, whole.stk[-need])
            if b is None:
                continue
            # the shortest window that still shows the same base keeps the statement small
            pick = best
            for first, _, _ in us:
                if first < best:
                    break
                try:
                    run = CP.Run(ins, sh, first, j, alloc)
                except IndexError:
                    continue
                if len(run.stk) >= need and base_of(run, run.stk[-need]) == b:
                    pick = first
                    break
            certs.append(f"{b}:{ins[pick].at - base}:{x.at - base}:{j}")
        if certs:
            body = m.bytes[base:ins[-1].end]
            print(f"HEADER {k} {k + m.nimp} {alloc} {len(certs)} | {' '.join(certs)} | {' '.join(str(b) for b in body)}")


if __name__ == "__main__":
    main()
