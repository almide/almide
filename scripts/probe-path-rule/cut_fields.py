#!/usr/bin/env python3
"""Per frame, the instructions the FIELDS witness locates, each with the numbers of its layout
(untrusted: it only reads and proposes; proofs/GuardField.v's `fields_ok` is evaluated by the
kernel on what this prints).

  cut_fields.py <module.wasm> <bundle> <anchors>

The bundle's `witness fields` body is `;`-separated events: `L<R> c<C> n<N> z<Z> (o<O> w<W>)*` a
layout (record, case C of a variant of N cases, or tuple R: payload size Z, each field's offset
and width), `k<R> c<C> s<I>...` a construction site and the fields it stores, `a<R> c<C> f<I>` an
access of field I, `t<R>` a read of a variant's tag word. The anchor file's `fields` line has one
`;`-separated group per event: `-` for a layout; for a site, the block's binding and then one
`<frame position>:<instruction>` per stored field; for an access or a tag read, its instruction.

Prints, per frame that has a located store, access or tag read,

  FIELDS <position> <function> <count> | <byte>:<o>:<w>:<z>:<kind>:<instruction> ... | <body bytes>

<byte> being where the instruction starts in the body, <instruction> its number among the
function's instructions, and <kind> one of `s` (a site's field
store), `a` (an access of a record's, a tuple's or a one-case variant's field, or of a variant's
tag word), `v` (an access of a variant's field past the tag: that it runs only under its tag
test is NOT judged by `fields_ok`), `t` (a tag read). An event that cannot be stated is

  MISS <position> <instruction> <why>
"""
import collections
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import wasm_read as W


def num(tok, tag):
    if not tok.startswith(tag) or not tok[len(tag):].isdigit():
        raise ValueError(f"token `{tok}` is not {tag}<n>")
    return int(tok[len(tag):])


def main():
    m = W.Module(sys.argv[1])
    body = None
    lines = open(sys.argv[2], encoding="utf-8", errors="replace").read().split("\n")
    for i, l in enumerate(lines):
        if l.startswith("witness fields"):
            body = lines[i + 1] if i + 1 < len(lines) else ""
            break
    groups = None
    for l in open(sys.argv[3], encoding="utf-8"):
        if l == "fields\n" or l.startswith("fields "):
            groups = l.rstrip("\n")[len("fields"):].strip()
            break
    if body is None or groups is None:
        return
    evs, grp = body.split(";"), groups.split(";")
    if len(evs) != len(grp):
        sys.exit(f"{len(evs)} event(s) in the witness, {len(grp)} group(s) in the anchor file")
    layouts, cases, ncases = {}, collections.defaultdict(list), {}
    for e in evs:
        t = e.split()
        if t and t[0].startswith("L"):
            r, c, n, z = num(t[0], "L"), num(t[1], "c"), num(t[2], "n"), num(t[3], "z")
            fs = [(num(t[i], "o"), num(t[i + 1], "w")) for i in range(4, len(t), 2)]
            layouts[(r, c)] = (z, fs)
            cases[r].append(z)
            ncases[r] = n
    per = collections.defaultdict(list)
    miss = []

    def place(tok, o, w, z, kind):
        pos, ins = (int(x) for x in tok.split(":"))
        per[pos].append((ins, o, w, z, kind))

    for e, g in zip(evs, grp):
        t = e.split()
        toks = [x for x in g.split() if x != "-"]
        if not t or t[0].startswith("L"):
            continue
        try:
            if t[0].startswith("k"):
                r, c = num(t[0], "k"), num(t[1], "c")
                z, fs = layouts[(r, c)]
                stored = [num(x, "s") for x in t[2:]]
                for i, tok in zip(stored, toks[1:]):
                    place(tok, fs[i][0], fs[i][1], z, "s")
                if len(stored) != len(toks) - 1 and toks:
                    miss.append((toks[0], f"site with {len(stored)} field(s) and {len(toks) - 1} store anchor(s)"))
            elif t[0].startswith("a"):
                r, c, i = num(t[0], "a"), num(t[1], "c"), num(t[2], "f")
                z, fs = layouts[(r, c)]
                past_tag = r % 3 == 1 and ncases.get(r, 1) > 1 and i >= 1
                for tok in toks:
                    place(tok, fs[i][0], fs[i][1], z, "v" if past_tag else "a")
            elif t[0].startswith("t"):
                r = num(t[0], "t")
                for tok in toks:
                    place(tok, 0, 4, min(cases[r]), "t")
        except (KeyError, IndexError, ValueError) as err:
            for tok in toks:
                miss.append((tok, f"event `{e[:40]}`: {type(err).__name__} {err}"))
    for tok, why in miss:
        pos, ins = tok.split(":") if ":" in tok else (tok, "-")
        print(f"MISS {pos} {ins} {why}")
    for pos in sorted(per):
        if pos >= len(m.bodies):
            print(f"MISS {pos} - no such function")
            continue
        try:
            ins = W.instructions(m, pos)
        except W.Unread as e:
            print(f"MISS {pos} - unread {e}")
            continue
        base = ins[0].at
        certs = []
        for j, o, w, z, kind in sorted(set(per[pos])):
            if j >= len(ins):
                print(f"MISS {pos} {j} instruction out of range")
                continue
            certs.append(f"{ins[j].at - base}:{o}:{w}:{z}:{kind}:{j}")
        if not certs:
            continue
        bs = m.bytes[base:ins[-1].end]
        print(f"FIELDS {pos} {pos + m.nimp} {len(certs)} | {' '.join(certs)} | {' '.join(str(b) for b in bs)}")


if __name__ == "__main__":
    main()
