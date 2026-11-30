#!/usr/bin/env python3
"""Ask the kernel, per call the two ownership rules gave a holder, the statement about EVERY RUN
of the module's function (proofs/GuardOwnAdequate.v's `call_handed`, by `call_handed_intro`).

  own_goals.py <adq dir> <label>=<module.wasm>=<release cut file>[=<acquire cut file>] [...]

<release cut file> is cut_releases.py's output for the module (`RELEASE ...` lines), <acquire
cut file> cut_acquires.py's (`FRAME ...` lines). The rules' own answers are about the bytes of
a window and GuardPath.v's machine (`rnode_sound`, `node_sound`); here the same holder is asked
on the path the function's TREE gives from the window's first byte to the call, through calls
of other functions, and the tree is the one the kernel reads for that function out of the
MODULE'S OWN BYTES (GuardFunction.v's `module_tree`). Untrusted: this script only writes the
questions, from the certificates the cutters proposed.

A release frame is taken when every one of its live release calls has a certificate. A
certificate `N<event>:<holder>:<start byte>` names a holder (`L<local>`,
`W<local>.<offset>`, `G<global>`); `F<event>` (an event that names nothing) names none, and
nothing is asked of that call. An acquire's certificate `L<local>:<start>:<call>`,
`C<local>.<offset>:<start>:<call>` or `G<global>:<start>:<call>` names the holder, the
window's first byte and which call of the rc_inc routine it ends in; the two-call form (`R...`)
and `?` are not asked. An acquire's window may start inside an arm of an `if` the call stands
after (one way to the call): the tree gives no path for such a window, and the answer is `no`.

Writes <adq dir>/<label>/O_<function>.v -- beside M.v (the sections), B_<function>.v (the
body), Wasm.v (the module's bytes) and OwnOk.v (the kernel's reading of them against M.v), all
written here when they are not there -- which prints, once,

  OWN <function> module | not-module    `module_tree Wasm.wasm <function> = Some tree`: the tree
                                        asked about is the kernel's reading of the module's own
                                        bytes, its instructions each at a byte of its own

and per call asked (`<call byte>@<window's first byte>`)

  OWN <function> <call>@<start> run     the kernel checked a proof of
                                        `call_handed Wasm.wasm <function> <call> <holder>`: in
                                        every run of the function that comes to the call with an
                                        operand on its stack, the operand is the holder's value
                                        there
  OWN <function> <call>@<start> no      it did not (the tree gives no such path, or the path does
                                        not leave the holder's expression)

and the CONTROLS, each a question whose answer should be that the check does NOT pass
(`rtree_ok ... = false`: the check fails; that is not a proof the statement is false):

  ... ctl-local-refused | ctl-local-accepted   the same call and window, asked for ANOTHER LOCAL
                                        of the function: one this script's own run of the window
                                        does not see holding the operand
  ... ctl-call-refused | ctl-call-accepted     the same holder asked at ANOTHER CALL of the
                                        function, one not handed it by this script's reading
  ... ctl-body-refused | ctl-body-accepted     the same question of the body with ONE BYTE
                                        changed: the `local.get` before the call reads the other
                                        local (asked of the first BODY_CTL calls a function, a
                                        tree is read again for each)

A release call given a MOVED CREDIT (`M<event>`, the event being `<local>@<first byte>-<last
byte>`: the record says that local's credit was moved over that stretch of the body) is asked
`call_moved Wasm.wasm <function> <first byte> <call> <local>`: in every run that comes to the
call with an operand on its stack, the run was at the stretch's first byte in a state in which
the local held that operand:

  OWN <function> <call>@<first byte> moved-run | moved-no
  ... ctl-start-refused | ctl-start-accepted   when the stretch starts with the `local.get` of
                                        that local: the path taken from the NEXT instruction
                                        (the value is not on the stack there)
  ... ctl-body-refused | ctl-body-accepted     the body with that `local.get` reading another
                                        local

and <adq dir>/own.tsv: label, function, `<call>@<start>` (or the call byte alone), `release` |
`acquire`, `named` | `unnamed` | `moved`, holder, the controls written for it (`local`, `call`,
`body`, `start`, or `-`).
"""
import os
import re
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import wasm_read as W
import cut_paths as CP
import cut_acquires as CA
import cut_releases as CR

