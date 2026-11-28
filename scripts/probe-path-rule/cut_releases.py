#!/usr/bin/env python3
"""Propose, per recorded frame, the recorded event each release call is (untrusted: it only
proposes; proofs/GuardRelease.v's `release_ok` is evaluated by the kernel on what this prints,
and the kernel finds the calls itself).

  cut_releases.py <module.wasm> <anchors>

The anchor file's `rcfns` line names the rc_inc routine first and the release routines after
it; its `rc` line holds, per frame (a position among the defined functions), the recorded
events. An event that may be a release is `d` (a release), `o` (a rebind's release of the old
block), `m` / `h` (a credit moved into an arm or a routine, released there) or `r` (a slot's
consume); it names a local (`d3`), a pseudo local (`0xA0000000 | local`: the occupant of the
cell that local holds; `0xC0000000 | global`), or nothing (`d-`).

For every live call of a release routine, the longest run of bytes before it that GuardPath's
`pdecs` reads is run as `prun` runs it, and what the call is handed is compared with what each
local holds there. The run may pass a call of another function (that call takes its operands
and assigns no local of this function), which is how a value put aside before a call is still
seen to be the holder's at the release. Calls are matched to events: a named event takes a
call handed what its name stands for, an unnamed one any call; two calls in the two arms of
one `if` may take the same event.

Prints, once a module,

  SECTIONS | <type section> | <import section> | <function section>

(the content of each, as GuardSigs.v's `sigs_ok` reads the signatures from them), and per
frame with a live release call,

  RELEASE <position> <function> <allocator> <placed>/<calls> | <release routines> | <events> | <certificates> | <body bytes> | <signatures>

<events>: per event that may be a release, in the record's order, the number it names or
`-`. <certificates>: per call in the order the calls stand, `N<event>:<holder>:<start byte>`
(holder `L<local>`: what the local holds; `W<local>.<offset>`: the word at that offset of the
block the local holds, in the memory at the call; `G<global>`), `F<event>` (an unnamed event),
or `?` (no event could be given: the frame is not put to the kernel). <signatures>: per function a certificate's
window passes on its way, `<index>:<operands>:<results>`, or `-`.
"""
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import wasm_read as W
import cut_paths as CP
import cut_acquires as CA

STOPS = (0x00, 0x0C, 0x0E, 0x0F, 0x12, 0x13)


def liveness(ins):
    """As GuardRelease.v's `rel_calls`: an instruction after `unreachable`, a branch that is
    always taken, a `return` or a tail call in its block is not live, to that block's `else`
    or `end`."""
    live, top, dead = [True] * len(ins), False, []
    for i, x in enumerate(ins):
        now = dead[-1][1] if dead else top
        live[i] = not now
        if x.op in (0x02, 0x03, 0x04):
            dead.append([now, now])
        elif x.op == 0x05:
            if dead:
                dead[-1][1] = dead[-1][0]
        elif x.op == 0x0B:
            if dead:
                dead.pop()
        elif x.op in STOPS:
            if dead:
                dead[-1][1] = True
            else:
                top = True
    return live


def sections(b):
    """The content of each section of a module, by its id (the first of each)."""
    out, p = {}, 8
    while p < len(b):
        sid = b[p]
        size, p = W.uleb(b, p + 1)
        out.setdefault(sid, b[p:p + size])
        p += size
    return out


def events_of(evs):
    """The events that may be a release, in order: the number each names, or None."""
    out = []
    for t in evs.split():
        if t[0] in "domhr":
            name = t[1:].split("@")[0]
            out.append(int(name) if name.isdigit() else None)
    return out


def handed(run, top):
    """What the call's operand is, as GuardRelease.v's `rheld` would accept it: `L<x>` when
    local x holds it at the call; `W<x>.<off>` when it is the 32-bit word at `off` of the block
    local x holds, read from the memory the call finds; `G<g>` global g as the call finds it."""
    out = set()
    now = {x: run.look(x) for x in run.seen}
    for x, t in now.items():
        if t == top:
            out.add(f"L{x}")
    if top[0] == "M" and top[2] == 0x28 and top[1] == run.mem:
        for x, t in now.items():
            if t == top[4]:
                out.add(f"W{x}.{top[3]}")
    if top[0] == "G" and top[1] == run.glo:
        out.add(f"G{top[2]}")
    return out


def stands(n, h):
    """Does the recorded name n stand for holder h (GuardRelease.v's `names`)? A plain name:
    the local, or a word of the payload of the block it holds (offset 12 or more). The cell
    pseudo local: that cell's first payload word. The global pseudo local: the global."""
    if n >= CA.GLOBAL_HOLDER:
        return h == f"G{n - CA.GLOBAL_HOLDER}"
    if n >= CA.CELL_HOLDER:
        return h == f"W{n - CA.CELL_HOLDER}.12"
    if h == f"L{n}":
        return True
    return h.startswith(f"W{n}.") and int(h.split(".")[1]) >= 12


