#!/usr/bin/env python3
"""Count, over kept modules, what each function calls and how often it reads and writes memory.

A number to plan with, and no statement: before a theorem is written of code that is none of the
runtime's routines, how much of that code is of a shape such a theorem could reach?

For every module in which the tool's reader names an allocator (the function the routines that make
a table, join two strings or grow a list call for a block), every DEFINED function is put in one
class by the functions its own body calls:

  nothing            it calls no function
  the allocator      it calls the allocator, and nothing else
  + giving up        it calls the allocator and/or the routine that gives a block up (the one the
                     list routines call on the list they leave), and nothing else
  the routines       besides those, only routines the reader names (the table's, the lists', the
                     strings')
  other functions    it calls something else too (or calls through a table)

and its loads and stores are counted (the instructions 0x28-0x35 and 0x36-0x3e; `memory.copy` and
`memory.fill` are counted apart when the reader shows them).

  call_shapes.py <tools dir> <label>=<module.wasm> ...

Printed: the totals a class, and of each class how many functions store at all. The reader's guess
of the allocator is a guess (the kernel's lists are what the statements stand on); a module the
reader names no allocator in is counted and left out.
"""
import collections
import os
import sys

TOOLS = sys.argv[1]
SPECS = sys.argv[2:]
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, TOOLS)
sys.path.insert(0, HERE)
sys.argv = [sys.argv[0], TOOLS]
import part_goals as G      # noqa: E402

W = G.W
CLASSES = ["nothing", "the allocator", "+ giving up", "the routines", "other functions"]


def main():
    read = named = 0
    tot = {c: collections.Counter() for c in CLASSES}
    skipped = collections.Counter()
    for spec in SPECS:
        _label, path = spec.split("=", 1)
        try:
            m = W.Module(path)
        except Exception:
            skipped["not read"] += 1
            continue
        read += 1
        cands = G.candidates(m)
        allocs, gives, routines = set(), set(), set()
        for c in cands:
            kind, fn, d1 = c[0], c[2], c[4]
            routines.add(fn)
            if kind in ("mnew", "concat") and isinstance(d1, int):
                allocs.add(d1)
            elif kind in ("push8", "resv", "mset") and isinstance(d1, tuple) and d1:
                allocs.add(d1[0])
                for x in d1[1:]:
                    if isinstance(x, int):
                        routines.add(x)
            if kind == "push8" and isinstance(d1, tuple) and len(d1) > 2:
                gives.add(d1[2])
            if kind == "resv" and isinstance(d1, tuple) and len(d1) > 3:
                gives.add(d1[3])
        if len(allocs) != 1:
            skipped["no allocator named, or more than one"] += 1
            continue
        named += 1
        al = next(iter(allocs))
        for j in range(len(m.bodies)):
            f = m.nimp + j
            try:
                ins = W.instructions(m, j)
            except Exception:
                skipped["a body not read"] += 1
                continue
            calls = set()
            through = False
            loads = stores = bulk = 0
            for x in ins:
                if x.op == 0x10:
                    calls.add(x.imm)
                elif x.op == 0x11:
                    through = True
                elif 0x28 <= x.op <= 0x35:
                    loads += 1
                elif 0x36 <= x.op <= 0x3E:
                    stores += 1
                elif x.op in (0xFC0A, 0xFC0B) or (x.op == 0xFC and x.imm in (10, 11)):
                    bulk += 1
            if through or any(not isinstance(c, int) for c in calls):
                cls = "other functions"
            elif not calls:
                cls = "nothing"
            elif calls <= {al}:
                cls = "the allocator"
            elif calls <= {al} | gives:
                cls = "+ giving up"
            elif calls <= {al} | gives | routines:
                cls = "the routines"
            else:
                cls = "other functions"
            t = tot[cls]
            own = f in routines or f == al or f in gives
            t["functions"] += 1
            t["loads"] += loads
            t["stores"] += stores
            t["bulk"] += bulk
            t["storing"] += 1 if stores or bulk else 0
            t["routine itself"] += 1 if own else 0
            if not own:
                t["code functions"] += 1
                t["code loads"] += loads
                t["code stores"] += stores
                t["code storing"] += 1 if stores or bulk else 0
    print(f"modules read: {read}; with one allocator the reader names: {named}; left out: "
          + ("; ".join(f"{k} {v}" for k, v in sorted(skipped.items())) or "none"))
    allf = sum(t["functions"] for t in tot.values())
    alls = sum(t["stores"] for t in tot.values())
    alll = sum(t["loads"] for t in tot.values())
    print(f"defined functions of those modules: {allf}; their loads {alll}; their stores {alls}")
    for c in CLASSES:
        t = tot[c]
        print(f"   calls {c}: functions {t['functions']} ({t['routine itself']} of them the allocator, the routine that "
              f"gives up or a routine the reader names); that store at all {t['storing']}; loads {t['loads']}; stores "
              f"{t['stores']}; bulk copies and fills {t['bulk']}")
    codef = sum(t["code functions"] for t in tot.values())
    codes = sum(t["code stores"] for t in tot.values())
    codel = sum(t["code loads"] for t in tot.values())
    print(f"of those, the functions that are NONE of the routines the reader names: {codef}; their loads {codel}; "
          f"their stores {codes}")
    for c in CLASSES:
        t = tot[c]
        share = f"{100.0 * t['code stores'] / codes:.1f}%" if codes else "-"
        print(f"   calls {c}: functions {t['code functions']}; that store at all {t['code storing']}; loads "
              f"{t['code loads']}; stores {t['code stores']} ({share} of the stores of such functions)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
