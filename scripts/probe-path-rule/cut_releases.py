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

For every live call of a release routine, every run of at most WINDOW bytes before it that
GuardPath's `pdecs` reads (as far as this script can tell) is run as `prun` runs it, and what
the call is handed is compared with what each local holds there. A run may pass a call of
another function (that call takes its operands and assigns no local of this function), which
is how a value put aside before a call is still seen to be the holder's at the release. Calls
are matched to events: a named event takes a call handed what its name stands for, an unnamed
one any call; two calls may take the same event when no run goes through both as the rule
reads it -- they stand in the two arms of one `if`, or the earlier one is on a way out of the
function (`return`, `unreachable` or a tail call follows in its block, no branch and no block
between), the later one stands after the instruction that leaves, and no loop holds both; and
then, when the event names a local, no instruction between the two calls assigns that local
(GuardReleaseTree.v's `share_ok`, which asks the function's tree).

Prints, once a module,

  SECTIONS | <type section> | <import section> | <function section>

(the content of each: the kernel makes the table of signatures from them itself, GuardSigs.v's
`sigs_all`), and per frame with a live release call,

  RELEASE <position> <function> <allocator> <placed>/<calls> | <release routines> | <events> | <certificates> | <body bytes> | <refusal>

<events>: per event that may be a release, in the record's order, the number it names or
`-`; a MOVE of a local (`m<n>@a-b` / `h<n>@a-b`: the record gives it a stretch of instructions)
is `<n>@<first byte>-<last byte>`, the bytes its first and last instruction start at.
<certificates>: per call in the order the calls stand, `N<event>:<holder>:<start byte>`
(holder `L<local>`: what the local holds; `W<local>.<offset>`: the word at that offset of the
block the local holds, in the memory at the call; `G<global>`; the window is the shortest that
shows the holder), `F<event>` (an unnamed event), `M<event>` (a moved credit: the event is a
move, the call stands in its stretch, and the run from the stretch's first instruction to the
call hands it what the local held THERE; given only when no window shows a holder at the
call), or `?` (no event could be given). <refusal>:
for a frame with a `?`, calls (their numbers in the order the calls stand) no two of which
may share an event and that, by this script's count, may take fewer events than
they are: what GuardReleaseNone.v's `release_refused` is asked about (the kernel finds the
windows and the events itself); or `-`.
"""
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import wasm_read as W
import cut_paths as CP
import cut_acquires as CA
import cut_views as CV
import first_callees as FC

STOPS = (0x00, 0x0C, 0x0E, 0x0F, 0x12, 0x13)
# The longest window, in bytes, the frozen rule takes (GuardReleaseNone.v's `release_frame`
# and `release_refused` are given the same number by release_goals.py): one number for the
# acquire rule and this one.
WINDOW = CA.WINDOW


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


def moves_of(evs):
    """Beside `events_of`: per event, the stretch of instructions (first, last) the record gives
    it when it is a MOVE of a local (`m<n>@a-b`, `h<n>@a-b`), or None."""
    out = []
    for t in evs.split():
        if t[0] in "domhr":
            name, _, rng = t[1:].partition("@")
            a, _, b = rng.partition("-")
            ok = t[0] in "mh" and name.isdigit() and int(name) < CA.CELL_HOLDER and a.isdigit() and b.isdigit()
            out.append((int(a), int(b)) if ok else None)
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


def match_shared(calls, nev, fits, shares):
    """Each call one event; an event several calls only when every two of them may share it
    (`shares(earlier, later, event)`). Returns call -> event for the calls that got one.
    Events are tried in the record's order, a call that shares is added where it can be, and
    one call in the way is moved when it finds another event."""
    owner = {}

    def augment(a, seen):
        for e in range(nev):
            if e in seen or not fits(a, e):
                continue
            seen.add(e)
            took = owner.setdefault(e, [])
            blockers = [c for c in took if not shares(min(a, c), max(a, c), e)]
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


def match_alone_first(calls, nev, fits, shares, last):
    """The same question, asked in two steps. First every call an event of its OWN, as many
    calls as can be (an augmenting path a call; an event that names nothing -- `last(e)` -- is
    tried after the events that name the call's holder, so it is left for a call that can take
    nothing else). Then a call left over joins an event whose holders it may all share it
    with; or takes the event of a call that can itself join another's."""
    sys.setrecursionlimit(max(sys.getrecursionlimit(), 20000))
    order = sorted(range(nev), key=lambda e: (bool(last(e)), e))
    cand = {c: [e for e in order if fits(c, e)] for c in calls}
    own, has = {}, {}

    def place(c, seen):
        for e in cand[c]:
            if e in seen:
                continue
            seen.add(e)
            if e not in own or place(own[e], seen):
                own[e], has[c] = c, e
                return True
        return False

    for c in sorted(calls, key=lambda c: (len(cand[c]), c)):
        place(c, set())
    group = {e: [c] for e, c in own.items()}

    def joins(u, e):
        return e in group and all(shares(min(u, c), max(u, c), e) for c in group[e])

    for u in [c for c in calls if c not in has]:
        e = next((e for e in cand[u] if joins(u, e)), None)
        if e is not None:
            group[e].append(u)
            has[u] = e
            continue
        for e in cand[u]:
            if e not in group or len(group[e]) != 1:
                continue
            d = group[e][0]
            e2 = next((x for x in cand[d] if x != e and joins(d, x)), None)
            if e2 is not None:
                group[e2].append(d)
                has[d] = e2
                group[e] = [u]
                has[u] = e
                break
    return has


