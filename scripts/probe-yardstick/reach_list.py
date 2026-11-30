#!/usr/bin/env python3
"""List, per header word cut_headers.py addresses by a local the function ASSIGNS, where the
assignments that reach the access lead (a DRAFTING list: nothing here is judged by the kernel,
and yard_sum.py prints it apart from every count of judged accesses).

  reach_list.py <tools dir> <module.wasm> <anchors> <cut_headers.py output>

The assignments of the local that REACH the access are followed through the joins of blocks,
ifs and loops (reaching definitions), and each assigned value is followed back the same way:

  param      what the function was entered with in a parameter
  alloc      what a call of the allocator returned
  call       what a call of another function returned
  loaded     the result of a load
  global     global.get
  const      a constant
  zero       a non-parameter local not assigned on some way (zero at entry)
  computed   arithmetic (an address the function computes), a select, a 64-bit value wrapped
  unknown    a value the reader does not follow, or the following went too deep

Prints, per such access,

  REACH <position> <instruction> <local> <sources, sorted, joined by +>

and, for EVERY load and store of every function the reader reads,

  REACHALL <position> <instruction> <header | payload | indexed> <sources>

where the address term has a constant added taken off (`header`: the access then lies in the
first twelve bytes past what is left; `payload`: further) or is a pointer-like term plus
something computed (`indexed`), and what is left is followed back the same way. A local in the
address is read where the access stands: an assignment of it between the address being pushed
and the access is not seen.
"""
import collections
import sys

sys.path.insert(0, sys.argv[1])
import wasm_read as W

ENTRY = -1
WIDTH = {0x28: 4, 0x29: 8, 0x2A: 4, 0x2B: 8, 0x2C: 1, 0x2D: 1, 0x2E: 2, 0x2F: 2, 0x30: 1, 0x31: 1, 0x32: 2,
         0x33: 2, 0x34: 4, 0x35: 4, 0x36: 4, 0x37: 8, 0x38: 4, 0x39: 8, 0x3A: 1, 0x3B: 2, 0x3C: 1, 0x3D: 2, 0x3E: 4}


class Spent(Exception):
    pass


def join(a, b):
    if a is None:
        return b
    if b is None:
        return a
    if a is b:
        return a
    out = dict(a)
    for k, v in b.items():
        w = out.get(k)
        out[k] = v if w is None else (w | v)
    for k in a:
        if k not in b:
            out[k] = a[k] | frozenset([ENTRY])
    for k in b:
        if k not in a:
            out[k] = b[k] | frozenset([ENTRY])
    return out


def reach(ins, want):
    """state before instruction i, for i in `want`: local -> frozenset of assignment sites that
    reach it (ENTRY: none on some way). A local absent from a state: only ENTRY."""
    loop_back = {}
    while True:
        at = {}
        changed = False
        state = {}
        frames = []   # [kind, index, exits state, else-entry state]
        for i, x in enumerate(ins):
            if i in want:
                at[i] = state
            op = x.op
            if op == 0x02:
                frames.append(["block", i, None, None])
            elif op == 0x03:
                state = join(state, loop_back.get(i))
                frames.append(["loop", i, None, None])
            elif op == 0x04:
                frames.append(["if", i, None, state])
            elif op == 0x05:
                fr = frames[-1]
                fr[2] = join(fr[2], state)
                state, fr[3] = fr[3], None
            elif op == 0x0B:
                if not frames:
                    break
                fr = frames.pop()
                if fr[0] == "if" and fr[3] is not None:
                    state = join(state, fr[3])     # an `if` with no else: the condition false
                if fr[0] != "loop":
                    state = join(state, fr[2])
            elif op in (0x0C, 0x0D, 0x0E):
                targets = [x.imm] if op != 0x0E else list(x.imm)
                for l in targets:
                    if l < len(frames):
                        fr = frames[len(frames) - 1 - l]
                        if fr[0] == "loop":
                            old = loop_back.get(fr[1])
                            new = join(old, state)
                            if new != old:
                                loop_back[fr[1]] = new
                                changed = True
                        else:
                            fr[2] = join(fr[2], state)
                if op != 0x0D:
                    state = None
            elif op in (0x0F, 0x00):
                state = None
            elif op in (0x21, 0x22):
                if state is not None:
                    state = dict(state)
                    state[x.imm] = frozenset([i])
        if not changed:
            return at


