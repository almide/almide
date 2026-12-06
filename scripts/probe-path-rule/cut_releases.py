#!/usr/bin/env python3
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import wasm_read as W
import cut_paths as CP
import cut_acquires as CA

STOPS = (0x00, 0x0C, 0x0E, 0x0F, 0x12, 0x13)
WINDOW = CA.WINDOW


def liveness(ins):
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
    out, p = {}, 8
    while p < len(b):
        sid = b[p]
        size, p = W.uleb(b, p + 1)
        out.setdefault(sid, b[p:p + size])
        p += size
    return out


def events_of(evs):
    out = []
    for t in evs.split():
        if t[0] in "domhr":
            name = t[1:].split("@")[0]
            out.append(int(name) if name.isdigit() else None)
    return out


def handed(run, top):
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
    if n >= CA.GLOBAL_HOLDER:
        return h == f"G{n - CA.GLOBAL_HOLDER}"
    if n >= CA.CELL_HOLDER:
        return h == f"W{n - CA.CELL_HOLDER}.12"
    if h == f"L{n}":
        return True
    return h.startswith(f"W{n}.") and int(h.split(".")[1]) >= 12


def match(calls, nev, fits, apart):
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


def views(ins, sh, j, alloc, arity):
    us = CP.units(ins, sh, j, alloc, 200, arity)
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
        win = {j: views(ins, sh, j, alloc, arity) if ins[j].op == 0x10 else [] for j in calls}
        arm = {}
        for j in calls:
            a = {}
            for o, e in sh.end.items():
                if ins[o].op == 0x04 and o < j < e:
                    el = sh.els.get(o)
                    a[o] = 0 if el is None or j < el else 1
            arm[j] = a

        def apart(p, q):
            return any(s == 0 and arm[q].get(o) == 1 for o, s in arm[p].items())

        def fits(j, e):
            if evs[e] is None:
                return True
            return any(stands(evs[e], h) for _, hs in win[j] for h in hs)

        got = match(calls, len(evs), fits, apart)
        certs = []
        for j in calls:
            if j not in got:
                certs.append("?")
            elif evs[got[j]] is None:
                certs.append(f"F{got[j]}")
            else:
                s, hs = next((s, hs) for s, hs in win[j] if any(stands(evs[got[j]], h) for h in hs))
                h = sorted(h for h in hs if stands(evs[got[j]], h))[0]
                certs.append(f"N{got[j]}:{h}:{ins[s].at - base}")
        refusal = "-"
        if len(got) < len(calls):
            xs = violator(calls, len(evs), fits, apart, got)
            if xs:
                refusal = " ".join(str(calls.index(j)) for j in xs)
        body = m.bytes[base:ins[-1].end]
        print(f"RELEASE {pos} {pos + m.nimp} {alloc} {len(got)}/{len(calls)} | {' '.join(str(r) for r in rel)} | "
              f"{' '.join('-' if n is None else str(n) for n in evs) or '-'} | {' '.join(certs)} | "
              f"{' '.join(str(b) for b in body)} | {refusal}")


if __name__ == "__main__":
    main()
