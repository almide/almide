#!/usr/bin/env python3
"""Propose, per counted global, the functions that may rebind it, and list the functions the
view rule has something to judge in (untrusted: proofs/GuardView.v's `rebinders_closed` and
`views_ok` are evaluated by the kernel on what this prints).

  cut_views.py <module.wasm> <anchors>

A counted global is one the anchor file's `rc` line names as a holder (`0xC0000000 | global`).
A function may rebind global g when its body holds `global.set g`, or calls a function that
may, or holds an indirect call while an element segment holds a function that may.

Prints

  MODULE <allocator> <defined functions> <imports>
  FN <function> | <body bytes>                        every defined function
  GLOBAL <g> <1 when an indirect call may rebind it, else 0> | <the functions that may> | <the functions the element segments hold>
  VIEW <position> <function> <g> <calls that may rebind g>     every function with such a call

and nothing but the MODULE line for a module with no counted global.
"""
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import wasm_read as W

GLOBAL_HOLDER = 0xC0000000
NONE = 4294967295


def read_anchors(path):
    alloc, counted = None, set()
    for line in open(path, encoding="utf-8"):
        t = line.rstrip("\n").split(" ", 1)
        rest = t[1] if len(t) > 1 else ""
        if t[0] == "alloc" and rest.split() and rest.split()[0].isdigit():
            alloc = int(rest.split()[0])
        elif t[0] == "rc" and rest:
            for part in rest.split(";"):
                if "|" not in part:
                    continue
                for ev in part.split("|", 1)[1].split():
                    ev = ev.lstrip("(|")
                    if len(ev) > 1 and ev[0].isalpha():
                        name = ev[1:].split("@")[0]
                        if name.isdigit() and int(name) & GLOBAL_HOLDER == GLOBAL_HOLDER:
                            counted.add(int(name) & 0x3FFFFFFF)
    return alloc, counted


def rebinders(m):
    """(w, table, bodies): per defined function the globals it may assign (itself, through a
    call, or through an indirect call while an element segment holds a function that may);
    the functions the element segments hold; per function its position and instructions."""
    own, callees, indirect, bodies = {}, {}, set(), {}
    for k in range(len(m.bodies)):
        f = k + m.nimp
        own[f], callees[f] = set(), set()
        ins = W.instructions(m, k)
        bodies[f] = (k, ins)
        for x in ins:
            if x.op == 0x24:
                own[f].add(x.imm)
            elif x.op in (0x10, 0x12):
                callees[f].add(x.imm)
            elif x.op in (0x11, 0x13):
                indirect.add(f)
    if m.table_funcs is None:
        sys.exit("an element segment this reader does not read")
    table = sorted(t for t in m.table_funcs if t in own)
    w = {f: set(s) for f, s in own.items()}
    changed = True
    while changed:
        changed = False
        for f in w:
            for c in list(callees[f]) + (table if f in indirect else []):
                add = w.get(c, set()) - w[f]
                if add:
                    w[f] |= add
                    changed = True
    return w, table, bodies


def main():
    m = W.Module(sys.argv[1])
    alloc, counted = read_anchors(sys.argv[2])
    print(f"MODULE {NONE if alloc is None else alloc} {len(m.bodies)} {m.nimp}")
    if not counted:
        return
    w, table, bodies = rebinders(m)
    for f in sorted(bodies):
        k, ins = bodies[f]
        print(f"FN {f} | {' '.join(str(b) for b in m.bytes[ins[0].at:ins[-1].end])}")
    for g in sorted(counted):
        reb = sorted(f for f in w if g in w[f])
        ind = any(t in reb for t in table)
        print(f"GLOBAL {g} {1 if ind else 0} | {' '.join(str(f) for f in reb) or '-'} | {' '.join(str(t) for t in table) or '-'}")
        rs = set(reb)
        for f in sorted(bodies):
            k, ins = bodies[f]
            points = sum(1 for x in ins if (x.op in (0x10, 0x12) and x.imm in rs) or (x.op in (0x11, 0x13) and ind))
            if points:
                print(f"VIEW {k} {f} {g} {points}")


if __name__ == "__main__":
    main()
