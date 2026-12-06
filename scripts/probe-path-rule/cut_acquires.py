#!/usr/bin/env python3
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import wasm_read as W
import cut_paths as CP

GLOBAL_HOLDER, CELL_HOLDER = 0xC0000000, 0xA0000000
WINDOW = 1024


def read_anchors(path):
    inc, alloc, frames = None, None, {}
    for line in open(path, encoding="utf-8"):
        t = line.rstrip("\n").split(" ", 1)
        rest = t[1] if len(t) > 1 else ""
        if t[0] == "rcfns" and rest.split():
            first = rest.split()[0]
            inc = None if first == "-" else int(first)
        elif t[0] == "alloc" and rest.split() and rest.split()[0].isdigit():
            alloc = int(rest.split()[0])
        elif t[0] == "rc" and rest:
            for part in rest.split(";"):
                if "|" in part:
                    pos, evs = part.split("|", 1)
                    frames[int(pos)] = evs
    return inc, alloc, frames


def acquires_in(evs):
    out, stack, group = [], [], 0
    for t in evs.split():
        if t.startswith("("):
            group += 1
            stack.append([group, 0])
        elif t.startswith("|"):
            if stack:
                stack[-1][1] += 1
        elif t == ")":
            if stack:
                stack.pop()
        elif t[0] == "a" and len(t) > 1:
            name = t[1:].split("@")[0]
            if name.isdigit():
                out.append((int(name), tuple((g, a) for g, a in stack)))
    return out


def acquires(evs):
    return [n for n, _ in acquires_in(evs)]


def exclusive(p, q):
    dq = dict(q)
    return any(g in dq and dq[g] != a for g, a in p)


def holders(run, top):
    out = set()
    now = {x: run.look(x) for x in run.seen}
    for x, t in now.items():
        if t == top:
            out.add(f"L{x}")
    if top[0] == "M" and top[2] == 0x28 and top[1] == run.mem:
        for x, t in now.items():
            if t == top[4]:
                out.add(f"C{x}.{top[3]}")
    if top[0] == "G" and top[1] == run.glo:
        out.add(f"G{top[2]}")
    return out


def stands(n, h):
    if n & GLOBAL_HOLDER == GLOBAL_HOLDER:
        return h == f"G{n & 0x3FFFFFFF}"
    if n & CELL_HOLDER == CELL_HOLDER:
        return h == f"C{n & 0x1FFFFFFF}.12"
    if h == f"L{n}":
        return True
    return h.startswith(f"C{n}.") and int(h.split(".")[1]) >= 12


class Wanted:

    def __init__(self, n):
        self.n = n

    def __and__(self, hs):
        return {h for h in hs if stands(self.n, h)}


def wanted(n):
    return Wanted(n)


def match(want, nodes):
    owner = {}

    def augment(e, seen):
        for i, (_, hs) in enumerate(nodes):
            if want[e] & hs and i not in seen:
                seen.add(i)
                if i not in owner or augment(owner[i], seen):
                    owner[i] = e
                    return True
        return False

    for e in range(len(want)):
        augment(e, set())
    return {e: i for i, e in owner.items()}


def start_of(us, within=None):
    for cut in range(len(us), 0, -1):
        if within is not None and not within(us[cut - 1][0]):
            continue
        depth, ok = 0, True
        for first, eff, need in reversed(us[:cut]):
            if depth < need:
                ok = False
                break
            depth += eff
        if ok and depth >= 1:
            return us[cut - 1][0]
    return None


def node(ins, sh, base, us, j, alloc, arity=None):
    best = start_of(us, lambda first: ins[j].end - ins[first].at <= WINDOW)
    if best is None:
        return None
    run = CP.Run(ins, sh, best, j, alloc, arity=arity)
    if not run.stk:
        return None
    return (ins[best].at - base, ins[j].end - ins[best].at), holders(run, run.stk[-1])


def windows(ins, sh, base, j, alloc, arity=None):
    us = CP.units(ins, sh, j, alloc, 200, arity)
    for n, (first, _, _) in enumerate(us):
        if ins[first].op == 0x03 and sh.end.get(first, -1) >= j:
            us = us[:n]
            break
    plain = node(ins, sh, base, us, j, alloc, arity)
    then = other = None
    for n, (first, _, _) in enumerate(us):
        e = sh.end.get(first, -1)
        if ins[first].op == 0x04 and first in sh.els and e < j:
            el = sh.els[first]
            tail = us[:n]
            arm1 = []
            for u in CP.units(ins, sh, el, alloc, 200, arity):
                if u[0] <= first:
                    break
                arm1.append(u)
            arm2 = []
            for u in CP.units(ins, sh, e, alloc, 200, arity):
                if u[0] <= el:
                    break
                arm2.append(u)
            if arm1:
                then = node(ins, sh, base, tail + [(el, 0, 0)] + arm1, j, alloc, arity)
                if then is not None and then[0][0] >= ins[el].at - base:
                    then = None
            if arm2:
                other = node(ins, sh, base, tail + [(e, 0, 0)] + arm2, j, alloc, arity)
                if other is not None and other[0][0] >= ins[e].at - base:
                    other = None
            break
        if ins[first].op in (0x02, 0x03, 0x04) and e < j:
            break
    return plain, then, other