def match(calls, nev, fits, apart):
    """Each call one event; an event several calls only when every two of them are apart.
    Returns call -> event for the calls that got one."""
    owner = {}

    def augment(a, seen):
        for e in range(nev):
            if e in seen or not fits(a, e):
                continue
            seen.add(e)
            took = owner.setdefault(e, [])
            blockers = [c for c in took if not apart(min(a, c), max(a, c))]
            if not blockers:
                took.append(a)
                return True
            if len(blockers) == 1:
                c = blockers[0]
                took.remove(c)
                took.append(a)
                if augment(c, seen):
                    return True
                took.remove(a)
                took.append(c)
        return False

    for a in sorted(calls, key=lambda a: (sum(1 for e in range(nev) if fits(a, e)), a)):
        augment(a, set())
    return {c: e for e, cs in owner.items() for c in cs}


def main():
    m = W.Module(sys.argv[1])
    rel, alloc, frames = [], None, {}
    for line in open(sys.argv[2], encoding="utf-8"):
        t = line.rstrip("\n").split(" ", 1)
        rest = t[1] if len(t) > 1 else ""
        if t[0] == "rcfns" and rest.split():
            rel = [int(x) for x in rest.split()[1:] if x.isdigit()]
        elif t[0] == "alloc" and rest.split() and rest.split()[0].isdigit():
            alloc = int(rest.split()[0])
        elif t[0] == "rc" and rest:
            for part in rest.split(";"):
                if "|" in part and part.split("|", 1)[0].strip().isdigit():
                    frames[int(part.split("|", 1)[0])] = part.split("|", 1)[1]
    alloc = CP.NONE if alloc is None else alloc
    if not rel:
        return

    def arity(idx):
        ps, rs = m.types[m.ftype[idx]]
        return len(ps), len(rs)

    # The sections GuardSigs.v's `sigs_ok` reads the signatures from, once a module.
    secs = sections(m.bytes)
    print(f"SECTIONS | {' '.join(str(b) for b in secs.get(1, b''))} | {' '.join(str(b) for b in secs.get(2, b''))} | "
          f"{' '.join(str(b) for b in secs.get(3, b''))}")
    for pos in sorted(frames):
        if pos >= len(m.bodies):
            continue
        try:
            ins = W.instructions(m, pos)
        except W.Unread as e:
            print(f"UNREAD {pos} {e}")
            continue
        live = liveness(ins)
        calls = [j for j, x in enumerate(ins) if x.op in (0x10, 0x12) and x.imm in rel and live[j]]
        if not calls:
            continue
        sh = CP.Shape(ins)
        base = ins[0].at
        evs = events_of(frames[pos])
        at = {x.at - base: i for i, x in enumerate(ins)}
        win = {}
        for j in calls:
            win[j] = None
            if ins[j].op != 0x10:
                continue
            plain = CA.windows(ins, sh, base, j, alloc, arity)[0]
            if plain is None:
                continue
            run = CP.Run(ins, sh, at[plain[0][0]], j, alloc, arity=arity)
            win[j] = (plain[0], handed(run, run.stk[-1]), run.passed)   # (start byte, length), holders, calls passed
        arm = {}
        for j in calls:
            a = {}
            for o, e in sh.end.items():
                if ins[o].op == 0x04 and o < j < e:
                    el = sh.els.get(o)
                    a[o] = 0 if el is None or j < el else 1
            arm[j] = a

        def apart(p, q):
            # p before q: some `if` holds p in its first arm and q in its second
            return any(s == 0 and arm[q].get(o) == 1 for o, s in arm[p].items())

        def fits(j, e):
            if evs[e] is None:
                return True
            return win[j] is not None and any(stands(evs[e], h) for h in win[j][1])

        got = match(calls, len(evs), fits, apart)
        certs = []
        for j in calls:
            if j not in got:
                certs.append("?")
            elif evs[got[j]] is None:
                certs.append(f"F{got[j]}")
            else:
                h = sorted(h for h in win[j][1] if stands(evs[got[j]], h))[0]
                certs.append(f"N{got[j]}:{h}:{win[j][0][0]}")
        body = m.bytes[base:ins[-1].end]
        # the functions a window of a named certificate passes on its way: their signatures
        passed = set()
        for j in calls:
            if j in got and evs[got[j]] is not None:
                passed |= win[j][2]
        sigs = " ".join(f"{x}:{arity(x)[0]}:{arity(x)[1]}" for x in sorted(passed)) or "-"
        print(f"RELEASE {pos} {pos + m.nimp} {alloc} {len(got)}/{len(calls)} | {' '.join(str(r) for r in rel)} | "
              f"{' '.join('-' if n is None else str(n) for n in evs) or '-'} | {' '.join(certs)} | "
              f"{' '.join(str(b) for b in body)} | {sigs}")


if __name__ == "__main__":
    main()
