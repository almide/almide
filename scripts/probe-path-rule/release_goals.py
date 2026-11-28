#!/usr/bin/env python3
"""Turn cut_releases.py output into Rocq files, one per distinct statement.

  release_goals.py <work dir> <label>=<cut file> [<label>=<cut file>...]

Per `RELEASE` line whose every call was given an event: `Example c : release_ok [signatures]
<alloc> [release routines] [body] [events] [certificates] = true. Proof. vm_compute.
reflexivity. Qed.` A statement is written once (<work>/D_<n>.v) and shared by the frames that
state it.

The signatures a frame's windows use are not taken from the cutter: per cut file with any, one
more statement (<work>/S_<n>.v) has the kernel read them from the module's own type, import and
function sections, `sigs_ok [types] [imports] [funcs] [every signature the file's frames use] =
true` (GuardSigs.v). A frame is accepted only when both its statement and that one compile.

<work>/index.tsv has one line per frame with a live release call:

  <goal, or `-` for a frame with a call no event could be given> <label> <position> <function>
  <calls> <calls given an event> <the signatures' goal, or `-` when the frame uses none>
"""
import hashlib
import re
import sys

HEAD = ("From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardAcquire GuardRelease GuardSigs.\n"
        "From Stdlib Require Import ZArith List.\nImport ListNotations.\nOpen Scope Z_scope.\n\n")
NAMED = re.compile(r"^N(\d+):(L(\d+)|W(\d+)\.(\d+)|G(\d+)):(\d+)$")
FREE = re.compile(r"^F(\d+)$")
SIG = re.compile(r"^(\d+):(\d+):([01])$")


def holder(n):
    """A certificate's holder as GuardRelease.v spells it."""
    if n.group(3) is not None:
        return f"RLocal {n.group(3)}"
    if n.group(4) is not None:
        return f"RWord {n.group(4)} {n.group(5)}"
    return f"RGlobal {n.group(6)}"


def numbers(text):
    return all(b.isdigit() for b in text.split())


def table(sigs):
    return "; ".join(f"({x}, ({np}%nat, {'true' if nr else 'false'}))" for x, np, nr in sorted(sigs))


def main():
    work = sys.argv[1]
    rows, known, nsig = [], {}, 0
    for arg in sys.argv[2:]:
        label, path = arg.split("=", 1)
        secs, used, mine = None, set(), []
        for line in open(path, encoding="utf-8"):
            t = line.split()
            if not t or t[0] == "UNREAD":
                continue
            if t[0] == "SECTIONS" and line.count("|") == 3:
                _, ty, im, fn = line.split("|")
                if not (numbers(ty) and numbers(im) and numbers(fn)):
                    sys.exit(f"{path}: a SECTIONS line is not numbers")
                secs = (ty.split(), im.split(), fn.split())
                continue
            if t[0] != "RELEASE" or line.count("|") != 5:
                sys.exit(f"{path}: not a cutter line: {line.strip()[:80]}")
            head, rels, evs, certs, body, sg = line.split("|")
            _, pos, func, alloc, placed = head.split()
            got, calls = placed.split("/")
            cs = certs.split()
            if len(cs) != int(calls) or not numbers(body) or not numbers(rels) or not alloc.isdigit():
                sys.exit(f"{path}: a RELEASE line is not numbers")
            if "?" in cs:
                mine.append(["-", label, pos, func, calls, got, False])
                continue
            sigs = set()
            for s in sg.split():
                if s == "-":
                    continue
                g = SIG.match(s)
                if not g:
                    sys.exit(f"{path}: not a signature: {s}")
                sigs.add((int(g.group(1)), int(g.group(2)), int(g.group(3))))
            used |= sigs
            given = []
            for c in cs:
                n, f = NAMED.match(c), FREE.match(c)
                if n:
                    given.append(f"RNamed {n.group(1)}%nat ({holder(n)}) {n.group(7)}%nat")
                elif f:
                    given.append(f"RFree {f.group(1)}%nat")
                else:
                    sys.exit(f"{path}: not a certificate: {c}")
            events = []
            for e in evs.split():
                if e == "-":
                    events.append("None")
                elif e.isdigit():
                    events.append(f"Some {e}")
                else:
                    sys.exit(f"{path}: not an event: {e}")
            stated = (f"release_ok [{table(sigs)}] {alloc}\n  [{'; '.join(rels.split())}]\n  [{'; '.join(body.split())}]\n"
                      f"  [{'; '.join(events)}]\n  [{'; '.join(given)}]")
            key = hashlib.sha256(stated.encode()).hexdigest()
            if key not in known:
                known[key] = f"D_{len(known):05d}"
                with open(f"{work}/{known[key]}.v", "w", encoding="utf-8") as f:
                    f.write(HEAD + f"Example c : {stated} = true.\nProof. vm_compute. reflexivity. Qed.\n")
            mine.append([known[key], label, pos, func, calls, got, bool(sigs)])
        sgoal = "-"
        if used:
            if secs is None:
                sys.exit(f"{path}: signatures are used and the file has no SECTIONS line")
            sgoal = f"S_{nsig:05d}"
            nsig += 1
            with open(f"{work}/{sgoal}.v", "w", encoding="utf-8") as f:
                f.write(HEAD + f"Example c : sigs_ok\n  [{'; '.join(secs[0])}]\n  [{'; '.join(secs[1])}]\n"
                        f"  [{'; '.join(secs[2])}]\n  [{table(used)}] = true.\nProof. vm_compute. reflexivity. Qed.\n")
        for r in mine:
            rows.append(tuple(r[:6]) + (sgoal if r[6] else "-",))
    with open(f"{work}/index.tsv", "w", encoding="utf-8") as f:
        for r in rows:
            f.write("\t".join(r) + "\n")
    asked = sum(1 for r in rows if r[0] != "-")
    print(f"{len(rows)} frame(s) with a live release call ({sum(int(r[4]) for r in rows)} call(s)): {asked} written as "
          f"{len(known)} distinct statement(s), {len(rows) - asked} with a call no event could be given; "
          f"{sum(1 for r in rows if r[6] != '-')} frame(s) pass a call on a window's way "
          f"({nsig} statement(s) of the signatures)")


if __name__ == "__main__":
    main()
