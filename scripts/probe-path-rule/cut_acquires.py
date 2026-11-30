#!/usr/bin/env python3
"""Propose, per recorded frame, the instruction that performs each named acquire (untrusted:
it only proposes; proofs/GuardAcquireNone.v's `acquire_frame` is evaluated by the kernel on
what this prints, and its `acquire_none` on the refusal this proposes).

  cut_acquires.py <module.wasm> <anchors>

The anchor file's `rcfns` line names the rc_inc routine first; its `rc` line holds, per frame
(a position among the defined functions), the recorded events. A named acquire is `a<n>`:
n a local, `0xA0000000 | local` the occupant of the cell that local holds, `0xC0000000 |
global` a global. Events between `(` and `)` are alternatives separated by `|`: one arm's
events happen in a run, never two arms'.

For every call of the rc_inc routine in the frame's function, the longest run of bytes before
it, within WINDOW bytes of the call's end, that GuardPath's `pdec` reads is run as `prun` runs
it, and what the call is handed is compared with what each local holds there. A call that
stands after an `if` / `else` / `end` also has a window out of each arm (one that starts
inside the first arm and passes its `else`, one that starts inside the second arm and falls
out of its `end`). Acquires are matched to calls, one call each (a maximum matching); then two
acquires that the record holds in two arms of one alternative may take the two arm windows of
one call, and an acquire still left may take one arm window of a call nothing else took.

Prints, per frame that has a named acquire,

  FRAME <position> <function> <allocator> <rc_inc> <placed>/<acquires> <calls> | <names> | <certificates> | <alternatives> | <body bytes> | <refusal>

<calls> being how many calls of the rc_inc routine the body holds (4294967295 stands for a
module with no rc_inc routine: no call is one of it). <names>: EVERY named acquire of the
frame, in the record's order, by the number the record names it. <certificates>: one per
acquire, in the same order: `L<local>:<start>:<call>`, `C<local>.<offset>:<start>:<call>` (the
word at that offset of the block the local holds, in the memory at the call) or
`G<global>:<start>:<call>`: the window's first byte in the body, and the number of the rc_inc
call it ends in (its place among the body's rc_inc calls, from 0: the kernel finds them
itself); or `?` (no call could be given). <alternatives>: `P<i>-<j>` for every two acquires
(their numbers) the record holds in two arms of one alternative, or `-`. <refusal>: for a
frame with a `?`, acquires no two of which are such a pair and that, by this script's count,
may take fewer calls than they are (what `acquire_none` is asked about: the kernel tries every
window itself), or `-`.

An acquire named after a local and still not placed may take a call that is handed what
ANOTHER call left (`x = f(x, ..); rc_inc(x)`), when that call was passed the local's value
and the function it calls hands that parameter back on every exit:
`R<local>:<parameter>:<parameters>:<start>:<length to the end of the call>:<call>:<function>:
<its body, bytes joined by commas>` (GuardAcquire.v's `rcert_ok`, as `acquire_frame`'s `ATwo`).

Before the frames, once a module (as cut_releases.py does):

  SECTIONS | <type section> | <import section> | <function section>

the three sections the kernel reads a function's TREE with (GuardAcquireTree.v's rule is asked
of the tree; the frozen rule above reads the body's bytes alone and does not need them).
"""
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import wasm_read as W
import cut_paths as CP

GLOBAL_HOLDER, CELL_HOLDER = 0xC0000000, 0xA0000000
# The longest window, in bytes to the end of its call, the frozen rules take
# (GuardAcquireNone.v's `acquire_frame` / `acquire_none` and GuardReleaseNone.v's
# `release_frame` / `release_refused` are given this number by the statement writers).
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
    """What the call's operand is, as GuardAcquire.v's `held` would accept it: `L<x>` when
    local x holds it at the call; `C<x>.<off>` when it is the 32-bit word at `off` of the
    block local x holds, read from the memory the call finds; `G<g>` global g as the call
    finds it."""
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
    """Does the recorded name n stand for holder h (GuardAcquire.v's `aname`)? A plain name:
    the local, or a word of the payload of the block it holds (offset 12 or more). The cell
    pseudo local: that cell's first payload word. The global pseudo local: the global."""
    if n & GLOBAL_HOLDER == GLOBAL_HOLDER:
        return h == f"G{n & 0x3FFFFFFF}"
    if n & CELL_HOLDER == CELL_HOLDER:
        return h == f"C{n & 0x1FFFFFFF}.12"
    if h == f"L{n}":
        return True
    return h.startswith(f"C{n}.") and int(h.split(".")[1]) >= 12


