#!/usr/bin/env python3
"""Propose, per load and store whose address is a constant, a window that shows it (untrusted:
it only proposes and reads the module; proofs/GuardStatic.v's `statics_ok` is evaluated by the
kernel on what this prints).

  cut_static.py <module.wasm> <anchors>

The heap starts at the initial value of the global the allocator's body sets (the anchor
file's `alloc` line names the allocator; a body that sets no global or several is not read).
Every function of the module is read, recorded or not. For each load and store, the longest run
of bytes before it that GuardPath's `pdec` reads is run as `prun` runs it; the access is listed
when its address is a constant (through additions of constants).

Prints

  HEAP <allocator> <the frontier global> <its initial value>
  STATIC <position> <function> <accesses listed> | <start byte>:<access byte>:<instruction> ... | <body bytes>

and nothing for a module with no allocator.
"""
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import wasm_read as W
import cut_paths as CP


def global_inits(b):
    """Index -> initial value of every defined global with a constant integer initialiser."""
    out, i = {}, 8
    while i < len(b):
        sid = b[i]
        size, p = W.uleb(b, i + 1)
        if sid == 6:
            n, q = W.uleb(b, p)
            for g in range(n):
                q += 2
                op = b[q]
                if op in (0x41, 0x42):
                    v, q = W.sleb(b, q + 1)
                    out[g] = v & 0xFFFFFFFF if op == 0x41 else v
                elif op == 0x43:
                    q += 5
                elif op == 0x44:
                    q += 9
                elif op == 0x23:
                    _, q = W.uleb(b, q + 1)
                else:
                    return out
                q += 1
        i = p + size
    return out


def const_of(t):
    if t[0] == "K":
        return t[1] & 0xFFFFFFFF
    if t[0] == "B" and t[1] == 0x6A:
        a, b = const_of(t[2]), const_of(t[3])
        if a is not None and b is not None:
            return (a + b) & 0xFFFFFFFF
    return None


def main():
    m = W.Module(sys.argv[1])
    alloc = None
    for l in open(sys.argv[2], encoding="utf-8"):
        t = l.split()
        if t and t[0] == "alloc" and len(t) > 1 and t[1].isdigit():
            alloc = int(t[1])
    if alloc is None or not 0 <= alloc - m.nimp < len(m.bodies):
        return
    sets = sorted({x.imm for x in W.instructions(m, alloc - m.nimp) if x.op == 0x24})
    inits = global_inits(m.bytes)
    if len(sets) != 1 or (sets[0] - m.globals_imported) not in inits:
        sys.exit(f"the allocator sets global(s) {sets}: no single frontier with a constant initial value")
    heap = inits[sets[0] - m.globals_imported]
    print(f"HEAP {alloc} {sets[0]} {heap}")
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
            need = 2 if W.is_store(x.op) else 1
            # a window may start outside a loop the access stands in: `statics_ok` gives the
            # kernel the bytes after the access too, to find where that loop ends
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
            # most addresses are no constant: the longest window says so in one run
            try:
                whole = CP.Run(ins, sh, best, j, alloc)
            except IndexError:
                continue
            if len(whole.stk) < need or const_of(whole.stk[-need]) is None:
                continue
            # the shortest window that still shows the constant keeps the statement small:
            # the address expression's own instructions end the search from the access back
            pick = None
            for first, _, _ in us:
                if first < best:
                    break
                try:
                    run = CP.Run(ins, sh, first, j, alloc)
                except IndexError:
                    continue
                if len(run.stk) >= need and const_of(run.stk[-need]) is not None:
                    pick = first
                    break
            if pick is not None:
                certs.append(f"{ins[pick].at - base}:{x.at - base}:{j}")
        if certs:
            body = m.bytes[base:ins[-1].end]
            print(f"STATIC {k} {k + m.nimp} {len(certs)} | {' '.join(certs)} | {' '.join(str(b) for b in body)}")


if __name__ == "__main__":
    main()