HEAD = ("From Stdlib Require Import ZArith List.\n"
        "From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef "
        "GuardPathAdequate GuardAcquire GuardTag GuardStatic GuardHeader GuardRulesAdequate GuardModule GuardFunction "
        "GuardRelease GuardThrough GuardOwnAdequate GuardReleaseTreeNone GuardAcquireTree GuardReleaseTreeClosed.\n")
OPEN = "Import ListNotations.\nOpen Scope Z_scope.\n\n"
PAIR = re.compile(r"^P(\d+)-(\d+)$")
NAMED = re.compile(r"^N(\d+):(L(\d+)|W(\d+)\.(\d+)|G(\d+)):(\d+)$")
FREE = re.compile(r"^F(\d+)$")
MOVED = re.compile(r"^M(\d+)$")
MOVE = re.compile(r"^(\d+)@(\d+)-(\d+)$")
ACQ =re.compile(r"^(L(\d+)|C(\d+)\.(\d+)|G(\d+)):(\d+):(\d+)$")
CHUNK = 4096        # bytes of the module in one definition
BODY_CTL = 6        # calls a function asked with one byte of the body changed


def lit(b):
    return "[" + "; ".join(str(x) for x in b) + "]"


def cert_term(c):
    """A release certificate of the cutter's as GuardRelease.v spells it; None when it is none."""
    n, f, mc = NAMED.match(c), FREE.match(c), MOVED.match(c)
    if n:
        h = (f"RLocal {n.group(3)}" if n.group(3) is not None
             else f"RWord {n.group(4)} {n.group(5)}" if n.group(4) is not None else f"RGlobal {n.group(6)}")
        return f"RNamed {n.group(1)}%nat ({h}) {n.group(7)}%nat"
    if f:
        return f"RFree {f.group(1)}%nat"
    if mc:
        return f"RMoved {mc.group(1)}%nat"
    return None


def frame_events(evl):
    """The record's events as the release rule is given them, and the stretch of each that is a
    move (release_goals.py's reading of the same tokens); None when a token is not one."""
    events, moves = [], []
    for e in evl:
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
            return None
    if all(v == "None" for v in moves):
        moves = []
    return events, moves


def frame_defs(rf, af):
    """The frames' lists as definitions of the function's file."""
    out = []
    if rf is not None:
        moves, rels, events, certs = rf
        out.append(f"Definition fr_moves : list (option (nat * nat)) := [{'; '.join(moves)}].\n"
                   f"Definition fr_rels : list Z := [{'; '.join(rels)}].\n"
                   f"Definition fr_events : list (option Z) := [{'; '.join(events)}].\n"
                   f"Definition fr_certs : list GuardRelease.rcert := [{'; '.join(certs)}].\n")
    if af is not None:
        _inc, names, certs, pairs = af
        out.append(f"Definition fa_names : list Z := [{'; '.join(names)}].\n"
                   f"Definition fa_certs : list tcert := [{'; '.join(certs)}].\n"
                   f"Definition fa_pairs : list (nat * nat) := [{'; '.join(pairs)}].\n")
    return "".join(out)