class Wanted:
    """The holders an acquire named n may be placed on; `self & holders` is those of a set."""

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
    """The first instruction of the longest window these units (nearest first) make that
    leaves the call its operand, or None. `within`: only a window whose first instruction
    it accepts (the bound on a window's length)."""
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
    """The call's windows: the plain one, and, when the bytes before it are the `end` of an
    `if` with an `else` (after any instructions the path reads), one out of each arm.
    With `arity` (cut_paths.units) the windows may pass a call of another function."""
    us = CP.units(ins, sh, j, alloc, 200, arity)
    # the window does not start outside a loop the call stands in: `acquire_alt` is given
    # no bytes after the call, so a loop entered on the way could not be closed. An
    # `if` or a `block` entered on the way needs nothing after the call.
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
            # a window out of an arm starts inside it: with nothing of the arm it says nothing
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
            # another closed block stands between: only the nearest `if` is tried
            break
    return plain, then, other


def returns_param(m, f, cache):
    """(parameter, how many parameters, body bytes) when function index f leaves one value and
    hands back one of its parameters on every exit, the way GuardAcquire's `ret_walk` reads
    it: the parameter is never assigned; every `return`, and the `end` that closes the body,
    directly follows `local.get` of it; no tail call, no `br_table`, no branch out of the
    body. None otherwise."""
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
    """A certificate that the rc_inc call at j is handed the value local n held, by way of a
    call that hands its parameter back: (n, parameter, parameters, start, first window's
    length, second window's length, the function called, its body). None when the bytes
    before j do not read that way."""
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
    # from the call to the rc_inc call, on a stack that holds what the call left
    try:
        after = CP.Run(ins, sh, c + 1, j, alloc, [("J", 0)], 1)
    except IndexError:
        return None
    if not after.stk or after.stk[-1] != ("J", 0):
        return None
    # the longest window before the call that leaves it every operand
    us = CP.units(ins, sh, c, alloc, 200)
    for i, (first, _, _) in enumerate(us):
        if ins[first].op == 0x03 and sh.end.get(first, -1) >= c:
            us = us[:i]
            break
    best = None
    for cut in range(len(us), 0, -1):
        if ins[j].end - ins[us[cut - 1][0]].at > WINDOW:
            continue                    # the two windows together lie within the bound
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
    """Give the frame's acquires their calls. Returns (acquire -> ((start, length), holders),
    the pairs that share one call, acquire -> a certificate of the handed-back kind, the
    acquires left, acquire -> the number of the call it took). `pairs_first`: look for what
    two arms of an alternative share before giving each acquire a call of its own (neither
    order is the better one for every frame; the kernel judges whichever is proposed)."""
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
    # an acquire still left: one arm window of a call nothing else took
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
    # an acquire still left, named after a local: a call nothing else took that is handed
    # what another call left, when that call was passed the local's value and the function
    # it calls hands that parameter back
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
    """Acquires no two of which the record holds as an alternative (the rule gives them
    different calls) that, by this script's count, may take fewer calls than they are; or
    None. Grown from an acquire that got no call: the acquires that hold the calls it may
    take, and theirs."""
    m, ins, sh, base, alloc, inc, handed = where

    def can(e, i):
        if any(node is not None and want[e] & node[1] for node in calls[i]):
            return True
        n = names[e]
        if n & CELL_HOLDER == CELL_HOLDER or n & GLOBAL_HOLDER == GLOBAL_HOLDER:
            return False
        return returned(m, ins, sh, base, call_at[i], alloc, inc, n, handed) is not None

    # the plainest refusal: more acquires that need calls of their own than the body has
    # calls (the kernel's windows can only show it fewer calls than all of them)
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
    secs, at = {}, 8
    while at < len(m.bytes):
        sid = m.bytes[at]
        size, at = W.uleb(m.bytes, at + 1)
        secs.setdefault(sid, m.bytes[at:at + size])
        at += size
    print(f"SECTIONS | {' '.join(str(b) for b in secs.get(1, b''))} | {' '.join(str(b) for b in secs.get(2, b''))} | "
          f"{' '.join(str(b) for b in secs.get(3, b''))}")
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
            # the other order: what two arms of an alternative share first, then one call each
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
        # every two named acquires the record holds in two arms of one alternative: the
        # record's own, not a choice (the rule lets only such a pair share a call)
        alts = [f"P{a}-{b}" for a in range(len(names)) for b in range(a + 1, len(names))
                if exclusive(named[a][1], named[b][1])]
        refusal = violator(where, names, named, want, calls, call_at, callno, left) if left else None
        body = m.bytes[base:ins[-1].end]
        print(f"FRAME {pos} {pos + m.nimp} {alloc} {CP.NONE if inc is None else inc} {len(names) - len(left)}/{len(names)} {len(calls)} | "
              f"{' '.join(str(n) for n in names)} | {' '.join(certs)} | {' '.join(alts) or '-'} | "
              f"{' '.join(str(b) for b in body)} | {' '.join(str(e) for e in refusal) if refusal else '-'}")


if __name__ == "__main__":
    main()
