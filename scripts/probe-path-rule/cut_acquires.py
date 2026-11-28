#!/usr/bin/env python3
"""Propose, per recorded frame, the instruction that performs each named acquire (untrusted:
it only proposes; proofs/GuardAcquire.v's `acquire_alt` is evaluated by the kernel on what
this prints).

  cut_acquires.py <module.wasm> <anchors>

The anchor file's `rcfns` line names the rc_inc routine first; its `rc` line holds, per frame
(a position among the defined functions), the recorded events. A named acquire is `a<n>`:
n a local, `0xA0000000 | local` the occupant of the cell that local holds, `0xC0000000 |
global` a global. Events between `(` and `)` are alternatives separated by `|`: one arm's
events happen in a run, never two arms'.

For every call of the rc_inc routine in the frame's function, the longest run of bytes before
it that GuardPath's `pdec` reads is run as `prun` runs it, and what the call is handed is
compared with what each local holds there. A call that stands after an `if` / `else` / `end`
also has a window out of each arm (one that starts inside the first arm and passes its `else`,
one that starts inside the second arm and falls out of its `end`). Acquires are matched to
calls, one call each (a maximum matching); then two acquires that the record holds in two arms
of one alternative may take the two arm windows of one call, and an acquire still left may
take one arm window of a call nothing else took.

Prints, per frame that has a named acquire,

  FRAME <position> <function> <allocator> <rc_inc> <placed>/<acquires> <calls> | <certificates> | <not placed> | <body bytes>

<calls> being how many calls of the rc_inc routine the body holds (4294967295 stands for a
module with no rc_inc routine: no call is one of it), a certificate being
`L<local>:<start>:<length>`, `C<local>:<start>:<length>` (a cell's occupant) or
`G<global>:<start>:<length>`: the window's first byte and length in the body; and
`P<i>-<j>` saying certificates number i and j (from 0, in the order printed) are an
alternative of the record that shares one call.
"""
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import wasm_read as W
import cut_paths as CP

GLOBAL_HOLDER, CELL_HOLDER = 0xC0000000, 0xA0000000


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
    """The named acquires of a frame's events, each with the arms it stands in: a tuple of
    (alternative number, arm number), outermost first."""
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
    """Two events that cannot both happen in one run: some alternative holds them in two arms."""
    dq = dict(q)
    return any(g in dq and dq[g] != a for g, a in p)


def holders(run, top):
    """What the call's operand is, as holders: `L<x>` when local x holds it there, `C<x>`
    when it is a word loaded through the address local x holds, `G<g>` a global."""
    out = set()
    now = {x: run.look(x) for x in run.seen}
    for x, t in now.items():
        if t == top:
            out.add(f"L{x}")
    if top[0] == "M" and top[2] == 0x28:
        for x, t in now.items():
            if t == top[4]:
                out.add(f"C{x}")
    if top[0] == "G":
        out.add(f"G{top[2]}")
    return out


def wanted(n):
    """The holders an acquire named n may be placed on (the byte-level check's `through`)."""
    if n & GLOBAL_HOLDER == GLOBAL_HOLDER:
        return {f"G{n & 0x3FFFFFFF}"}
    if n & CELL_HOLDER == CELL_HOLDER:
        return {f"C{n & 0x1FFFFFFF}"}
    return {f"L{n}", f"C{n}"}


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


def start_of(us):
    """The first instruction of the longest window these units (nearest first) make that
    leaves the call its operand, or None."""
    for cut in range(len(us), 0, -1):
        depth, ok = 0, True
        for first, eff, need in reversed(us[:cut]):
            if depth < need:
                ok = False
                break
            depth += eff
        if ok and depth >= 1:
            return us[cut - 1][0]
    return None


def node(ins, sh, base, us, j, alloc):
    best = start_of(us)
    if best is None:
        return None
    run = CP.Run(ins, sh, best, j, alloc)
    if not run.stk:
        return None
    return (ins[best].at - base, ins[j].end - ins[best].at), holders(run, run.stk[-1])