def refusal_defs(rr, ra):
    """The lists of a frame the cutter could not certify, with its refusal."""
    out = []
    if rr is not None:
        moves, rels, events, xs = rr
        out.append(f"Definition rr_moves : list (option (nat * nat)) := [{'; '.join(moves)}].\n"
                   f"Definition rr_rels : list Z := [{'; '.join(rels)}].\n"
                   f"Definition rr_events : list (option Z) := [{'; '.join(events)}].\n"
                   f"Definition rr_calls : list nat := [{'; '.join(x + '%nat' for x in xs)}].\n")
    if ra is not None:
        _inc, names, pairs, xs = ra
        out.append(f"Definition ra_names : list Z := [{'; '.join(names)}].\n"
                   f"Definition ra_pairs : list (nat * nat) := [{'; '.join(pairs)}].\n"
                   f"Definition ra_acquires : list nat := [{'; '.join(x + '%nat' for x in xs)}].\n")
    return "".join(out)


def cut_name(h):
    """A holder as cut_releases.py's `handed` names it."""
    t = h.split()
    return f"L{t[1]}" if t[0] == "RLocal" else f"W{t[1]}.{t[2]}" if t[0] == "RWord" else f"G{t[1]}"


def main():
    work = sys.argv[1]
    rows, files = [], 0
    count = {"release frames": 0, "release frames with a call given no certificate": 0, "acquire frames": 0,
             "acquires not asked (two-call form or none placed)": 0}
    nctl = {"local": 0, "call": 0, "body": 0, "start": 0}
    for arg in sys.argv[2:]:
        parts = arg.split("=")
        label, wasm, cut = parts[:3]
        acut = parts[3] if len(parts) > 3 else None
        m = W.Module(wasm)
        d = f"{work}/{label}"
        os.makedirs(d, exist_ok=True)
        rframes = {}     # function -> (moves, release routines, events, certificates), as the kernel is asked them
        aframes = {}     # function -> (rc_inc, names, certificates, alternatives)
        rrefused = {}    # function -> (moves, release routines, events, the calls of the cutter's refusal)
        arefused = {}    # function -> (rc_inc, names, alternatives, the acquires of the cutter's refusal)
        asks = {}        # function -> (position, allocator, [(call byte, callee, holder, start, call instruction)])
        moves = {}       # function -> [(call byte, callee, the local moved, the stretch's first byte)]
        named = {}       # (function, key) -> its row, to note the controls written
        for line in open(cut, encoding="utf-8"):
            if not line.startswith("RELEASE ") or line.count("|") != 5:
                continue
            head, rels, evs, certs, _body, _refusal = line.split("|")
            _, pos, func, alloc, _placed = head.split()
            cs, evl = certs.split(), evs.split()
            if "?" in cs:
                count["release frames with a call given no certificate"] += 1
                # The cutter's refusal (calls that need more events than they may take), put to
                # the tree of the module's own bytes: `tree_refuses`.
                fe = frame_events(evl)
                xs = _refusal.split()
                if fe is not None and xs and all(x.isdigit() for x in xs):
                    asks.setdefault(func, (int(pos), alloc, []))
                    rrefused[func] = (fe[1], rels.split(), fe[0], xs)
                    rows.append([label, func, "frame", "release-refusal", "frame", "-", "-"])
                continue
            pos, rel = int(pos), [int(x) for x in rels.split()]
            ins = W.instructions(m, pos)
            base = ins[0].at
            live = CR.liveness(ins)
            calls = [j for j, x in enumerate(ins) if x.op in (0x10, 0x12) and x.imm in rel and live[j]]
            if len(calls) != len(cs):
                sys.exit(f"{cut}: frame {pos}: {len(cs)} certificate(s) for {len(calls)} call(s)")
            count["release frames"] += 1
            # The whole frame, for the rule that reads the tree alone (`tree_accepts`): every
            # call's certificate at once, and the sharing of events.
            fe = frame_events(evl)
            terms = [cert_term(c) for c in cs]
            if fe is not None and None not in terms:
                asks.setdefault(func, (pos, alloc, []))
                rframes[func] = (fe[1], rels.split(), fe[0], terms)
                rows.append([label, func, "frame", "release-frame", "frame", "-", "-"])
            for j, c in zip(calls, cs):
                p = ins[j].at - base
                n = NAMED.match(c)
                if n:
                    h = (f"RLocal {n.group(3)}" if n.group(3) is not None
                         else f"RWord {n.group(4)} {n.group(5)}" if n.group(4) is not None else f"RGlobal {n.group(6)}")
                    asks.setdefault(func, (pos, alloc, []))[2].append((p, ins[j].imm, h, int(n.group(7)), j))
                    row = [label, func, f"{p}@{n.group(7)}", "release", "named", h, "-"]
                    named[(func, row[2])] = row
                    rows.append(row)
                elif FREE.match(c):
                    rows.append([label, func, str(p), "release", "unnamed", "-", "-"])
                elif MOVED.match(c):
                    # a moved credit: the call is handed what the local held where the record's
                    # stretch starts (`<local>@<first byte>-<last byte>`), not a holder's value
                    # at the call: asked as `call_moved`
                    e = int(MOVED.match(c).group(1))
                    mv = MOVE.match(evl[e]) if e < len(evl) else None
                    if not mv:
                        sys.exit(f"{cut}: frame {pos}: certificate {c} of an event that is not a move")
                    asks.setdefault(func, (pos, alloc, []))
                    moves.setdefault(func, []).append((p, ins[j].imm, int(mv.group(1)), int(mv.group(2))))
                    row = [label, func, f"{p}@{mv.group(2)}", "release", "moved", f"moved {mv.group(1)}", "-"]
                    named[(func, "m" + row[2])] = row
                    rows.append(row)
                else:
                    sys.exit(f"{cut}: not a certificate: {c}")
        for line in (open(acut, encoding="utf-8") if acut and os.path.exists(acut) else []):
            if not line.startswith("FRAME ") or line.count("|") != 5:
                continue
            head, names_, certs, alts_, _body, _refusal = line.split("|")
            _, pos, func, alloc, inc, _placed, _ncalls = head.split()
            pos, inc = int(pos), int(inc)
            ins = W.instructions(m, pos)
            base = ins[0].at
            calls = [j for j, x in enumerate(ins) if x.op == 0x10 and x.imm == inc]
            count["acquire frames"] += 1
            # The whole frame, for the acquire rule on the tree (`tree_accepts_acquires`): only
            # when every acquire has a certificate of the one kind that rule has.
            ones = [ACQ.match(c) for c in certs.split()]
            pairs = [PAIR.match(a) for a in alts_.split() if a != "-"]
            if ones and None not in ones and None not in pairs:
                xs = [(f"HLocal {a.group(2)}" if a.group(2) is not None
                       else f"HCell {a.group(3)} {a.group(4)}" if a.group(3) is not None else f"HGlobal {a.group(5)}",
                       a.group(6), a.group(7)) for a in ones]
                asks.setdefault(func, (pos, alloc, []))
                aframes[func] = (inc, names_.split(), [f"({h}, {a}%nat, {c}%nat)" for h, a, c in xs],
                                 [f"({p.group(1)}%nat, {p.group(2)}%nat)" for p in pairs])
                rows.append([label, func, "frame", "acquire-frame", "frame", "-", "-"])
            # The cutter's refusal for a frame with an acquire not placed (acquires that may take
            # fewer calls than they are), put to the tree of the module's own bytes:
            # `tree_refuses_acquires`.
            axs = _refusal.split()
            if "?" in certs.split() and None not in pairs and axs and all(x.isdigit() for x in axs):
                asks.setdefault(func, (pos, alloc, []))
                arefused[func] = (inc, names_.split(), [f"({p.group(1)}%nat, {p.group(2)}%nat)" for p in pairs], axs)
                rows.append([label, func, "frame", "acquire-refusal", "frame", "-", "-"])
            for c in certs.split():
                a = ACQ.match(c)
                if not a or int(a.group(7)) >= len(calls):
                    count["acquires not asked (two-call form or none placed)"] += 1
                    continue
                h = (f"RLocal {a.group(2)}" if a.group(2) is not None
                     else f"RWord {a.group(3)} {a.group(4)}" if a.group(3) is not None else f"RGlobal {a.group(5)}")
                j = calls[int(a.group(7))]
                p = ins[j].at - base
                asks.setdefault(func, (pos, alloc, []))[2].append((p, inc, h, int(a.group(6)), j))
                row = [label, func, f"{p}@{a.group(6)}", "acquire", "named", h, "-"]
                named.setdefault((func, row[2]), row)
                rows.append(row)
        if asks and not os.path.exists(f"{d}/M.v"):
            # The sections the kernel makes the function's tree with, as adequacy_goals.py
            # writes them (it is not run first when this script is run on its own).
            secs = CR.sections(m.bytes)
            with open(f"{d}/M.v", "w", encoding="utf-8") as f:
                f.write("From Stdlib Require Import ZArith List.\n" + OPEN
                        + "".join(f"Definition {name} : list Z := {lit(secs.get(sid, b''))}.\n"
                                  for name, sid in (("types", 1), ("imps", 2), ("funcs", 3))))
        if asks and not os.path.exists(f"{d}/Wasm.v"):
            chunks = [m.bytes[i:i + CHUNK] for i in range(0, len(m.bytes), CHUNK)]
            with open(f"{d}/Wasm.v", "w", encoding="utf-8") as f:
                f.write("From Stdlib Require Import ZArith List.\n" + OPEN
                        + "".join(f"Definition c{i} : list Z := {lit(c)}.\n" for i, c in enumerate(chunks))
                        + "Definition wasm : list Z := " + " ++ ".join(f"c{i}" for i in range(len(chunks))) + ".\n")
        if asks:
            # The kernel's reading of the module's bytes against M.v, and the code section's
            # entries as it computed them (GuardModule.v), once a module.
            with open(f"{d}/OwnOk.v", "w", encoding="utf-8") as f:
                f.write("From Stdlib Require Import ZArith List.\n"
                        "From AlmideTrust Require Import GuardWindow GuardSigs GuardModule GuardFunction.\n"
                        "From W Require M Wasm.\n" + OPEN
                        + "Lemma sections_ok : module_ok Wasm.wasm M.types M.imps M.funcs = true.\n"
                          "Proof. vm_compute. reflexivity. Qed.\n"
                          "Definition code_v : option (nat * list (list Z)) :=\n"
                          "  Eval vm_compute in code_of (sections_of Wasm.wasm).\n"
                          "Lemma code_ok : code_of (sections_of Wasm.wasm) = code_v.\n"
                          "Proof. vm_compute. reflexivity. Qed.\n")

        def arity(idx):
            ps, rs = m.types[m.ftype[idx]]
            return len(ps), len(rs)

        for func, (pos, alloc, qs) in asks.items():
            ins = W.instructions(m, pos)
            base = ins[0].at
            if not os.path.exists(f"{d}/B_{func}.v"):
                body = m.bytes[ins[0].at:ins[-1].end]
                with open(f"{d}/B_{func}.v", "w", encoding="utf-8") as f:
                    f.write("From Stdlib Require Import ZArith List.\n" + OPEN
                            + f"Definition body : list Z := {lit(body)}.\n")
            # What this script's own run of each window sees the call handed: the controls
            # ask for holders outside it.
            sh = CP.Shape(ins)
            at = {x.at - base: i for i, x in enumerate(ins)}
            used = sorted({x.imm for x in ins if x.op in (0x20, 0x21, 0x22)})
            qs = sorted(set(qs))
            seen = {}
            for p, _r, _h, a, j in qs:
                hs = None
                if a in at:
                    try:
                        run = CP.Run(ins, sh, at[a], j, int(alloc), arity=arity)
                        if run.stk:
                            hs = CR.handed(run, run.stk[-1])
                    except Exception:
                        hs = None
                seen[(p, a)] = hs
            out = [HEAD, f"From W Require Import M B_{func}.\nFrom W Require Wasm OwnOk.\n", OPEN,
                   "Definition tree : list node := tree_or_nil types imps funcs body.\n",
                   frame_defs(rframes.get(func), aframes.get(func)),
                   refusal_defs(rrefused.get(func), arefused.get(func)),
                   "\nGoal True.\n",
                   f"  tryif (assert (Ht : module_tree Wasm.wasm {func} = Some tree)\n"
                   f"           by (apply (module_tree_intro Wasm.wasm types imps funcs {func} body tree OwnOk.sections_ok);\n"
                   "               [ rewrite OwnOk.code_ok; vm_compute; reflexivity | apply tree_read_some; vm_compute; reflexivity\n"
                   "               | vm_compute; reflexivity ]))\n"
                   f"  then idtac \"OWN\" \"{func}\" \"module\" else idtac \"OWN\" \"{func}\" \"not-module\".\n"]
            bodies = 0
            for p, r, h, a, j in qs:
                key = f"{p}@{a}"
                out.append(f"  tryif (assert (Hc : call_handed Wasm.wasm {func} {p}%nat ({h}))\n"
                           f"           by (apply (call_handed_intro Wasm.wasm {func} {alloc} {r} {a}%nat {p}%nat ({h}) tree Ht);\n"
                           "               vm_compute; reflexivity); clear Hc)\n"
                           f"  then idtac \"OWN\" \"{func}\" \"{key}\" \"run\" else idtac \"OWN\" \"{func}\" \"{key}\" \"no\".\n")
                hs = seen[(p, a)]
                wrote = []
                other = None
                if hs is not None:
                    other = next((l for l in used if f"L{l}" not in hs), None)
                if other is not None:
                    out.append(f"  tryif (assert (rtree_ok {alloc} {r} {a}%nat {p}%nat tree (RLocal {other}) = false) by (vm_compute; reflexivity))\n"
                               f"  then idtac \"OWN\" \"{func}\" \"{key}\" \"ctl-local-refused\" else idtac \"OWN\" \"{func}\" \"{key}\" \"ctl-local-accepted\".\n")
                    wrote.append("local")
                # the same holder at the nearest other call that this script does not see handed it
                far = sorted((abs(p2 - p), p2, r2, a2) for p2, r2, _h2, a2, _j2 in qs
                             if p2 != p and seen[(p2, a2)] is not None and cut_name(h) not in seen[(p2, a2)])
                if far:
                    _, p2, r2, a2 = far[0]
                    out.append(f"  tryif (assert (rtree_ok {alloc} {r2} {a2}%nat {p2}%nat tree ({h}) = false) by (vm_compute; reflexivity))\n"
                               f"  then idtac \"OWN\" \"{func}\" \"{key}\" \"ctl-call-refused\" else idtac \"OWN\" \"{func}\" \"{key}\" \"ctl-call-accepted\".\n")
                    wrote.append("call")
                # one byte of the body changed: the `local.get` before the call reads the other local
                prev = ins[j - 1] if j >= 1 else None
                if (bodies < BODY_CTL and other is not None and other < 128 and prev is not None and prev.op == 0x20
                        and prev.imm < 128 and h == f"RLocal {prev.imm}" and a <= prev.at - base):
                    k = prev.at - base + 1
                    out.append(f"  tryif (assert (rtree_ok {alloc} {r} {a}%nat {p}%nat\n"
                               f"                   (tree_or_nil types imps funcs (firstn {k} body ++ {other} :: skipn {k + 1} body)) ({h}) = false)\n"
                               "           by (vm_compute; reflexivity))\n"
                               f"  then idtac \"OWN\" \"{func}\" \"{key}\" \"ctl-body-refused\" else idtac \"OWN\" \"{func}\" \"{key}\" \"ctl-body-accepted\".\n")
                    wrote.append("body")
                    bodies += 1
                for w in wrote:
                    nctl[w] += 1
                if (func, key) in named:
                    named[(func, key)][6] = ",".join(wrote) or "-"
            # The moved credits: in every run, the call is handed what the local held in a
            # state the run was in at the stretch's first byte (`call_moved`). Controls, when
            # the stretch starts with the `local.get` of that local: the path from the NEXT
            # instruction (the value is not there yet), and the body with that `local.get`
            # reading another local.
            for p, r, n, a in sorted(set(moves.get(func, []))):
                key = f"{p}@{a}"
                out.append(f"  tryif (assert (Hc : call_moved Wasm.wasm {func} {a}%nat {p}%nat {n})\n"
                           f"           by (apply (call_moved_intro Wasm.wasm {func} {alloc} {r} {a}%nat {p}%nat {n} tree Ht);\n"
                           "               vm_compute; reflexivity); clear Hc)\n"
                           f"  then idtac \"OWN\" \"{func}\" \"{key}\" \"moved-run\" else idtac \"OWN\" \"{func}\" \"{key}\" \"moved-no\".\n")
                wrote = []
                first = ins[at[a]] if a in at else None
                if first is not None and first.op == 0x20 and first.imm == n and at[a] + 1 < len(ins):
                    a2 = ins[at[a] + 1].at - base
                    if a2 < p:
                        out.append(f"  tryif (assert (mtree_ok {alloc} {r} {a2}%nat {p}%nat tree {n} = false) by (vm_compute; reflexivity))\n"
                                   f"  then idtac \"OWN\" \"{func}\" \"{key}\" \"ctl-start-refused\" else idtac \"OWN\" \"{func}\" \"{key}\" \"ctl-start-accepted\".\n")
                        wrote.append("start")
                    other = next((l for l in used if l != n and l < 128), None)
                    if bodies < BODY_CTL and other is not None and n < 128 and first.end - first.at == 2:
                        k = a + 1
                        out.append(f"  tryif (assert (mtree_ok {alloc} {r} {a}%nat {p}%nat\n"
                                   f"                   (tree_or_nil types imps funcs (firstn {k} body ++ {other} :: skipn {k + 1} body)) {n} = false)\n"
                                   "           by (vm_compute; reflexivity))\n"
                                   f"  then idtac \"OWN\" \"{func}\" \"{key}\" \"ctl-body-refused\" else idtac \"OWN\" \"{func}\" \"{key}\" \"ctl-body-accepted\".\n")
                        wrote.append("body")
                        bodies += 1
                for w in wrote:
                    nctl[w] += 1
                if (func, "m" + key) in named:
                    named[(func, "m" + key)][6] = ",".join(wrote) or "-"
            # The frame as a whole, on the tree of the module's own bytes: the release rule's
            # (`tree_accepts`: every call's certificate, and the events shared) and the acquire
            # rule's (`tree_accepts_acquires`), GuardReleaseTreeClosed.v.
            if func in rframes:
                out.append(f"  tryif (assert (Hf : tree_accepts Wasm.wasm {func} fr_moves {CR.WINDOW}%nat {alloc} fr_rels fr_events fr_certs)\n"
                           f"           by (apply (tree_accepts_intro Wasm.wasm types imps funcs {func} body fr_moves {CR.WINDOW}%nat {alloc}\n"
                           "                        fr_rels fr_events fr_certs OwnOk.sections_ok);\n"
                           "               [ rewrite OwnOk.code_ok; vm_compute; reflexivity | vm_compute; reflexivity ]); clear Hf)\n"
                           f"  then idtac \"OWN\" \"{func}\" \"frame-release\" \"tree-accepts\" else idtac \"OWN\" \"{func}\" \"frame-release\" \"tree-no\".\n")
            if func in aframes:
                inc = aframes[func][0]
                out.append(f"  tryif (assert (Hf : tree_accepts_acquires Wasm.wasm {func} {CA.WINDOW}%nat {alloc} {inc} fa_names fa_certs fa_pairs)\n"
                           f"           by (apply (tree_accepts_acquires_intro Wasm.wasm types imps funcs {func} body {CA.WINDOW}%nat {alloc} {inc}\n"
                           "                        fa_names fa_certs fa_pairs OwnOk.sections_ok);\n"
                           "               [ rewrite OwnOk.code_ok; vm_compute; reflexivity | vm_compute; reflexivity ]); clear Hf)\n"
                           f"  then idtac \"OWN\" \"{func}\" \"frame-acquire\" \"tree-accepts\" else idtac \"OWN\" \"{func}\" \"frame-acquire\" \"tree-no\".\n")
            # A frame the cutter could not certify, with its refusal: no certificates at all make
            # the tree's rule accept it (`tree_refuses`, `tree_refuses_acquires`).
            if func in rrefused:
                out.append(f"  tryif (assert (Hf : tree_refuses Wasm.wasm {func} rr_moves {CR.WINDOW}%nat {alloc} rr_rels rr_events)\n"
                           f"           by (apply (tree_refuses_intro Wasm.wasm types imps funcs {func} body rr_moves {CR.WINDOW}%nat {alloc}\n"
                           "                        rr_rels rr_events rr_calls OwnOk.sections_ok);\n"
                           "               [ rewrite OwnOk.code_ok; vm_compute; reflexivity | vm_compute; reflexivity ]); clear Hf)\n"
                           f"  then idtac \"OWN\" \"{func}\" \"refusal-release\" \"tree-refuses\" else idtac \"OWN\" \"{func}\" \"refusal-release\" \"tree-no\".\n")
            if func in arefused:
                inc = arefused[func][0]
                out.append(f"  tryif (assert (Hf : tree_refuses_acquires Wasm.wasm {func} {CA.WINDOW}%nat {alloc} {inc} ra_names ra_pairs)\n"
                           f"           by (apply (tree_refuses_acquires_intro Wasm.wasm types imps funcs {func} body {CA.WINDOW}%nat {alloc} {inc}\n"
                           "                        ra_names ra_pairs ra_acquires OwnOk.sections_ok);\n"
                           "               [ rewrite OwnOk.code_ok; vm_compute; reflexivity | vm_compute; reflexivity ]); clear Hf)\n"
                           f"  then idtac \"OWN\" \"{func}\" \"refusal-acquire\" \"tree-refuses\" else idtac \"OWN\" \"{func}\" \"refusal-acquire\" \"tree-no\".\n")
            out.append("  exact I.\nQed.\n")
            with open(f"{d}/O_{func}.v", "w", encoding="utf-8") as f:
                f.write("".join(out))
            files += 1
    with open(f"{work}/own.tsv", "w", encoding="utf-8") as f:
        for r in rows:
            f.write("\t".join(r) + "\n")
    rel = [r for r in rows if r[3] == "release"]
    acq = [r for r in rows if r[3] == "acquire"]
    print(f"release calls of {count['release frames']} frame(s) with every call given a certificate "
          f"({count['release frames with a call given no certificate']} frame(s) with a call given none are not asked): "
          f"{len(rel)} call(s), {sum(1 for r in rel if r[4] == 'named')} with a holder, "
          f"{sum(1 for r in rel if r[4] == 'unnamed')} of an event that names nothing, "
          f"{sum(1 for r in rel if r[4] == 'moved')} of a moved credit (asked as `call_moved`)")
    print(f"acquires of {count['acquire frames']} frame(s): {len(acq)} with a holder and a call "
          f"({count['acquires not asked (two-call form or none placed)']} in the two-call form or not placed are not asked)")
    print(f"asked on the function's tree in {files} file(s); controls written: another local {nctl['local']}, "
          f"the same holder at another call {nctl['call']}, one byte of the body changed {nctl['body']}, "
          f"a moved credit's path from the next instruction {nctl['start']}")


if __name__ == "__main__":
    main()
