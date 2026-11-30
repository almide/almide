#!/usr/bin/env python3
"""A DRAFTING list (nothing here is judged by the kernel; yard_sum.py prints it apart from every
count of judged accesses): where the address of each load and store leads once the values are
followed through the joins of the function AND through the functions it calls.

  prov_list.py <tools dir> <module.wasm> <anchors>

reach_list.py stops at a call of another function (`call`). Here every defined function with
one result gets a SUMMARY of what it hands back, read the same way (reaching definitions, a
local read where its `local.get` stands):

  alloc      what a call of the allocator returned
  param i    what the function was entered with in parameter i
  call       what a call of another function returned

and a call's result in a caller is replaced by the callee's summary: `alloc` stays, `param i`
becomes what the caller passed as argument i (followed the same way), everything else stays
what it is. The summaries are the least sets closed under this (a function that hands back only
what a call of itself returned hands back nothing: it does not return).

Prints, for every load and store of every function the reader reads,

  PROV <position> <instruction> <header | payload | indexed> <direct> <through calls> <fresh only>

`direct`: the sources with a call left a call (reach_list.py's kinds, a select followed to both
its values); `through calls`: after the summaries. Kinds as in reach_list.py; `call` after the
summaries is a call the summaries do not open (imported, indirect, more than one result, a body
the reader does not read). `fresh only`: the narrower reading a first rule would make, with a
call opened only when the callee hands back NOTHING BUT what an allocation left (its own, or one
of such a function's), so that no argument has to be followed.

And one line per module:

  PROVFN <functions with one result> <handing back only alloc> <only alloc or a parameter> <the fresh set>
"""
import collections
import os
import sys

sys.path.insert(0, sys.argv[1])
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import wasm_read as W
from reach_list import ENTRY, WIDTH, reach


# A function whose values take more steps than this to follow is left out (it then has no
# summary and none of its accesses is listed): the following goes by reaching definition and
# by way, and nothing bounds the number of ways.
STEPS = 400000


class Spent(Exception):
    pass


def read_function(m, k, alloc):
    """-> (atoms a result is, or None; {call instruction: [atoms of each argument]};
           [(instruction, where, atoms of the address)])"""
    ins, addr, la, ca, rets = W.origins(m, k, lpos=True)
    np = m.nparams(k)
    site_term, seen_n = {}, collections.Counter()
    for i, x in enumerate(ins):
        if x.op in (0x21, 0x22):
            terms = la.get(x.imm, [])
            if seen_n[x.imm] < len(terms):
                site_term[i] = terms[seen_n[x.imm]]
            seen_n[x.imm] += 1
    at = reach(ins, {i for i, x in enumerate(ins) if x.op == 0x20})
    memo = {}

    budget = [STEPS]

    def src_local(l, i, depth, busy):
        budget[0] -= 1
        if budget[0] < 0:
            raise Spent(k)
        st = at.get(i)
        if st is None:
            return {"unknown"}
        res = set()
        for d in st.get(l, frozenset([ENTRY])):
            if d == ENTRY:
                res.add(("param", l) if l < np else "zero")
            elif d in busy:
                pass                      # carried round a loop: the other ways say what it is
            elif depth > 12:
                res.add("unknown")
            else:
                res |= src_term(site_term.get(d), depth + 1, busy | {d})
        return res

    def src_term(t, depth, busy):
        if t is None:
            return {"unknown"}
        tag = t[0]
        if tag == "L":
            if not busy and (t[1], t[2]) in memo:
                return memo[(t[1], t[2])]
            r = src_local(t[1], t[2], depth, busy)
            if not busy:
                memo[(t[1], t[2])] = r
            return r
        if tag == "K":
            return {"const"}
        if tag == "G":
            return {"global"}
        if tag == "M":
            return {"loaded"}
        if tag == "C":
            return {"alloc"} if alloc is not None and t[1] == alloc else {("call", t[1], t[2])}
        if tag == "P":
            res = set()
            for u in t[1]:
                res |= src_term(u, depth + 1, busy)
            return res
        if tag == "S":
            return src_term(t[1], depth + 1, busy) | src_term(t[2], depth + 1, busy)
        if tag in ("B", "U"):
            return {"computed"}
        return {"unknown"}

    nres = len(m.sig(m.nimp + k)[1])
    ret = None
    if nres == 1:
        ret = set()
        for t in rets:
            ret |= src_term(t, 0, frozenset())
    args = {i: [src_term(a, 0, frozenset()) for a in ar] for i, _callee, ar in ca}
    acc = []
    for j in sorted(addr):
        x = ins[j]
        root, c = W.peel(addr[j])
        indexed = False
        if root[0] == "B" and root[1] == 0x6A:
            a, b = root[2], root[3]
            pa, pb = a[0] in "LCMGP", b[0] in "LCMGP"
            if pa != pb:
                root, indexed = (a if pa else b), True
                root, c2 = W.peel(root)
                c += c2
        off = (c + x.imm) if isinstance(x.imm, int) else None
        wd = WIDTH.get(x.op)
        where = ("indexed" if indexed else
                 "header" if off is not None and wd is not None and 0 <= off and off + wd <= 12 else "payload")
        acc.append((j, where, src_term(root, 0, frozenset())))
    return ret, args, acc


