#!/usr/bin/env python3
"""Turn cut_releases.py output into Rocq files, one per distinct statement.

  release_goals.py <work dir> <label>=<cut file> [<label>=<cut file>...]

Both statements are about one rule: the table of signatures is the one the kernel makes from
the module's type, import and function sections, and every window is within W bytes
(cut_releases.WINDOW).

Per `RELEASE` line whose every call was given an event (<work>/D_<n>.v): GuardReleaseTree.v's
frame, which is GuardReleaseNone.v's `release_frame` and, for every two calls the certificates
give one event, the answer of the function's TREE that they are apart (GuardApart.v's theorem
about every run),

  Example c : release_frame_t [moves] W [types] [imports] [funcs] <alloc> [release routines] [body]
                              [events] [certificates] = true.

([moves]: per event, the stretch of the body the record gives it when it is a move of a local;
empty when the frame has none.)

Per `RELEASE` line with a call no event could be given and a refusal (<work>/N_<n>.v): the
kernel finds every window and every event the listed calls may take, and is asked whether they
are fewer than the calls,

  Example c : release_refused [moves] W [types] [imports] [funcs] <alloc> [release routines] [body]
                              [events] [calls] = true.

(`release_refused_sound`: then no certificates at all make `release_frame` accept the frame;
GuardReleaseTree.v's `release_refused_t`: nor `release_frame_t`.)
A statement is written once and shared by the frames that state it.

Beside each, the same question put to the rule that reads the function's TREE alone
(GuardReleaseTreeNone.v), in <work>/TD_<n>.v and <work>/TN_<n>.v:

  Example c : release_tree_frame   <the same frame> [certificates] = true.
  Example c : release_tree_refused <the same frame> [calls] = true.

(`release_tree_frame_sound`: in every run of the tree the kernel reads for the body, each call
is handed what its certificate says; `release_tree_refused_sound`: the kernel read a tree, and
no certificates make the tree's rule accept.) The caller decides whether to ask them.

<work>/index.tsv has one line per frame with a live release call:

  <goal: D_<n>, N_<n>, or `-` for a frame with neither> <label> <position> <function> <calls>
  <calls given an event>
"""
import hashlib
import os
import re
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import cut_releases as CR

HEAD = ("From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardAcquire GuardRelease GuardSigs GuardReleaseNone\n"
        "  GuardReleaseTree.\n"
        "From Stdlib Require Import ZArith List.\nImport ListNotations.\nOpen Scope Z_scope.\n\n")
TREE_HEAD = HEAD.replace("  GuardReleaseTree.\n", "  GuardReleaseTree GuardReleaseTreeNone.\n")
ON_TREE = {"release_refused": "release_tree_refused", "release_frame_t": "release_tree_frame"}
NAMED = re.compile(r"^N(\d+):(L(\d+)|W(\d+)\.(\d+)|G(\d+)):(\d+)$")
FREE = re.compile(r"^F(\d+)$")
MOVED = re.compile(r"^M(\d+)$")
MOVE = re.compile(r"^(\d+)@(\d+)-(\d+)$")


def holder(n):
    """A certificate's holder as GuardRelease.v spells it."""
    if n.group(3) is not None:
        return f"RLocal {n.group(3)}"
    if n.group(4) is not None:
        return f"RWord {n.group(4)} {n.group(5)}"
    return f"RGlobal {n.group(6)}"


def numbers(text):
    return all(b.isdigit() for b in text.split())