def main():
    wasm, anchors, hdr = sys.argv[2:5]
    m = W.Module(wasm)
    alloc = None
    for line in open(anchors, encoding="utf-8"):
        t = line.rstrip("\n").split(" ")
        if t[0] == "alloc" and len(t) > 1 and t[1].isdigit():
            alloc = int(t[1])
    certs_of = {}
    for line in open(hdr, encoding="utf-8"):
        if not line.startswith("HEADER "):
            continue
        head, cs, _ = line.split("|")
        certs_of[int(head.split()[1])] = cs
    for k in range(len(m.bodies)):
        certs = certs_of.get(k, "")
        try:
            ins, addr, la, _ca, _rets = W.origins(m, k)
        except (W.Unread, IndexError):
            continue
        np = m.nparams(k)
        site_term, seen_n = {}, collections.Counter()
        for i, x in enumerate(ins):
            if x.op in (0x21, 0x22):
                terms = la.get(x.imm, [])
                if seen_n[x.imm] < len(terms):
                    site_term[i] = terms[seen_n[x.imm]]
                seen_n[x.imm] += 1
        todo = []
        for c in certs.split():
            f = c.split(":")
            if f[0][0] == "F":
                continue
            l = int(f[0][1:])
            if l in seen_n:
                todo.append((l, int(f[3])))
        if not todo and not addr:
            continue
        at = reach(ins, {j for _, j in todo} | set(site_term) | set(addr))

        # The following goes by reaching definition and by way, and nothing bounds the number
        # of ways: past this many steps in one function, what is left of it is `unknown`.
        budget = [400000]

        def src_local(l, i, depth, busy):
            """sources of what local l holds just before instruction i"""
            budget[0] -= 1
            if budget[0] < 0:
                raise Spent()
            st = at.get(i)
            if st is None:
                return {"unknown"}
            res = set()
            for d in st.get(l, frozenset([ENTRY])):
                if d == ENTRY:
                    res.add("param" if l < np else "zero")
                elif d in busy:
                    pass                      # carried round a loop: the other ways say what it is
                elif depth > 12:
                    res.add("unknown")
                else:
                    res |= src_term(site_term.get(d), d, depth + 1, busy | {d})
            return res

        def src_term(t, i, depth, busy):
            if t is None:
                return {"unknown"}
            tag = t[0]
            if tag == "L":
                return src_local(t[1], i, depth, busy)
            if tag == "K":
                return {"const"}
            if tag == "G":
                return {"global"}
            if tag == "M":
                return {"loaded"}
            if tag == "C":
                return {"alloc" if t[1] == alloc else "call"}
            if tag == "P":
                res = set()
                for u in t[1]:
                    res |= src_term(u, i, depth + 1, busy)
                return res
            if tag in ("B", "U", "S"):
                return {"computed"}
            return {"unknown"}

        for l, j in todo:
            try:
                s = src_local(l, j, 0, frozenset()) or {"unknown"}
            except Spent:
                s = {"unknown"}
            print(f"REACH {k} {j} {l} {'+'.join(sorted(s))}")
        # Every load and store, by the term its address is: a constant added is peeled off, and
        # what is left is followed back as above. A local is read where the ACCESS stands (the
        # address was pushed earlier: an assignment of that local in between is not seen).
        # `indexed`: the address is a pointer-like term (a local, a call's result, a loaded value,
        # a global) plus something computed (an index): the pointer-like term is followed.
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
            try:
                s = src_term(root, j, 0, frozenset()) or {"unknown"}
            except Spent:
                s = {"unknown"}
            print(f"REACHALL {k} {j} {where} {'+'.join(sorted(s))}")


if __name__ == "__main__":
    main()