def match(calls, nev, fits, shares, last=None):
    """Whichever of the two ways gives more calls an event (neither is a search of every
    assignment; the certificates are checked by the kernel, whoever found them)."""
    a = match_shared(calls, nev, fits, shares)
    if last is None or len(a) == len(calls):
        return a
    b = match_alone_first(calls, nev, fits, shares, last)
    return b if len(b) > len(a) else a


def views(ins, sh, j, alloc, arity):
    """Every window of at most WINDOW bytes the units before call j make, nearest first:
    (first instruction, holders the call is handed by that window)."""
    us = CP.units(ins, sh, j, alloc, 200, arity)
    # the window does not start outside a loop the call stands in
    for n, (first, _, _) in enumerate(us):
        if ins[first].op == 0x03 and sh.end.get(first, -1) >= j:
            us = us[:n]
            break
    out = []
    for cut in range(1, len(us) + 1):
        s = us[cut - 1][0]
        if ins[j].end - ins[s].at > WINDOW:
            break
        depth, ok = 0, True
        for _, eff, need in reversed(us[:cut]):
            if depth < need:
                ok = False
                break
            depth += eff
        if not ok or depth < 1:
            continue
        run = CP.Run(ins, sh, s, j, alloc, arity=arity)
        if run.stk:
            out.append((s, handed(run, run.stk[-1])))
    return out