def returns_param(m, f, cache):
    if f in cache:
        return cache[f]
    cache[f] = None
    k = f - m.nimp
    if k < 0 or k >= len(m.bodies):
        return None
    params, results = m.sig(f)
    if len(results) != 1:
        return None
    try:
        ins = W.instructions(m, k)
    except W.Unread:
        return None
    for p in range(len(params)):
        ok, depth = True, 0
        for j, x in enumerate(ins):
            got = j > 0 and ins[j - 1].op == 0x20 and ins[j - 1].imm == p
            if x.op in (0x21, 0x22) and x.imm == p:
                ok = False
            elif x.op in (0x12, 0x13, 0x0E):
                ok = False
            elif x.op in (0x0C, 0x0D) and x.imm >= depth:
                ok = False
            elif x.op == 0x0F and not got:
                ok = False
            elif x.op in (0x02, 0x03, 0x04):
                depth += 1
            elif x.op == 0x0B:
                if depth == 0:
                    ok = j == len(ins) - 1 and got
                else:
                    depth -= 1
            if not ok:
                break
        if ok:
            cache[f] = (p, len(params), m.bytes[ins[0].at:ins[-1].end])
            break
    return cache[f]


def returned(m, ins, sh, base, j, alloc, inc, n, cache):
    us = CP.units(ins, sh, j, alloc, 200)
    if any(ins[first].op == 0x03 and sh.end.get(first, -1) >= j for first, _, _ in us):
        return None
    c = (us[-1][0] if us else j) - 1
    if c < 0 or ins[c].op != 0x10 or ins[c].imm in (alloc, inc):
        return None
    f = ins[c].imm
    rp = returns_param(m, f, cache)
    if rp is None:
        return None
    k, npar, fbody = rp
    try:
        after = CP.Run(ins, sh, c + 1, j, alloc, [("J", 0)], 1)
    except IndexError:
        return None
    if not after.stk or after.stk[-1] != ("J", 0):
        return None
    us = CP.units(ins, sh, c, alloc, 200)
    for i, (first, _, _) in enumerate(us):
        if ins[first].op == 0x03 and sh.end.get(first, -1) >= c:
            us = us[:i]
            break
    best = None
    for cut in range(len(us), 0, -1):
        if ins[j].end - ins[us[cut - 1][0]].at > WINDOW:
            continue
        depth, ok = 0, True
        for first, eff, need in reversed(us[:cut]):
            if depth < need:
                ok = False
                break
            depth += eff
        if ok and depth >= npar:
            best = us[cut - 1][0]
            break
    if best is None:
        return None
    try:
        before = CP.Run(ins, sh, best, c, alloc)
    except IndexError:
        return None
    if len(before.stk) < npar or before.stk[len(before.stk) - npar + k] != before.look(n):
        return None
    return (n, k, npar, ins[best].at - base, ins[c].end - ins[best].at, ins[j].end - ins[c].end, f, fbody)


def place(where, names, named, want, calls, call_at, pairs_first):
    m, ins, sh, base, alloc, inc, handed = where
    placed, taken, pairs, rets, callno = {}, set(), [], {}, {}
    left = list(range(len(names)))

    def one_each():
        free = [(i, c[0]) for i, c in enumerate(calls) if c[0] is not None and i not in taken]
        got = match([want[e] for e in left], [n for _, n in free])
        for q, k in got.items():
            placed[left[q]] = free[k][1]
            callno[left[q]] = free[k][0]
            taken.add(free[k][0])
        left[:] = [e for e in left if e not in placed]

    def shared():
        for a in list(left):
            if a not in left:
                continue
            for b in left:
                if b == a or not exclusive(named[a][1], named[b][1]):
                    continue
                hit = None
                for i, (_, t, o) in enumerate(calls):
                    if i in taken or t is None or o is None:
                        continue
                    if want[a] & t[1] and want[b] & o[1]:
                        hit = (i, t, o)
                    elif want[b] & t[1] and want[a] & o[1]:
                        hit = (i, o, t)
                    if hit:
                        break
                if hit:
                    i, na, nb = hit
                    placed[a], placed[b] = na, nb
                    callno[a] = callno[b] = i
                    taken.add(i)
                    pairs.append((a, b))
                    left.remove(a)
                    left.remove(b)
                    break

    if pairs_first:
        shared()
        one_each()
    else:
        one_each()
        shared()
    for a in list(left):
        for i, (_, t, o) in enumerate(calls):
            if i in taken:
                continue
            pick = t if t is not None and want[a] & t[1] else o if o is not None and want[a] & o[1] else None
            if pick is not None:
                placed[a] = pick
                callno[a] = i
                taken.add(i)
                left.remove(a)
                break
    for a in list(left):
        n = names[a]
        if n & CELL_HOLDER == CELL_HOLDER or n & GLOBAL_HOLDER == GLOBAL_HOLDER:
            continue
        for i, j in enumerate(call_at):
            if i in taken:
                continue
            r = returned(m, ins, sh, base, j, alloc, inc, n, handed)
            if r is not None:
                rets[a] = r
                callno[a] = i
                taken.add(i)
                left.remove(a)
                break
    return placed, pairs, rets, left, callno


