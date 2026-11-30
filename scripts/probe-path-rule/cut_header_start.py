#!/usr/bin/env python3
"""Propose, per load and store of a block's header word addressed through a local the function
ASSIGNS, the never-assigned local whose start value that address is (untrusted: it only proposes
and reads the module; proofs/GuardHeaderTree.v's `headers_start_ok` is evaluated by the kernel
on what this prints).

  cut_header_start.py <module.wasm> <anchors>

cut_headers.py lists a header word addressed by what a local holds AT THE ACCESS. When the
function assigns that local, nothing is said of what it holds. Here a longer window, one that
may pass calls of other functions, is run from the access back: the access is listed when its
address is, with nothing added, what a local held WHERE THE WINDOW STARTS, and no instruction
of the function assigns that local -- it is then, in every run of the function, what the
function was entered with in it.

Not listed: an access cut_headers.py already lists by a local the function never assigns or by
what an allocation of its window of bytes returned (the rule in place says as much of it).

The same longer window may show the address to be WHAT AN ALLOCATION OF THE WINDOW RETURNED,
kept in a local across a call of another function (proofs/GuardHeaderFreshTree.v's
`headers_fresh_tree_ok`): those accesses are listed apart, on `HFRESH` lines.

Prints

  SECS | <type section> | <import section> | <function section>
  HSTART <position> <function> <allocator> <accesses listed> | <local>:<start byte>:<access byte>:<instruction>:<P|L> ... | <body bytes>
  HFRESH <position> <function> <allocator> <accesses listed> | <start byte>:<access byte>:<instruction> ... | <body bytes>

(`P`: the local is one of the function's parameters; `L`: it is not -- the function was entered
with zero in it, and the statement, true, places nothing.)
"""
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import wasm_read as W
import cut_paths as CP
import cut_headers as CH


def longest(ins, sh, j, alloc, need, arity):
    """(units, first instruction of the longest window that leaves `need` operands at j) or
    (units, None)."""
    us = CP.units(ins, sh, j, alloc, 200, arity)
    for cut in range(len(us), 0, -1):
        depth, ok = 0, True
        for first, eff, nd in reversed(us[:cut]):
            if depth < nd:
                ok = False
                break
            depth += eff
        if ok and depth >= need:
            return us, us[cut - 1][0]
    return us, None


def address(ins, sh, first, j, alloc, need, arity):
    """(the run, the address term) of the window from `first` to the access at j, or None."""
    try:
        run = CP.Run(ins, sh, first, j, alloc, arity=arity)
    except IndexError:
        return None
    if len(run.stk) < need:
        return None
    return run, run.stk[-need]


def main():
    m = W.Module(sys.argv[1])
    alloc = None
    for l in open(sys.argv[2], encoding="utf-8"):
        t = l.split()
        if t and t[0] == "alloc" and len(t) > 1 and t[1].isdigit():
            alloc = int(t[1])
    alloc = CP.NONE if alloc is None else alloc
    arity = lambda f: (len(m.sig(f)[0]), len(m.sig(f)[1]))
    import adequacy_goals as AG
    secs = AG.sections(m.bytes)
    print("SECS | " + " | ".join(" ".join(str(b) for b in secs.get(i, b"")) for i in (1, 2, 3)))
    for k in range(len(m.bodies)):
        try:
            ins = W.instructions(m, k)
        except W.Unread:
            continue
        sh = CP.Shape(ins)
        base = ins[0].at
        np = m.nparams(k)
        assigned = {x.imm for x in ins if x.op in (0x21, 0x22)}
        certs, fresh = [], []
        for j, x in enumerate(ins):
            if not (W.is_load(x.op) or W.is_store(x.op)):
                continue
            wd = CH.WIDTH.get(x.op)
            if wd is None or not isinstance(x.imm, int) or x.imm + wd > 12:
                continue
            need = 2 if W.is_store(x.op) else 1
            # what the rule in place lists: a window of bytes, no call passed
            _, plain = longest(ins, sh, j, alloc, need, None)
            if plain is not None:
                got = address(ins, sh, plain, j, alloc, need, None)
                if got is not None:
                    b = CH.base_of(got[0], got[1])
                    if b is not None and (b[0] == "F" or (b[0] == "L" and int(b[1:]) not in assigned)):
                        continue
            us, best = longest(ins, sh, j, alloc, need, arity)
            if best is None:
                continue
            got = address(ins, sh, best, j, alloc, need, arity)
            if got is None:
                continue
            a = got[1]
            if a[0] == "A":
                # what an allocation of the window returned, kept across a call: the shortest
                # window that still holds the allocation (a shorter one renumbers it, and one
                # that starts after it shows a local)
                pick = best
                for first, _, _ in us:
                    if first < best:
                        break
                    g = address(ins, sh, first, j, alloc, need, arity)
                    if g is not None and g[1][0] == "A":
                        pick = first
                        break
                fresh.append(f"{ins[pick].at - base}:{x.at - base}:{j}")
                continue
            if a[0] != "L" or a[1] in assigned:
                continue
            # the shortest window that still shows the same start value keeps the kernel's run short
            pick = best
            for first, _, _ in us:
                if first < best:
                    break
                g = address(ins, sh, first, j, alloc, need, arity)
                if g is not None and g[1] == a:
                    pick = first
                    break
            certs.append(f"{a[1]}:{ins[pick].at - base}:{x.at - base}:{j}:{'P' if a[1] < np else 'L'}")
        body = m.bytes[base:ins[-1].end]
        if certs:
            print(f"HSTART {k} {k + m.nimp} {alloc} {len(certs)} | {' '.join(certs)} | {' '.join(str(b) for b in body)}")
        if fresh:
            print(f"HFRESH {k} {k + m.nimp} {alloc} {len(fresh)} | {' '.join(fresh)} | {' '.join(str(b) for b in body)}")


if __name__ == "__main__":
    main()