def violator(calls, nev, fits, apart, got):
    """Calls no two of which are apart (the rule gives them different events) that may take
    fewer events than they are, or None. Grown from a call that got no event: the calls that
    hold the events it may take, and theirs."""
    # the plainest refusal: more calls that need events of their own than the record has
    # events (whatever the kernel's windows show, they can take no more than all of them)
    alone = []
    for c in calls:
        if all(not apart(d, c) for d in alone):
            alone.append(c)
    if nev < len(alone):
        return alone
    owner = {}
    for c, e in got.items():
        owner.setdefault(e, []).append(c)
    for u in calls:
        if u in got:
            continue
        group, events, grew = [u], set(), True
        while grew:
            grew = False
            for a in list(group):
                for e in range(nev):
                    if e in events or not fits(a, e):
                        continue
                    events.add(e)
                    grew = True
                    for c in owner.get(e, []):
                        if c not in group and all(not apart(min(c, d), max(c, d)) for d in group):
                            group.append(c)
        if len(events) < len(group):
            return sorted(group)
    return None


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

    # The sections GuardSigs.v's `sigs_all` makes the table of signatures from, once a module.
    secs = sections(m.bytes)
    print(f"SECTIONS | {' '.join(str(b) for b in secs.get(1, b''))} | {' '.join(str(b) for b in secs.get(2, b''))} | "
          f"{' '.join(str(b) for b in secs.get(3, b''))}")
    def cut(pos, arity, ins=None, raw=None, record=None):
        """The frame at `pos`, its calls read with the signatures `arity` gives: None for a frame
        with no live release call, else (placed, calls, events, certificates, body, refusal).
        `ins`, `raw`, `record`: the frame's instructions, the module's bytes and the frame's
        record when they are not the module's own (a rewriting of the body, byte for byte)."""
        ins = W.instructions(m, pos) if ins is None else ins
        raw = m.bytes if raw is None else raw
        record = frames[pos] if record is None else record
        live = liveness(ins)
        calls = [j for j, x in enumerate(ins) if x.op in (0x10, 0x12) and x.imm in rel and live[j]]
        if not calls:
            return None
        sh = CP.Shape(ins)
        base = ins[0].at
        evs = events_of(record)
        mvs = moves_of(record)
        at = {x.at - base: i for i, x in enumerate(ins)}
        win = {j: views(ins, sh, j, alloc, arity) if ins[j].op == 0x10 else [] for j in calls}
        arm = {}
        for j in calls:
            a = {}
            for o, e in sh.end.items():
                if ins[o].op == 0x04 and o < j < e:
                    el = sh.els.get(o)
                    a[o] = 0 if el is None or j < el else 1
            arm[j] = a

        def exit_at(p):
            # As GuardRelease.v's `exit_at`: from p on, the instructions of its block come to
            # `return`, `unreachable` or a tail call with no branch and no block between;
            # the instruction that leaves, or None.
            for k in range(p, len(ins)):
                if ins[k].op in (0x00, 0x0F, 0x12, 0x13):
                    return k
                if ins[k].op in (0x02, 0x03, 0x04, 0x05, 0x0B, 0x0C, 0x0D, 0x0E):
                    return None
            return None

        def apart(p, q):
            # p before q: some `if` holds p in its first arm and q in its second; or p is on a
            # way out of the function that is left BEFORE q (a q up to the instruction that
            # leaves is on the same way: two releases of one run) and no loop holds both
            # (GuardRelease.v's `apart`)
            if any(s == 0 and arm[q].get(o) == 1 for o, s in arm[p].items()):
                return True
            x = exit_at(p)
            return x is not None and x < q and not any(ins[o].op == 0x03 and o < p and q < e for o, e in sh.end.items())

        def shares(p, q, e):
            # May the two calls take event e together (GuardReleaseTree.v's `share_ok`)? Apart;
            # and when that is only by a way out and the event names a local, no instruction
            # between the two assigns that local (the later call would release another value
            # under the same name).
            if any(s == 0 and arm[q].get(o) == 1 for o, s in arm[p].items()):
                return True
            if not apart(p, q):
                return False
            n = evs[e]
            if n is None or n >= CA.CELL_HOLDER:
                return True
            return not any(x.op in (0x21, 0x22) and x.imm == n for x in ins[p + 1:q])

        memo = {}

        def moved(j, e):
            # GuardRelease.v's `moved_ok1`: event e is a move of a local over instructions
            # a..b, call j stands there, and the run of the instructions from a to the call
            # leaves on top what the local held at a.
            if (j, e) not in memo:
                ok = False
                mv = mvs[e]
                if mv is not None and mv[0] <= j <= mv[1] and mv[1] < len(ins) and ins[j].op == 0x10:
                    us = CP.units(ins, sh, j, alloc, 4000, arity)
                    firsts = [u[0] for u in us]
                    if mv[0] in firsts:
                        depth, fine = 0, True
                        for _, eff, need in reversed(us[:firsts.index(mv[0]) + 1]):
                            if depth < need:
                                fine = False
                                break
                            depth += eff
                        if fine and depth >= 1:
                            run = CP.Run(ins, sh, mv[0], j, alloc, arity=arity)
                            ok = bool(run.stk) and run.stk[-1] == ("L", evs[e])
                memo[(j, e)] = ok
            return memo[(j, e)]

        def shown(j, e):
            return any(stands(evs[e], h) for _, hs in win[j] for h in hs)

        def fits(j, e):
            if evs[e] is None:
                return True
            return shown(j, e) or moved(j, e)

        got = match(calls, len(evs), fits, shares, last=lambda e: evs[e] is None)
        certs = []
        for j in calls:
            if j not in got:
                certs.append("?")
            elif evs[got[j]] is None:
                certs.append(f"F{got[j]}")
            elif shown(j, got[j]):
                # the shortest window that shows a holder the event's name stands for
                s, hs = next((s, hs) for s, hs in win[j] if any(stands(evs[got[j]], h) for h in hs))
                h = sorted(h for h in hs if stands(evs[got[j]], h))[0]
                certs.append(f"N{got[j]}:{h}:{ins[s].at - base}")
            else:
                certs.append(f"M{got[j]}")
        refusal = "-"
        if len(got) < len(calls):
            xs = violator(calls, len(evs), fits, apart, got)
            if xs:
                refusal = " ".join(str(calls.index(j)) for j in xs)
        body = raw[base:ins[-1].end]

        def event(e):
            # a move is printed with its stretch in bytes (those its first and last instruction start at)
            if evs[e] is None:
                return "-"
            mv = mvs[e]
            if mv is None or mv[1] >= len(ins) or mv[0] > mv[1]:
                return str(evs[e])
            return f"{evs[e]}@{ins[mv[0]].at - base}-{ins[mv[1]].at - base}"

        return (len(got), len(calls), " ".join(event(e) for e in range(len(evs))) or "-", " ".join(certs),
                " ".join(str(b) for b in body), refusal)

    # `--first`: a frame the cut leaves a call of with no event is cut once more with every call
    # of a function that hands back its first parameter (first_callees.py) read as taking one
    # operand less and leaving nothing: proofs/GuardCalleeFirst.v's `tfirst`.
    first = FC.first_set(m) if "--first" in sys.argv[3:] else {}
    as_local = "--global" in sys.argv[3:]
    rebs, gasked = None, set()

    def arity_first(idx):
        np_, nr = arity(idx)
        return (np_ - 1, 0) if idx in first else (np_, nr)

    rels = " ".join(str(r) for r in rel)
    asked = set()
    fns_out = []

    def print_fns():
        # Every function body this reader reads, once a module: what the kernel checks the
        # callees' facts on (proofs/GuardFrameExec.v's `firsts_ok`, `closed_trees`).
        if fns_out:
            return
        fns_out.append(True)
        for k in range(len(m.bodies)):
            try:
                fins = W.instructions(m, k)
            except W.Unread:
                continue
            print(f"FNG {k + m.nimp} | {' '.join(str(b) for b in m.bytes[fins[0].at:fins[-1].end])}")

    for pos in sorted(frames):
        if pos >= len(m.bodies):
            continue
        try:
            got = cut(pos, arity)
        except W.Unread as e:
            print(f"UNREAD {pos} {e}")
            continue
        if got is None:
            continue
        placed, ncalls, events, certs, body, refusal = got
        print(f"RELEASE {pos} {pos + m.nimp} {alloc} {placed}/{ncalls} | {rels} | {events} | {certs} | {body} | {refusal}")
        if placed == ncalls:
            continue
        ins0 = W.instructions(m, pos)
        callees = sorted({x.imm for x in ins0 if x.op == 0x10 and x.imm in first})
        if callees:
            placed2, _, events2, certs2, body2, _ = cut(pos, arity_first)
            if placed2 == ncalls:
                if not asked:
                    tsec, fsec = FC.tables(m, first)
                    print(f"SECTIONSF | {' '.join(str(b) for b in tsec)} | {' '.join(str(b) for b in secs.get(2, b''))} | "
                          f"{' '.join(str(b) for b in fsec)} | {' '.join(str(f) for f in sorted(first))}")
                for f in callees:
                    if f not in asked:
                        asked.add(f)
                        cins = W.instructions(m, f - m.nimp)
                        print(f"CALLEE {f} {first[f]} | {' '.join(str(b) for b in m.bytes[cins[0].at:cins[-1].end])}")
                print_fns()
                print(f"RELEASEF {pos} {pos + m.nimp} {alloc} {placed2}/{ncalls} | {rels} | {events2} | {certs2} | {body2} | "
                      f"{' '.join(str(f) for f in callees)}")
                continue
        if not as_local:
            continue
        # `--global`: a global the record names, read as a local no instruction of the body names
        # (proofs/GuardGlobalLocal.v's `tglob`): `global.get g` as `local.get L`, `global.set g` as
        # `local.set L`, each at its byte, and the record's name of the global as L. The calls are
        # then not seen to forget what the global holds, which is true of a run in which no call
        # assigns it (the theorem's premise).
        names = [n for n in events_of(frames[pos]) if n is not None]
        named = {x.imm for x in ins0 if x.op in (0x20, 0x21, 0x22)} | set(names)
        for gl in sorted({n - CA.GLOBAL_HOLDER for n in names if n >= CA.GLOBAL_HOLDER}):
            width = len(FC.uleb_bytes(gl))
            lo, hi = (0, 128) if width == 1 else (1 << (7 * (width - 1)), 1 << (7 * width))
            loc = next((x for x in range(lo, hi) if x not in named), None)
            if loc is None or any(x.op in (0x23, 0x24) and x.imm == gl and x.end - x.at != 1 + width for x in ins0):
                continue
            raw, ins1 = bytearray(m.bytes), []
            for x in ins0:
                if x.op in (0x23, 0x24) and x.imm == gl:
                    op = 0x20 if x.op == 0x23 else 0x21
                    raw[x.at] = op
                    raw[x.at + 1:x.end] = bytes(FC.uleb_bytes(loc))
                    ins1.append(W.Ins(x.at, x.end, op, None, loc))
                else:
                    ins1.append(x)
            record = " ".join(t[0] + str(loc) if t[1:] == str(gl + CA.GLOBAL_HOLDER) else t for t in frames[pos].split())
            got3 = cut(pos, arity, ins=ins1, raw=bytes(raw), record=record)
            if got3 is None or got3[0] < ncalls:
                continue
            # Who may assign the global, as cut_views.py reads it: the kernel checks the list
            # against the tree of every body (proofs/GuardFrameExec.v's `closed_trees`) and that
            # no call of this body is of a listed function (`no_rebind_call`).
            if rebs is None:
                try:
                    rebs = CV.rebinders(m)
                except (SystemExit, W.Unread):
                    rebs = False
            if rebs is False:
                continue
            w, table, bodies = rebs
            print_fns()
            if gl not in gasked:
                gasked.add(gl)
                reb = sorted(f for f in w if gl in w[f])
                ind = any(t in reb for t in table)
                print(f"GLOBALG {gl} {1 if ind else 0} | {' '.join(str(f) for f in reb) or '-'} | "
                      f"{' '.join(str(t) for t in table) or '-'}")
            print(f"RELEASEG {pos} {pos + m.nimp} {alloc} {got3[0]}/{ncalls} | {rels} | {got3[2]} | {got3[3]} | {got3[4]} | "
                  f"{gl} {loc} | {events} | {body}")
            break


if __name__ == "__main__":
    main()
