#!/usr/bin/env python3
"""Which functions of a module hand back their first parameter, as far as this script can tell
(untrusted: it only proposes; proofs/GuardReturnsFirst.v's `returns_first_ok` is evaluated by the
kernel on the tree of each function this names).

  first_callees.py <module.wasm> [...]

A function is named when it has a parameter and one result, no instruction of its body assigns
local 0, every `return` and the end of the body come right after `local.get 0`, and no branch
leaves the body (a `br` / `br_if` / `br_table` whose label is the body itself, a tail call).

Prints, per module, `FIRST <path> | <function index>:<params> ...` and, at the end, how many
functions of how many were named.

As a module: `first_set(m)` gives {function index: number of parameters}; `tables(m, D)` gives
the type and function sections with every function of D given a type of one parameter less and
no result (the sections GuardSigs.v's `sigs_all` reads; proofs/GuardCalleeFirst.v's `tfirst` is
the same change made to the tree, and the kernel is asked that the two trees are one).
"""
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import wasm_read as W


def returns_first(m, k):
    """Defined function k (a position among the bodies)."""
    ps, rs = m.types[m.ftype[k + m.nimp]]
    if len(rs) != 1 or len(ps) < 1:
        return False
    try:
        ins = W.instructions(m, k)
    except W.Unread:
        return False
    if len(ins) < 2 or ins[-1].op != 0x0B:
        return False
    depth, prev_get0 = 0, False
    for x in ins[:-1]:
        op = x.op
        if op in (0x21, 0x22) and x.imm == 0:
            return False
        if op in (0x02, 0x03, 0x04):
            depth += 1
        elif op == 0x0B:
            depth -= 1
        elif op == 0x0F:
            if not prev_get0:
                return False
        elif op in (0x0C, 0x0D):
            if x.imm >= depth:
                return False
        elif op == 0x0E:
            if any(l >= depth for l in x.imm):
                return False
        elif op in (0x12, 0x13):
            return False
        prev_get0 = op == 0x20 and x.imm == 0
    return depth == 0 and prev_get0


def first_set(m):
    out = {}
    for k in range(len(m.bodies)):
        if returns_first(m, k):
            out[k + m.nimp] = len(m.types[m.ftype[k + m.nimp]][0])
    return out


def uleb_bytes(n):
    out = []
    while True:
        b = n & 0x7F
        n >>= 7
        if n:
            out.append(b | 0x80)
        else:
            out.append(b)
            return out


def tables(m, D):
    """(type section, function section) contents, as lists of bytes, in which every function of
    D (defined functions; {index: params}) has a type of params - 1 parameters and no result.
    The new types are appended, so every other index keeps its type."""
    types = [(list(ps), list(rs)) for ps, rs in m.types]
    new = {}
    ftype = list(m.ftype)
    for f, np_ in sorted(D.items()):
        if f < m.nimp:
            continue
        if np_ - 1 not in new:
            new[np_ - 1] = len(types)
            types.append(([0x7F] * (np_ - 1), []))
        ftype[f] = new[np_ - 1]
    tsec = uleb_bytes(len(types))
    for ps, rs in types:
        tsec += [0x60] + uleb_bytes(len(ps)) + ps + uleb_bytes(len(rs)) + rs
    defined = ftype[m.nimp:]
    fsec = uleb_bytes(len(defined))
    for t in defined:
        fsec += uleb_bytes(t)
    return tsec, fsec


def main():
    named = total = 0
    for path in sys.argv[1:]:
        try:
            m = W.Module(path)
        except (W.Unread, OSError, IndexError) as e:
            print(f"UNREAD {path} {e}")
            continue
        D = first_set(m)
        named += len(D)
        total += len(m.bodies)
        if D:
            print(f"FIRST {path} | " + " ".join(f"{f}:{n}" for f, n in sorted(D.items())))
    print(f"== functions that hand back their first parameter, by this script's reading: {named} of {total} "
          f"in {len(sys.argv) - 1} module(s)")


if __name__ == "__main__":
    main()