def violator(where, names, named, want, calls, call_at, callno, left):
    m, ins, sh, base, alloc, inc, handed = where

    def can(e, i):
        if any(node is not None and want[e] & node[1] for node in calls[i]):
            return True
        n = names[e]
        if n & CELL_HOLDER == CELL_HOLDER or n & GLOBAL_HOLDER == GLOBAL_HOLDER:
            return False
        return returned(m, ins, sh, base, call_at[i], alloc, inc, n, handed) is not None

    apart = []
    for e in range(len(names)):
        if all(not exclusive(named[e][1], named[g][1]) for g in apart):
            apart.append(e)
    if len(calls) < len(apart):
        return apart
    owner = {}
    for e, i in callno.items():
        owner.setdefault(i, []).append(e)
    for u in left:
        group, seen, grew = [u], set(), True
        while grew:
            grew = False
            for a in list(group):
                for i in range(len(calls)):
                    if i in seen or not can(a, i):
                        continue
                    seen.add(i)
                    grew = True
                    for o in owner.get(i, []):
                        if o not in group and all(not exclusive(named[o][1], named[g][1]) for g in group):
                            group.append(o)
        if len(seen) < len(group):
            return sorted(group)
    return None


def main():
    m = W.Module(sys.argv[1])
    inc, alloc, frames = read_anchors(sys.argv[2])
    alloc = CP.NONE if alloc is None else alloc
    handed = {}
    for pos in sorted(frames):
        named = acquires_in(frames[pos])
        names = [n for n, _ in named]
        if not names or pos >= len(m.bodies):
            continue
        try:
            ins = W.instructions(m, pos)
        except W.Unread as e:
            print(f"UNREAD {pos} {e}")
            continue
        sh = CP.Shape(ins)
        base = ins[0].at
        calls, call_at = [], []
        for j, x in enumerate(ins):
            if x.op != 0x10 or x.imm != inc or inc is None:
                continue
            calls.append(windows(ins, sh, base, j, alloc))
            call_at.append(j)
        want = [wanted(n) for n in names]
        where = (m, ins, sh, base, alloc, inc, handed)
        placed, pairs, rets, left, callno = place(where, names, named, want, calls, call_at, False)
        if left:
            again = place(where, names, named, want, calls, call_at, True)
            if len(again[3]) < len(left):
                placed, pairs, rets, left, callno = again
        certs = []
        for e, n in enumerate(names):
            if e in placed:
                (start, length), hs = placed[e]
                h = sorted(want[e] & hs)[0]
                certs.append(f"{h}:{start}:{callno[e]}")
            elif e in rets:
                _, k, npar, start, n1, n2, f, fbody = rets[e]
                certs.append(f"R{n}:{k}:{npar}:{start}:{n1}:{callno[e]}:{f}:{','.join(str(b) for b in fbody)}")
            else:
                certs.append("?")
        alts = [f"P{a}-{b}" for a in range(len(names)) for b in range(a + 1, len(names))
                if exclusive(named[a][1], named[b][1])]
        refusal = violator(where, names, named, want, calls, call_at, callno, left) if left else None
        body = m.bytes[base:ins[-1].end]
        print(f"FRAME {pos} {pos + m.nimp} {alloc} {CP.NONE if inc is None else inc} {len(names) - len(left)}/{len(names)} {len(calls)} | "
              f"{' '.join(str(n) for n in names)} | {' '.join(certs)} | {' '.join(alts) or '-'} | "
              f"{' '.join(str(b) for b in body)} | {' '.join(str(e) for e in refusal) if refusal else '-'}")


if __name__ == "__main__":
    main()