def main():
    work = sys.argv[1]
    rows, known, count = [], {}, {"D": 0, "N": 0}
    for arg in sys.argv[2:]:
        label, path = arg.split("=", 1)
        secs = None
        for line in open(path, encoding="utf-8"):
            t = line.split()
            if not t or t[0] == "UNREAD":
                continue
            if t[0] == "SECTIONS" and line.count("|") == 3:
                _, ty, im, fn = line.split("|")
                if not (numbers(ty) and numbers(im) and numbers(fn)):
                    sys.exit(f"{path}: a SECTIONS line is not numbers")
                secs = "\n  ".join(f"[{'; '.join(x.split())}]" for x in (ty, im, fn))
                continue
            if t[0] != "RELEASE" or line.count("|") != 5:
                sys.exit(f"{path}: not a cutter line: {line.strip()[:80]}")
            if secs is None:
                sys.exit(f"{path}: a RELEASE line before the SECTIONS line")
            head, rels, evs, certs, body, refusal = line.split("|")
            _, pos, func, alloc, placed = head.split()
            got, calls = placed.split("/")
            cs = certs.split()
            if len(cs) != int(calls) or not numbers(body) or not numbers(rels) or not alloc.isdigit():
                sys.exit(f"{path}: a RELEASE line is not numbers")
            # An event: `-`, the number it names, or `<number>@<first byte>-<last byte>` (a move
            # of that local over a stretch of the body: the stretch goes in the list of moves).
            events, moves = [], []
            for e in evs.split():
                mv = MOVE.match(e)
                if e == "-":
                    events.append("None")
                    moves.append("None")
                elif e.isdigit():
                    events.append(f"Some {e}")
                    moves.append("None")
                elif mv:
                    events.append(f"Some {mv.group(1)}")
                    moves.append(f"Some ({mv.group(2)}%nat, {mv.group(3)}%nat)")
                else:
                    sys.exit(f"{path}: not an event: {e}")
            if all(v == "None" for v in moves):
                moves = []
            frame = (f"[{'; '.join(moves)}]\n  {CR.WINDOW}%nat\n  {secs}\n  {alloc}\n  [{'; '.join(rels.split())}]\n"
                     f"  [{'; '.join(body.split())}]\n  [{'; '.join(events)}]")
            if "?" in cs:
                xs = refusal.split()
                if xs == ["-"]:
                    rows.append(("-", label, pos, func, calls, got))
                    continue
                if not numbers(refusal) or not xs:
                    sys.exit(f"{path}: not a refusal: {refusal.strip()[:80]}")
                kind, stated = "N", f"release_refused {frame}\n  [{'; '.join(x + '%nat' for x in xs)}]"
            else:
                given = []
                for c in cs:
                    n, f, mc = NAMED.match(c), FREE.match(c), MOVED.match(c)
                    if n:
                        given.append(f"RNamed {n.group(1)}%nat ({holder(n)}) {n.group(7)}%nat")
                    elif f:
                        given.append(f"RFree {f.group(1)}%nat")
                    elif mc:
                        given.append(f"RMoved {mc.group(1)}%nat")
                    else:
                        sys.exit(f"{path}: not a certificate: {c}")
                kind, stated = "D", f"release_frame_t {frame}\n  [{'; '.join(given)}]"
            key = hashlib.sha256(stated.encode()).hexdigest()
            if key not in known:
                known[key] = f"{kind}_{count[kind]:05d}"
                count[kind] += 1
                with open(f"{work}/{known[key]}.v", "w", encoding="utf-8") as f:
                    f.write(HEAD + f"Example c : {stated} = true.\nProof. vm_compute. reflexivity. Qed.\n")
                rule, rest = stated.split(" ", 1)
                with open(f"{work}/T{known[key]}.v", "w", encoding="utf-8") as f:
                    f.write(TREE_HEAD + f"Example c : {ON_TREE[rule]} {rest} = true.\nProof. vm_compute. reflexivity. Qed.\n")
            rows.append((known[key], label, pos, func, calls, got))
    with open(f"{work}/index.tsv", "w", encoding="utf-8") as f:
        for r in rows:
            f.write("\t".join(r) + "\n")
    asked = sum(1 for r in rows if r[0].startswith("D_"))
    none = sum(1 for r in rows if r[0].startswith("N_"))
    print(f"{len(rows)} frame(s) with a live release call ({sum(int(r[4]) for r in rows)} call(s)), windows within "
          f"{CR.WINDOW} bytes: {asked} with every call given an event ({count['D']} distinct statement(s)), "
          f"{none} with a refusal to check ({count['N']} distinct statement(s)), {len(rows) - asked - none} with neither")


if __name__ == "__main__":
    main()