def summarised(m, g, summary):
    return summary.get(g - m.nimp) if g is not None and g >= m.nimp else None


def opened(m, atoms, results, summary):
    """the atoms with every call's result replaced by what `results` has for that call"""
    out = set()
    for a in atoms:
        if not (isinstance(a, tuple) and a[0] == "call"):
            out.add(a)
        elif summarised(m, a[1], summary) is None:
            out.add("call")
        else:
            out |= results.get(a[2], set())
    return out


def call_results(m, fn, summary):
    """Per call of a summarised callee in one function: what its result is, calls opened. The
    least sets closed under the summaries (a call whose result is only what the same call left
    earlier adds nothing). Found by going round until nothing grows: one pass over the calls
    per round, never a walk per path."""
    ret, args, acc = fn
    sites = {}
    for atoms in ([ret or set()] + [a for ar in args.values() for a in ar] + [a for _j, _w, a in acc]):
        for a in atoms:
            if isinstance(a, tuple) and a[0] == "call" and summarised(m, a[1], summary) is not None:
                sites[a[2]] = a[1]
    results = {i: set() for i in sites}
    while True:
        changed = False
        for i, g in sites.items():
            new = set()
            for u in summarised(m, g, summary):
                if isinstance(u, tuple) and u[0] == "param":
                    given = args.get(i, [])
                    if u[1] < len(given):
                        new |= opened(m, given[u[1]], results, summary)
                    else:
                        new.add("unknown")
                else:
                    new.add(u)
            if new != results[i]:
                results[i] = new
                changed = True
        if not changed:
            return results


def kinds(atoms):
    return "+".join(sorted({a[0] if isinstance(a, tuple) else a for a in atoms})) or "nothing"


def main():
    wasm, anchors = sys.argv[2:4]
    m = W.Module(wasm)
    alloc = None
    for line in open(anchors, encoding="utf-8"):
        t = line.rstrip("\n").split(" ")
        if t[0] == "alloc" and len(t) > 1 and t[1].isdigit():
            alloc = int(t[1])
    fns = {}
    for k in range(len(m.bodies)):
        try:
            fns[k] = read_function(m, k, alloc)
        except (W.Unread, IndexError, RecursionError):
            continue
        except Spent:
            print(f"PROVSPENT {k}")
            continue
    summary = {k: set() for k, (ret, _a, _c) in fns.items() if ret is not None}
    if alloc is not None:
        summary.pop(alloc - m.nimp, None)       # the allocator itself: a call of it is `alloc`
    while True:
        changed = False
        for k in summary:
            new = opened(m, fns[k][0], call_results(m, fns[k], summary), summary)
            if new != summary[k]:
                summary[k] = new
                changed = True
        if not changed:
            break
    # The functions that hand back ONLY what an allocation left, theirs or one of such a
    # function's: the greatest set closed under "every result is alloc or a call of a member".
    fresh = {k for k, (ret, _a, _c) in fns.items() if ret is not None}
    if alloc is not None:
        fresh.discard(alloc - m.nimp)
    while True:
        out = {k for k in fresh
               if not all(a == "alloc" or (isinstance(a, tuple) and a[0] == "call" and a[1] is not None
                                           and a[1] - m.nimp in fresh) for a in fns[k][0])}
        if not out:
            break
        fresh -= out

    def fresh_kinds(atoms):
        return kinds({"alloc" if isinstance(a, tuple) and a[0] == "call" and a[1] is not None
                      and a[1] - m.nimp in fresh else a for a in atoms})

    for k in sorted(fns):
        results = call_results(m, fns[k], summary)
        for j, where, atoms in fns[k][2]:
            print(f"PROV {k} {j} {where} {kinds(atoms)} {kinds(opened(m, atoms, results, summary))} {fresh_kinds(atoms)}")
    only_alloc = sum(1 for s in summary.values() if s and s <= {"alloc"})
    alloc_param = sum(1 for s in summary.values()
                      if s and all(a == "alloc" or (isinstance(a, tuple) and a[0] == "param") for a in s))
    print(f"PROVFN {len(summary)} {only_alloc} {alloc_param} {len(fresh)}")


if __name__ == "__main__":
    main()
