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
  <calls given an event> <TC_<n>, or `-`>

For a frame with a call the cutter gave no event (<work>/TC_<n>.v, and TC_<n>.json with the
frame and the cutter's certificates): the kernel is asked what the TREE offers each call,

  Eval vm_compute in (frame_offers <the same frame>).

release_tree_propose.py reads the answer and, when certificates for every call can be made of
it, writes <work>/TP_<n>.v: `release_tree_frame <the frame> [those certificates] = true`.
"""
import hashlib
import json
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
# How far back the kernel's search for what the tree offers a call looks (bytes; the rule's
# own bound unless a narrower one is asked for: the cost of the search grows with it).
OFFER_WINDOW = int(os.environ.get("OFFER_WINDOW", str(CR.WINDOW)))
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


def cert_term(c):
    """A cutter's certificate as GuardRelease.v spells it; None when it is not one."""
    n, f, mc = NAMED.match(c), FREE.match(c), MOVED.match(c)
    if n:
        return f"RNamed {n.group(1)}%nat ({holder(n)}) {n.group(7)}%nat"
    if f:
        return f"RFree {f.group(1)}%nat"
    if mc:
        return f"RMoved {mc.group(1)}%nat"
    return None


def cert_event(c):
    """The record's event a cutter's certificate takes; None for `?`."""
    for pat in (NAMED, FREE, MOVED):
        m = pat.match(c)
        if m:
            return int(m.group(1))
    return None


FIRST_HEAD = HEAD.replace("  GuardReleaseTree.\n",
                          "  GuardReleaseTree GuardReleaseTreeNone GuardPathAdequate GuardCalleeFirst GuardReturnsFirst\n"
                          "  GuardReleaseFirst.\n")


def first_goal(path, line, secs, first, callee):
    """A `RELEASEF` line (cut_releases.py --first): the frame with every call of a function that
    hands back its first parameter read as taking one operand less and leaving nothing. The
    statement is proofs/GuardReleaseFirst.v's `release_frame_first`: the tree read under the
    changed signatures is the module's tree rewritten, the frozen rule and the tree's rule
    accept the frame under them, and each callee's tree is one `returns_first_ok` accepts."""
    head, rels, evs, certs, body, used = line.split("|")
    _, pos, func, alloc, placed = head.split()
    got, calls = placed.split("/")
    cs = [cert_term(c) for c in certs.split()]
    if (None in cs or len(cs) != int(calls) or got != calls or not numbers(body) or not numbers(rels)
            or not alloc.isdigit() or not numbers(used) or not used.split()):
        sys.exit(f"{path}: a RELEASEF line is not what the cutter prints")
    if first is None or any(f not in callee for f in used.split()) or any(f not in first[2] for f in used.split()):
        sys.exit(f"{path}: a RELEASEF line before its SECTIONSF / CALLEE lines")
    events, moves = [], []
    for e in evs.split():
        mv = MOVE.match(e)
        if e == "-":
            events.append("None"); moves.append("None")
        elif e.isdigit():
            events.append(f"Some {e}"); moves.append("None")
        elif mv:
            events.append(f"Some {mv.group(1)}"); moves.append(f"Some ({mv.group(2)}%nat, {mv.group(3)}%nat)")
        else:
            sys.exit(f"{path}: not an event: {e}")
    if all(v == "None" for v in moves):
        moves = []

    def lst(text):
        return f"[{'; '.join(text.split())}]"

    # `D`: the functions of that kind THIS body calls (the signatures were changed for every one
    # the module has; the others are in no call of this tree, so the rewriting is the same).
    stated = (f"release_frame_first [{'; '.join(used.split())}]\n  [{'; '.join(moves)}]\n  {CR.WINDOW}%nat\n  {secs}\n"
              f"  {lst(first[0])}\n  {lst(first[1])}\n  {alloc}\n  {lst(rels)}\n  {lst(body)}\n  [{'; '.join(events)}]\n"
              f"  [{'; '.join(cs)}]\n  [{'; '.join(f'({f}, {lst(callee[f])})' for f in used.split())}]")
    # The control: the same certificates under the module's own signatures.
    plain = (f"release_frame_t [{'; '.join(moves)}]\n  {CR.WINDOW}%nat\n  {secs}\n  {alloc}\n  {lst(rels)}\n  {lst(body)}\n"
             f"  [{'; '.join(events)}]\n  [{'; '.join(cs)}]")
    # On the bodies of the module's functions (proofs/GuardFrameExec.v): every function the
    # signatures were changed for hands back its first parameter, and the body is the one
    # listed under the frame's function.
    firsts = f"firsts_ok {secs}\n  [{'; '.join(used.split())}] fns = true"
    mine = f"tree_at {secs}\n  fns {func} = Some (tree_or_nil {secs}\n  {lst(body)})"
    return pos, func, calls, used.split(), stated, plain, firsts, mine


GLOBAL_HEAD = HEAD.replace("  GuardReleaseTree.\n",
                           "  GuardReleaseTree GuardReleaseTreeNone GuardPathAdequate GuardGlobalLocal GuardReleaseGlobal.\n")
# The callees' facts on the bodies of the module's functions (`firsts_ok`, `closed_trees`,
# `tree_at`: proofs/GuardFrameExec.v; `no_rebind_call`: proofs/GuardCalleeExec.v).
EXEC_HEAD = "From AlmideTrust Require Import GuardCalleeExec GuardFrameExec GuardReleaseExec.\n\n"

# The accepted frame and its side facts, put through GuardReleaseExec.v: what the certificates
# say, of every execution through the calls of the frame's function, with no premise left about
# what the calls answered. A term the kernel checks; its type is the theorem's conclusion.
WHOLE_FIRST = ("\nDefinition whole := fun (uo : Z -> Z -> Z) (bo : Z -> Z -> Z -> Z) (tbl : list Z) =>\n"
               "  release_first_exec _ _ _ uo bo fns tbl {func} _ _ _ _ _ _ _ _ _ _ _ c firsts mine.\n"
               "Print Assumptions whole.\n")
WHOLE_GLOBAL = ("\nDefinition whole := fun (uo : Z -> Z -> Z) (bo : Z -> Z -> Z -> Z) =>\n"
                "  release_global_exec _ _ _ uo bo fns _ {func} _ _ _ _ _ _ _ _ _ _ _ _ c closed mine quiet.\n"
                "Print Assumptions whole.\n")


def fns_term(gfns):
    """Every function body the cutter printed, as a list of (index, body)."""
    return "[" + ";\n   ".join(f"({f}, [{'; '.join(b.split())}])" for f, b in gfns.items()) + "]"


def global_goal(path, line, secs, globs, gfns):
    """A `RELEASEG` line (cut_releases.py --global): the frame with a global the record names
    read as a local no instruction of the body names. The statement is
    proofs/GuardReleaseGlobal.v's `release_frame_global`; the control is the same certificates,
    said of the global again, under the body and the record as they are. `globs`: per global,
    whether an indirect call may assign it, the functions that may, the functions the element
    segments hold; `gfns`: every function's body."""
    head, rels, _evs1, certs, body1, gl, evs, body = line.split("|")
    _, pos, func, alloc, placed = head.split()
    got, calls = placed.split("/")
    cs = [cert_term(c) for c in certs.split()]
    if (None in cs or len(cs) != int(calls) or got != calls or not numbers(body) or not numbers(body1)
            or not numbers(rels) or not alloc.isdigit() or not numbers(gl) or len(gl.split()) != 2
            or len(body.split()) != len(body1.split())):
        sys.exit(f"{path}: a RELEASEG line is not what the cutter prints")
    g, loc = gl.split()
    events, moves = [], []
    for e in evs.split():
        mv = MOVE.match(e)
        if e == "-":
            events.append("None"); moves.append("None")
        elif e.isdigit():
            events.append(f"Some {e}"); moves.append("None")
        elif mv:
            events.append(f"Some {mv.group(1)}"); moves.append(f"Some ({mv.group(2)}%nat, {mv.group(3)}%nat)")
        else:
            sys.exit(f"{path}: not an event: {e}")
    if all(v == "None" for v in moves):
        moves = []

    def lst(text):
        return f"[{'; '.join(text.split())}]"

    stated = (f"release_frame_global {g} {loc}\n  [{'; '.join(moves)}]\n  {CR.WINDOW}%nat\n  {secs}\n  {alloc}\n  {lst(rels)}\n"
              f"  {lst(body)}\n  {lst(body1)}\n  [{'; '.join(events)}]\n  [{'; '.join(cs)}]")
    back = [c.replace(f"(RLocal {loc})", f"(RGlobal {g})") for c in cs]
    plain = (f"release_frame_t [{'; '.join(moves)}]\n  {CR.WINDOW}%nat\n  {secs}\n  {alloc}\n  {lst(rels)}\n  {lst(body)}\n"
             f"  [{'; '.join(events)}]\n  [{'; '.join(back)}]")
    # Who may assign the global (proofs/GuardFrameExec.v, on the TREE of every body): the list is
    # closed against every function, no call of this body is of a listed function, and the body
    # is the one listed under the frame's function.
    if g not in globs or not gfns:
        sys.exit(f"{path}: a RELEASEG line before its GLOBALG / FNG lines")
    ind, reb, tbl = globs[g]
    given = f"[{'; '.join(reb)}] {'true' if ind else 'false'}"
    quiet = f"no_rebind_call {given} (tree_or_nil {secs}\n  {lst(body)}) = true"
    closed = f"closed_trees {secs}\n  {g} {given} [{'; '.join(tbl)}] fns = true"
    mine = f"tree_at {secs}\n  fns {func} = Some (tree_or_nil {secs}\n  {lst(body)})"
    return pos, func, calls, f"global {g} as local {loc}", stated, plain, quiet, closed, mine


def main():
    work = sys.argv[1]
    rows, known, count = [], {}, {"D": 0, "N": 0, "TC": 0, "FD": 0, "GD": 0}
    asked_offers = {}
    frows = []
    for arg in sys.argv[2:]:
        label, path = arg.split("=", 1)
        secs = None
        first, callee = None, {}
        globs, gfns = {}, {}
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
            if t[0] == "SECTIONSF" and line.count("|") == 4:
                _, ty1, _im1, fn1, ds = line.split("|")
                if not (numbers(ty1) and numbers(fn1) and numbers(ds)):
                    sys.exit(f"{path}: a SECTIONSF line is not numbers")
                first = (ty1, fn1, ds.split())
                continue
            if t[0] == "CALLEE" and line.count("|") == 1 and len(t) > 2 and t[1].isdigit():
                if not numbers(line.split("|")[1]):
                    sys.exit(f"{path}: a CALLEE line is not numbers")
                callee[t[1]] = line.split("|")[1]
                continue
            if t[0] == "RELEASEF" and line.count("|") == 5:
                if secs is None:
                    sys.exit(f"{path}: a RELEASEF line before the SECTIONS line")
                pos, func, calls, used, stated, plain, firsts, mine = first_goal(path, line, secs, first, callee)
                if not gfns:
                    sys.exit(f"{path}: a RELEASEF line before its FNG lines")
                every = fns_term(gfns)
                key = hashlib.sha256((stated + every).encode()).hexdigest()
                if key not in known:
                    known[key] = f"FD_{count['FD']:05d}"
                    count["FD"] += 1
                    with open(f"{work}/{known[key]}.v", "w", encoding="utf-8") as f:
                        # The file compiles only when the kernel also computes that every
                        # function the signatures were changed for hands back its first
                        # parameter (`firsts`), that the body is the one listed under the
                        # frame's function (`mine`), and that the rule REFUSES the same
                        # certificates under the module's own signatures (`plain`): an accepted
                        # file is a frame the reading of the callees decides.
                        f.write(FIRST_HEAD + EXEC_HEAD + f"Definition fns : list (Z * list Z) :=\n  {every}.\n\n"
                                + f"Example c : {stated}.\nProof.\n  unfold release_frame_first.\n"
                                + "  split; [vm_compute; reflexivity |].\n" * 4 + "  vm_compute; reflexivity.\nQed.\n\n"
                                + f"Example firsts : {firsts}.\nProof. vm_compute. reflexivity. Qed.\n\n"
                                + f"Example mine : {mine}.\nProof. vm_compute. reflexivity. Qed.\n\n"
                                + f"Example plain : {plain} = false.\nProof. vm_compute. reflexivity. Qed.\n"
                                + WHOLE_FIRST.format(func=func))
                frows.append((known[key], label, pos, func, calls, "callee(s) " + ",".join(used)))
                continue
            if t[0] == "FNG" and line.count("|") == 1 and len(t) > 2 and t[1].isdigit():
                if not numbers(line.split("|")[1]):
                    sys.exit(f"{path}: an FNG line is not numbers")
                gfns[t[1]] = line.split("|")[1]
                continue
            if t[0] == "GLOBALG" and line.count("|") == 2 and len(t) > 2 and t[1].isdigit() and t[2] in ("0", "1"):
                _, reb, tbl = line.split("|")
                reb, tbl = ([] if x.split() == ["-"] else x.split() for x in (reb, tbl))
                if not all(v.isdigit() for v in reb + tbl):
                    sys.exit(f"{path}: a GLOBALG line is not numbers")
                globs[t[1]] = (t[2] == "1", reb, tbl)
                continue
            if t[0] == "RELEASEG" and line.count("|") == 7:
                if secs is None:
                    sys.exit(f"{path}: a RELEASEG line before the SECTIONS line")
                pos, func, calls, what, stated, plain, quiet, closed, mine = global_goal(path, line, secs, globs, gfns)
                every = fns_term(gfns)
                key = hashlib.sha256((stated + quiet + closed + every).encode()).hexdigest()
                if key not in known:
                    known[key] = f"GD_{count['GD']:05d}"
                    count["GD"] += 1
                    with open(f"{work}/{known[key]}.v", "w", encoding="utf-8") as f:
                        # The file compiles only when the kernel also computes that the list of
                        # the functions that may assign the global is closed against the tree of
                        # every body (`closed`), that no call of this body is of a listed
                        # function (`quiet`), that the body is the one listed under the frame's
                        # function (`mine`), and that the rule REFUSES the same certificates
                        # under the frame as it is (`plain`).
                        f.write(GLOBAL_HEAD + EXEC_HEAD + f"Definition fns : list (Z * list Z) :=\n  {every}.\n\n"
                                + f"Example c : {stated}.\nProof.\n  unfold release_frame_global.\n"
                                + "  split; [vm_compute; reflexivity |].\n" * 6 + "  vm_compute; reflexivity.\nQed.\n\n"
                                + f"Example quiet : {quiet}.\nProof. vm_compute. reflexivity. Qed.\n\n"
                                + f"Example closed : {closed}.\nProof. vm_compute. reflexivity. Qed.\n\n"
                                + f"Example mine : {mine}.\nProof. vm_compute. reflexivity. Qed.\n\n"
                                + f"Example plain : {plain} = false.\nProof. vm_compute. reflexivity. Qed.\n"
                                + WHOLE_GLOBAL.format(func=func))
                frows.append((known[key], label, pos, func, calls, what))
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
            offers = "-"
            if "?" in cs:
                # The cutter proposes windows of the body's bytes. The tree's rule reads further
                # (past an indirect call, say): ask the kernel what the TREE offers each call,
                # for release_tree_propose.py to make certificates of.
                okey = hashlib.sha256(("offers " + frame + " " + " ".join(cs)).encode()).hexdigest()
                if okey not in asked_offers:
                    asked_offers[okey] = f"TC_{count['TC']:05d}"
                    count["TC"] += 1
                    with open(f"{work}/{asked_offers[okey]}.v", "w", encoding="utf-8") as f:
                        # The search looks no further than OFFER_WINDOW bytes back (the rule's
                        # bound is CR.WINDOW; a certificate found nearer is one of the rule's).
                        near = frame.replace(f"\n  {CR.WINDOW}%nat\n", f"\n  {min(CR.WINDOW, OFFER_WINDOW)}%nat\n", 1)
                        f.write(TREE_HEAD + "Set Printing Depth 1000000.\nSet Printing Width 200.\n"
                                + f"Eval vm_compute in (frame_offers {near}).\n")
                    with open(f"{work}/{asked_offers[okey]}.json", "w", encoding="utf-8") as f:
                        json.dump({"frame": frame, "certs": cs}, f)
                offers = asked_offers[okey]
                xs = refusal.split()
                if xs == ["-"]:
                    rows.append(("-", label, pos, func, calls, got, offers))
                    continue
                if not numbers(refusal) or not xs:
                    sys.exit(f"{path}: not a refusal: {refusal.strip()[:80]}")
                kind, stated = "N", f"release_refused {frame}\n  [{'; '.join(x + '%nat' for x in xs)}]"
            else:
                given = [cert_term(c) for c in cs]
                if None in given:
                    sys.exit(f"{path}: not a certificate: {cs[given.index(None)]}")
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
            rows.append((known[key], label, pos, func, calls, got, offers))
    with open(f"{work}/index.tsv", "w", encoding="utf-8") as f:
        for r in rows:
            f.write("\t".join(r) + "\n")
    # Frames asked once more with their first-parameter callees (cut_releases.py --first): the
    # goal, the label, the position, the function, its calls, the callees the frame calls.
    with open(f"{work}/index-first.tsv", "w", encoding="utf-8") as f:
        for r in frows:
            f.write("\t".join(r) + "\n")
    if frows:
        print(f"{len(frows)} frame(s) asked once more: with the calls of functions that hand back their first "
              f"parameter read as leaving it ({count['FD']} distinct statement(s)), or with a global the record "
              f"names read as a local ({count['GD']} distinct statement(s))")
    asked = sum(1 for r in rows if r[0].startswith("D_"))
    none = sum(1 for r in rows if r[0].startswith("N_"))
    print(f"{len(rows)} frame(s) with a live release call ({sum(int(r[4]) for r in rows)} call(s)), windows within "
          f"{CR.WINDOW} bytes: {asked} with every call given an event ({count['D']} distinct statement(s)), "
          f"{none} with a refusal to check ({count['N']} distinct statement(s)), {len(rows) - asked - none} with neither")


if __name__ == "__main__":
    main()