def windows(ins, sh, base, j, alloc):
    """The call's windows: the plain one, and, when the bytes before it are the `end` of an
    `if` with an `else` (after any instructions the path reads), one out of each arm."""
    us = CP.units(ins, sh, j, alloc, 200)
    # the window does not start outside a loop the call stands in: `acquire_alt` is given
    # no bytes after the call, so a loop entered on the way could not be closed. An
    # `if` or a `block` entered on the way needs nothing after the call.
    for n, (first, _, _) in enumerate(us):
        if ins[first].op == 0x03 and sh.end.get(first, -1) >= j:
            us = us[:n]
            break
    plain = node(ins, sh, base, us, j, alloc)
    then = other = None
    for n, (first, _, _) in enumerate(us):
        e = sh.end.get(first, -1)
        if ins[first].op == 0x04 and first in sh.els and e < j:
            el = sh.els[first]
            tail = us[:n]
            arm1 = []
            for u in CP.units(ins, sh, el, alloc, 200):
                if u[0] <= first:
                    break
                arm1.append(u)
            arm2 = []
            for u in CP.units(ins, sh, e, alloc, 200):
                if u[0] <= el:
                    break
                arm2.append(u)
            # a window out of an arm starts inside it: with nothing of the arm it says nothing
            if arm1:
                then = node(ins, sh, base, tail + [(el, 0, 0)] + arm1, j, alloc)
                if then is not None and then[0][0] >= ins[el].at - base:
                    then = None
            if arm2:
                other = node(ins, sh, base, tail + [(e, 0, 0)] + arm2, j, alloc)
                if other is not None and other[0][0] >= ins[e].at - base:
                    other = None
            break
        if ins[first].op in (0x02, 0x03, 0x04) and e < j:
            # another closed block stands between: only the nearest `if` is tried
            break
    return plain, then, other


def main():
    m = W.Module(sys.argv[1])
    inc, alloc, frames = read_anchors(sys.argv[2])
    alloc = CP.NONE if alloc is None else alloc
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
        calls = []
        for j, x in enumerate(ins):
            if x.op != 0x10 or x.imm != inc or inc is None:
                continue
            calls.append(windows(ins, sh, base, j, alloc))
        want = [wanted(n) for n in names]
        plain = [(i, c[0]) for i, c in enumerate(calls) if c[0] is not None]
        got = match(want, [n for _, n in plain])
        placed = {e: plain[k][1] for e, k in got.items()}       # acquire -> ((start, length), holders)
        taken = {plain[k][0] for k in got.values()}                # calls in use
        pairs = []
        left = [e for e in range(len(names)) if e not in placed]
        # two acquires of one alternative, the two arm windows of one call nothing else took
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
                    taken.add(i)
                    pairs.append((a, b))
                    left.remove(a)
                    left.remove(b)
                    break
        # an acquire still left: one arm window of a call nothing else took
        for a in list(left):
            for i, (_, t, o) in enumerate(calls):
                if i in taken:
                    continue
                pick = t if t is not None and want[a] & t[1] else o if o is not None and want[a] & o[1] else None
                if pick is not None:
                    placed[a] = pick
                    taken.add(i)
                    left.remove(a)
                    break
        certs, order = [], {}
        for e, n in enumerate(names):
            if e in placed:
                (start, length), hs = placed[e]
                h = sorted(want[e] & hs)[0]
                order[e] = len(certs)
                certs.append(f"{h}:{start}:{length}")
        certs += [f"P{order[a]}-{order[b]}" for a, b in pairs]
        missing = [str(names[e]) for e in range(len(names)) if e not in placed]
        body = m.bytes[base:ins[-1].end]
        ncalls = len(calls)
        print(f"FRAME {pos} {pos + m.nimp} {alloc} {CP.NONE if inc is None else inc} {len(placed)}/{len(names)} {ncalls} | "
              f"{' '.join(certs) or '-'} | {' '.join(missing) or '-'} | {' '.join(str(b) for b in body)}")


if __name__ == "__main__":
    main()
