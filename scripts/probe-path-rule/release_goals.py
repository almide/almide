#!/usr/bin/env python3
"""Turn cut_releases.py output into Rocq files, one per distinct statement.

  release_goals.py <work dir> <label>=<cut file> [<label>=<cut file>...]

Per `RELEASE` line whose every call was given an event: `Example c : release_ok <alloc>
[release routines] [body] [events] [certificates] = true. Proof. vm_compute. reflexivity. Qed.`
A statement is written once (<work>/D_<n>.v) and shared by the frames that state it.
<work>/index.tsv has one line per frame with a live release call:

  <goal, or `-` for a frame with a call no event could be given> <label> <position> <function>
  <calls> <calls given an event>
"""
import hashlib
import re
import sys

HEAD = ("From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardAcquire GuardRelease.\n"
        "From Stdlib Require Import ZArith List.\nImport ListNotations.\nOpen Scope Z_scope.\n\n")
NAMED = re.compile(r"^N(\d+):([LCG])(\d+):(\d+)$")
FREE = re.compile(r"^F(\d+)$")
HOLDER = {"L": "HLocal", "C": "HCell", "G": "HGlobal"}


def main():
    work = sys.argv[1]
    rows, known = [], {}
    for arg in sys.argv[2:]:
        label, path = arg.split("=", 1)
        for line in open(path, encoding="utf-8"):
            t = line.split()
            if not t or t[0] == "UNREAD":
                continue
            if t[0] != "RELEASE" or line.count("|") != 4:
                sys.exit(f"{path}: not a cutter line: {line.strip()[:80]}")
            head, rels, evs, certs, body = line.split("|")
            _, pos, func, alloc, placed = head.split()
            got, calls = placed.split("/")
            cs = certs.split()
            if len(cs) != int(calls) or not all(b.isdigit() for b in body.split()) \
               or not all(r.isdigit() for r in rels.split()) or not alloc.isdigit():
                sys.exit(f"{path}: a RELEASE line is not numbers")
            if "?" in cs:
                rows.append(("-", label, pos, func, calls, got))
                continue
            given = []
            for c in cs:
                n, f = NAMED.match(c), FREE.match(c)
                if n:
                    given.append(f"RNamed {n.group(1)}%nat ({HOLDER[n.group(2)]} {n.group(3)}) {n.group(4)}%nat")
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
            stated = (f"release_ok {alloc}\n  [{'; '.join(rels.split())}]\n  [{'; '.join(body.split())}]\n"
                      f"  [{'; '.join(events)}]\n  [{'; '.join(given)}]")
            key = hashlib.sha256(stated.encode()).hexdigest()
            if key not in known:
                known[key] = f"D_{len(known):05d}"
                with open(f"{work}/{known[key]}.v", "w", encoding="utf-8") as f:
                    f.write(HEAD + f"Example c : {stated} = true.\nProof. vm_compute. reflexivity. Qed.\n")
            rows.append((known[key], label, pos, func, calls, got))
    with open(f"{work}/index.tsv", "w", encoding="utf-8") as f:
        for r in rows:
            f.write("\t".join(r) + "\n")
    asked = sum(1 for r in rows if r[0] != "-")
    print(f"{len(rows)} frame(s) with a live release call ({sum(int(r[4]) for r in rows)} call(s)): {asked} written as "
          f"{len(known)} distinct statement(s), {len(rows) - asked} with a call no event could be given")


if __name__ == "__main__":
    main()
