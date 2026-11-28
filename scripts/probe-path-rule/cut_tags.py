#!/usr/bin/env python3
"""Propose, per access of a variant's field past the tag, a window that holds its tag test
(untrusted: it only proposes; proofs/GuardTag.v's `tags_ok` is evaluated by the kernel on what
this prints).

  cut_tags.py <module.wasm> <bundle> <anchors>

The bundle's `witness fields` body and the anchor file's `fields` line are read as
cut_fields.py reads them. An access `a<R> c<C> f<I>` of a variant R of more than one case with
I >= 1 is one this rule judges. For each, the longest run of bytes before it that GuardPath's
`pdec` reads is run as `prun` runs it, keeping the conditions the path passed; the access is
placed when one of them is `i32.load offset=12 (A) == C`, not zero, over the memory the access
reads, A being the access's own address.

Prints, per frame that has such an access,

  TAGS <position> <function> <placed>/<accesses> | <start byte>:<access byte>:<C>:<instruction> ... | <instructions not placed, or -> | <body bytes>
"""
import collections
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import wasm_read as W
import cut_paths as CP


class Run(CP.Run):
    """The symbolic run, keeping the conditions the path passed as GuardPath's `pstep` does:
    (True, c) an `if` entered, (False, c) its `else` arm entered, a `br_if` passed, or an
    aborting arm skipped."""

    def step(self, ins, sh, i, j, alloc):
        facts = self.__dict__.setdefault("facts", [])
        x = ins[i]
        if x.op == 0x0D and self.stk:
            facts.append((False, self.stk[-1]))
        elif x.op == 0x04 and self.stk:
            e = CP.aborting(ins, i)
            if e is not None and e < j:
                facts.append((False, self.stk[-1]))
            else:
                e, el = sh.end[i], sh.els.get(i)
                if e >= j:
                    facts.append((not (el is not None and el < j), self.stk[-1]))
        return super().step(ins, sh, i, j, alloc)


def num(tok, tag):
    if not tok.startswith(tag) or not tok[len(tag):].isdigit():
        raise ValueError(f"token `{tok}` is not {tag}<n>")
    return int(tok[len(tag):])


def variant_accesses(bundle, anchors):
    """(frame position, instruction, case) of every located access of a field past the tag."""
    body = groups = None
    lines = open(bundle, encoding="utf-8", errors="replace").read().split("\n")
    for i, l in enumerate(lines):
        if l.startswith("witness fields"):
            body = lines[i + 1] if i + 1 < len(lines) else ""
            break
    for l in open(anchors, encoding="utf-8"):
        if l == "fields\n" or l.startswith("fields "):
            groups = l.rstrip("\n")[len("fields"):].strip()
            break
    if body is None or groups is None:
        return []
    evs, grp = body.split(";"), groups.split(";")
    if len(evs) != len(grp):
        sys.exit(f"{len(evs)} event(s) in the witness, {len(grp)} group(s) in the anchor file")
    ncases = {}
    for e in evs:
        t = e.split()
        if t and t[0].startswith("L"):
            ncases[num(t[0], "L")] = num(t[2], "n")
    out = []
    for e, g in zip(evs, grp):
        t = e.split()
        if not t or not t[0].startswith("a"):
            continue
        r, c, i = num(t[0], "a"), num(t[1], "c"), num(t[2], "f")
        if r % 3 == 1 and ncases.get(r, 1) > 1 and i >= 1:
            for tok in g.split():
                if ":" in tok:
                    pos, ins = (int(x) for x in tok.split(":"))
                    out.append((pos, ins, c))
    return sorted(set(out))


def window(ins, sh, j, alloc):
    """(first instruction of the longest window that leaves the access its operands, the run
    of it), or None."""
    need = 2 if W.is_store(ins[j].op) else 1
    # a window may start outside a loop the access stands in: `tags_ok` gives the kernel
    # the bytes after the access too, to find where that loop ends
    us = CP.units(ins, sh, j, alloc, 400)
    for cut in range(len(us), 0, -1):
        depth, ok = 0, True
        for first, eff, nd in reversed(us[:cut]):
            if depth < nd:
                ok = False
                break
            depth += eff
        if ok and depth >= need:
            best = us[cut - 1][0]
            try:
                return best, Run(ins, sh, best, j, alloc), need
            except IndexError:
                return None
    return None


def says(t, mem, addr, c, depth=0):
    """The term not being zero says `load32(addr + 12) == c` over memory `mem` (GuardTag's
    `tag_says`): it is that test, or a pick between a value and zero (the AND a pattern test
    builds) whose picked value or condition says it."""
    if depth > 16:
        return False
    if t[0] == "B" and t[1] == 0x46:
        a, b = t[2], t[3]
        if a[0] == "M" and a[1] == mem and a[2] == 0x28 and a[3] == 12 and a[4] == addr and b == ("K", c):
            return True
    if t[0] == "S" and t[2] == ("K", 0):
        return says(t[1], mem, addr, c, depth + 1) or says(t[3], mem, addr, c, depth + 1)
    return False


def tested(run, need, c):
    addr = run.stk[-need]
    return any(positive and says(t, run.mem, addr, c) for positive, t in run.__dict__.get("facts", []))


def main():
    m = W.Module(sys.argv[1])
    accs = variant_accesses(sys.argv[2], sys.argv[3])
    alloc = CP.NONE
    for l in open(sys.argv[3], encoding="utf-8"):
        t = l.split()
        if t and t[0] == "alloc" and len(t) > 1 and t[1].isdigit():
            alloc = int(t[1])
    per = collections.defaultdict(list)
    for pos, j, c in accs:
        per[pos].append((j, c))
    for pos in sorted(per):
        if pos >= len(m.bodies):
            continue
        try:
            ins = W.instructions(m, pos)
        except W.Unread as e:
            print(f"UNREAD {pos} {e}")
            continue
        sh = CP.Shape(ins)
        base = ins[0].at
        certs, left = [], []
        for j, c in per[pos]:
            if j >= len(ins) or not (W.is_load(ins[j].op) or W.is_store(ins[j].op)):
                left.append(str(j))
                continue
            got = window(ins, sh, j, alloc)
            if got is None or not tested(got[1], got[2], c):
                left.append(str(j))
                continue
            certs.append(f"{ins[got[0]].at - base}:{ins[j].at - base}:{c}:{j}")
        body = m.bytes[base:ins[-1].end]
        print(f"TAGS {pos} {pos + m.nimp} {len(certs)}/{len(per[pos])} | {' '.join(certs) or '-'} | {' '.join(left) or '-'} | "
              f"{' '.join(str(b) for b in body)}")
    print(f"ALLOC {alloc}")


if __name__ == "__main__":
    main()
