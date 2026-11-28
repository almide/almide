#!/usr/bin/env python3
"""A PREVIEW, not a verdict and not the kernel's: what would two readings of a frame's ownership
record against its shipped calls say, before either is written as a rule the kernel judges?

  release_preview.py <module.wasm> <anchors> [--frames]

For each frame of the anchor file's `rc` line:

  releases   every live call of a release routine (`rcfns`, all but the first) must take a
             recorded event of a kind that may be a release (`d`, `o`, `m`, `h`, `r`): a named
             event only when the call's operand is held by the local it names, an unnamed one
             freely; two calls in the two arms of one `if` may take the same event. Counted:
             the calls left with no event. (A release the record does not hold is one the
             proven ownership checker never judged.)
  shares     every named event that takes a share (`a<n>`, `s<n>`) must take a live call of
             the rc_inc routine whose operand its local holds; two events in two arms of one
             recorded alternative may take the same call. Counted: the events left with no
             call. (The kernel's acquire rule judges the `a` events with windows of its own;
             this reading adds the share-outs, `s`.)

An operand's holders are read from the longest run of bytes before the call that
cut_paths.py reads (cut_acquires.py's `holders`). Prints

  TOTAL <frames> <release calls> <release calls left> <share events> <share events left>

and with --frames one line per frame that leaves something.
"""
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import wasm_read as W
import cut_paths as CP
import cut_acquires as CA


def liveness(ins):
    """False for an instruction after an unconditional branch, a return or `unreachable` in
    its block (to that block's `else` or `end`)."""
    live, dead = [True] * len(ins), [False]
    for i, x in enumerate(ins):
        if x.op in (0x02, 0x03, 0x04):
            live[i] = not dead[-1]
            dead.append(dead[-1])
        elif x.op == 0x05:
            dead[-1] = dead[-2] if len(dead) > 1 else False
            live[i] = not dead[-1]
        elif x.op == 0x0B:
            if len(dead) > 1:
                dead.pop()
            live[i] = not dead[-1]
        else:
            live[i] = not dead[-1]
            if x.op in (0x0C, 0x0F, 0x00, 0x0E):
                dead[-1] = True
    return live


def match(left, right, fits, may_share):
    """A matching of `left` nodes into `right` nodes (each left node takes one right node; a
    right node holds several left nodes only when `may_share` holds for every two of them).
    Returns the left nodes that got none."""
    owner = {}

    def augment(a, seen):
        for b in right:
            if b in seen or not fits(a, b):
                continue
            seen.add(b)
            took = owner.setdefault(b, [])
            blockers = [c for c in took if not may_share(a, c)]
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

    order = sorted(left, key=lambda a: sum(1 for b in right if fits(a, b)))
    return [a for a in order if not augment(a, set())]


def main():
    wasm, anchors = sys.argv[1], sys.argv[2]
    per_frame = "--frames" in sys.argv
    m = W.Module(wasm)
    inc, rel, alloc, frames = None, set(), None, {}
    for line in open(anchors, encoding="utf-8"):
        t = line.rstrip("\n").split(" ", 1)
        rest = t[1] if len(t) > 1 else ""
        if t[0] == "rcfns" and rest.split():
            first = rest.split()[0]
            inc = int(first) if first.isdigit() else None
            rel = {int(x) for x in rest.split()[1:] if x.isdigit()}
        elif t[0] == "alloc" and rest.split() and rest.split()[0].isdigit():
            alloc = int(rest.split()[0])
        elif t[0] == "rc" and rest:
            for part in rest.split(";"):
                if "|" in part and part.split("|", 1)[0].strip().isdigit():
                    frames[int(part.split("|", 1)[0])] = part.split("|", 1)[1]
    if alloc is None:
        alloc = CP.NONE
    tot = [0, 0, 0, 0, 0]
    for pos, evs in sorted(frames.items()):
        try:
            ins = W.instructions(m, pos)
        except W.Unread:
            continue
        sh = CP.Shape(ins)
        live = liveness(ins)
        rcalls = [j for j, x in enumerate(ins) if x.op == 0x10 and x.imm in rel and live[j]]
        icalls = [j for j, x in enumerate(ins) if x.op == 0x10 and x.imm == inc and live[j]]
        # the record: events with the alternatives they stand in
        revents, sevents, stack, group = [], [], [], 0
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
            elif t.startswith("^"):
                continue
            else:
                name = t[1:].split("@")[0]
                n = int(name) if name.isdigit() else None
                path = tuple((g, a) for g, a in stack)
                if t[0] in "domhr":
                    revents.append((len(revents), t[0], n, path))
                elif t[0] in "as" and n is not None:
                    sevents.append((len(sevents), t[0], n, path))
        hold = {}
        for j in rcalls + icalls:
            hs = set()
            best = CA.start_of(CP.units(ins, sh, j, alloc, 200))
            if best is not None:
                try:
                    run = CP.Run(ins, sh, best, j, alloc)
                    if run.stk:
                        hs = CA.holders(run, run.stk[-1])
                except IndexError:
                    pass
            hold[j] = hs
        arm = {}
        for j in rcalls + icalls:
            a = {}
            for o, e in sh.end.items():
                if ins[o].op == 0x04 and o < j < e:
                    el = sh.els.get(o)
                    a[o] = 0 if el is None or j < el else 1
            arm[j] = a

        def calls_apart(a, b):
            return any(o in arm[b] and arm[b][o] != s for o, s in arm[a].items())

        def events_apart(a, b):
            return CA.exclusive(a[3], b[3])

        rleft = match(rcalls, revents, lambda j, e: e[2] is None or bool(CA.wanted(e[2]) & hold[j]), calls_apart)
        sleft = match(sevents, icalls, lambda e, j: bool(CA.wanted(e[2]) & hold[j]), events_apart)
        tot[0] += 1
        tot[1] += len(rcalls)
        tot[2] += len(rleft)
        tot[3] += len(sevents)
        tot[4] += len(sleft)
        if per_frame and (rleft or sleft):
            print(f"FRAME {pos}: release calls left {['@%d on %s' % (j, sorted(hold[j])) for j in rleft]}; "
                  f"share events left {['%s%d' % (e[1], e[2]) for e in sleft]}")
    print("TOTAL " + " ".join(str(x) for x in tot))


if __name__ == "__main__":
    main()
