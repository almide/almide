#!/usr/bin/env python3
"""Ask the kernel, per call the two ownership rules gave a holder, the statement about EVERY RUN
of the function (proofs/GuardOwnAdequate.v's `rtree_ok`, whose theorem is `release_adequate`).

  own_goals.py <adq dir> <label>=<module.wasm>=<release cut file>[=<acquire cut file>] [...]

<release cut file> is cut_releases.py's output for the module (`RELEASE ...` lines), <acquire
cut file> cut_acquires.py's (`FRAME ...` lines). The rules' own answers are about the bytes of
a window and GuardPath.v's machine (`rnode_sound`, `node_sound`); here the same holder is asked
on the path the function's TREE gives from the window's first byte to the call, through calls
of other functions. Untrusted: this script only writes the questions, from the certificates the
cutters proposed.

A release frame is taken when every one of its live release calls has a certificate. A
certificate `N<event>:<holder>:<start byte>` names a holder (`L<local>`,
`W<local>.<offset>`, `G<global>`); `F<event>` (an event that names nothing) names none, and
nothing is asked of that call. An acquire's certificate `L<local>:<start>:<call>`,
`C<local>.<offset>:<start>:<call>` or `G<global>:<start>:<call>` names the holder, the
window's first byte and which call of the rc_inc routine it ends in; the two-call form (`R...`)
and `?` are not asked. An acquire's window may start inside an arm of an `if` the call stands
after (one way to the call): the tree gives no path for such a window, and the answer is `no`.

Writes <adq dir>/<label>/O_<function>.v -- beside adequacy_goals.py's M.v, and B_<function>.v
(written here when it is not there) -- which prints, once,

  OWN <function> read | unread          the body is read as a tree
  OWN <function> apart | not-apart      no two of its instructions start at one byte (`incb`)

and per call asked (`<call byte>@<window's first byte>`)

  OWN <function> <call>@<start> run     `rtree_ok` holds: by `release_adequate`, in every run of
                                        the function that comes to the call with an operand on
                                        its stack, the operand is the holder's value there
  OWN <function> <call>@<start> no      the kernel did not compute it (the tree gives no such
                                        path, or the path does not leave the holder's expression)
  OWN <function> <call>@<start> ctl-refused | ctl-accepted
                                        the CONTROL: the same question with a holder the call is
                                        not handed (a local no function has); the kernel computes
                                        that `rtree_ok` is false of it, or it does not

and <adq dir>/own.tsv: label, function, `<call>@<start>` (or the call byte alone), `release` |
`acquire`, `named` | `unnamed`, holder.
"""
import os
import re
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import wasm_read as W
import cut_releases as CR

HEAD = ("From Stdlib Require Import ZArith List.\n"
        "From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef "
        "GuardPathAdequate GuardAcquire GuardTag GuardStatic GuardHeader GuardRulesAdequate GuardModule GuardRelease "
        "GuardThrough GuardOwnAdequate.\n")
OPEN = "Import ListNotations.\nOpen Scope Z_scope.\n\n"
NAMED = re.compile(r"^N(\d+):(L(\d+)|W(\d+)\.(\d+)|G(\d+)):(\d+)$")
FREE = re.compile(r"^F(\d+)$")
ACQ = re.compile(r"^(L(\d+)|C(\d+)\.(\d+)|G(\d+)):(\d+):(\d+)$")
# A local no function of the corpus has: the control's holder.
NO_LOCAL = 1000000


def main():
    work = sys.argv[1]
    rows, files = [], 0
    count = {"release frames": 0, "release frames with a call given no certificate": 0, "acquire frames": 0,
             "acquires not asked (two-call form or none placed)": 0}
    for arg in sys.argv[2:]:
        parts = arg.split("=")
        label, wasm, cut = parts[:3]
        acut = parts[3] if len(parts) > 3 else None
        m = W.Module(wasm)
        d = f"{work}/{label}"
        os.makedirs(d, exist_ok=True)
        asks = {}        # function -> (position, allocator, [(call byte, callee, holder, start)])
        for line in open(cut, encoding="utf-8"):
            if not line.startswith("RELEASE ") or line.count("|") != 5:
                continue
            head, rels, _evs, certs, _body, _refusal = line.split("|")
            _, pos, func, alloc, _placed = head.split()
            cs = certs.split()
            if "?" in cs:
                count["release frames with a call given no certificate"] += 1
                continue
            pos, rel = int(pos), [int(x) for x in rels.split()]
            ins = W.instructions(m, pos)
            base = ins[0].at
            live = CR.liveness(ins)
            calls = [j for j, x in enumerate(ins) if x.op in (0x10, 0x12) and x.imm in rel and live[j]]
            if len(calls) != len(cs):
                sys.exit(f"{cut}: frame {pos}: {len(cs)} certificate(s) for {len(calls)} call(s)")
            count["release frames"] += 1
            for j, c in zip(calls, cs):
                p = ins[j].at - base
                n = NAMED.match(c)
                if n:
                    h = (f"RLocal {n.group(3)}" if n.group(3) is not None
                         else f"RWord {n.group(4)} {n.group(5)}" if n.group(4) is not None else f"RGlobal {n.group(6)}")
                    asks.setdefault(func, (pos, alloc, []))[2].append((p, ins[j].imm, h, int(n.group(7))))
                    rows.append((label, func, f"{p}@{n.group(7)}", "release", "named", h))
                elif FREE.match(c):
                    rows.append((label, func, str(p), "release", "unnamed", "-"))
                else:
                    sys.exit(f"{cut}: not a certificate: {c}")
        for line in (open(acut, encoding="utf-8") if acut and os.path.exists(acut) else []):
            if not line.startswith("FRAME ") or line.count("|") != 5:
                continue
            head, _names, certs, _alts, _body, _refusal = line.split("|")
            _, pos, func, alloc, inc, _placed, _ncalls = head.split()
            pos, inc = int(pos), int(inc)
            ins = W.instructions(m, pos)
            base = ins[0].at
            calls = [j for j, x in enumerate(ins) if x.op == 0x10 and x.imm == inc]
            count["acquire frames"] += 1
            for c in certs.split():
                a = ACQ.match(c)
                if not a or int(a.group(7)) >= len(calls):
                    count["acquires not asked (two-call form or none placed)"] += 1
                    continue
                h = (f"RLocal {a.group(2)}" if a.group(2) is not None
                     else f"RWord {a.group(3)} {a.group(4)}" if a.group(3) is not None else f"RGlobal {a.group(5)}")
                p = ins[calls[int(a.group(7))]].at - base
                asks.setdefault(func, (pos, alloc, []))[2].append((p, inc, h, int(a.group(6))))
                rows.append((label, func, f"{p}@{a.group(6)}", "acquire", "named", h))
        if asks and not os.path.exists(f"{d}/M.v"):
            # The sections the kernel makes the function's tree with, as adequacy_goals.py
            # writes them (it is not run first when this script is run on its own).
            secs = CR.sections(m.bytes)
            with open(f"{d}/M.v", "w", encoding="utf-8") as f:
                f.write("From Stdlib Require Import ZArith List.\n" + OPEN
                        + "".join(f"Definition {name} : list Z := [{'; '.join(str(b) for b in secs.get(sid, b''))}].\n"
                                  for name, sid in (("types", 1), ("imps", 2), ("funcs", 3))))
        for func, (pos, alloc, qs) in asks.items():
            if not os.path.exists(f"{d}/B_{func}.v"):
                ins = W.instructions(m, pos)
                body = m.bytes[ins[0].at:ins[-1].end]
                with open(f"{d}/B_{func}.v", "w", encoding="utf-8") as f:
                    f.write("From Stdlib Require Import ZArith List.\n" + OPEN
                            + f"Definition body : list Z := [{'; '.join(str(b) for b in body)}].\n")
            out = [HEAD, f"From W Require Import M B_{func}.\n", OPEN,
                   "Definition tree : list node := tree_or_nil types imps funcs body.\n\nGoal True.\n",
                   "  tryif (assert (tree_read types imps funcs body = true) by (vm_compute; reflexivity))\n"
                   f"  then idtac \"OWN\" \"{func}\" \"read\" else idtac \"OWN\" \"{func}\" \"unread\".\n",
                   "  tryif (assert (incb (poss tree) = true) by (vm_compute; reflexivity))\n"
                   f"  then idtac \"OWN\" \"{func}\" \"apart\" else idtac \"OWN\" \"{func}\" \"not-apart\".\n"]
            for p, r, h, a in sorted(set(qs)):
                key = f"{p}@{a}"
                out.append(f"  tryif (assert (rtree_ok {alloc} {r} {a}%nat {p}%nat tree ({h}) = true) by (vm_compute; reflexivity))\n"
                           f"  then idtac \"OWN\" \"{func}\" \"{key}\" \"run\" else idtac \"OWN\" \"{func}\" \"{key}\" \"no\".\n")
                out.append(f"  tryif (assert (rtree_ok {alloc} {r} {a}%nat {p}%nat tree (RLocal {NO_LOCAL}) = false) by (vm_compute; reflexivity))\n"
                           f"  then idtac \"OWN\" \"{func}\" \"{key}\" \"ctl-refused\" else idtac \"OWN\" \"{func}\" \"{key}\" \"ctl-accepted\".\n")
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
          f"{sum(1 for r in rel if r[4] == 'unnamed')} of an event that names nothing")
    print(f"acquires of {count['acquire frames']} frame(s): {len(acq)} with a holder and a call "
          f"({count['acquires not asked (two-call form or none placed)']} in the two-call form or not placed are not asked)")
    print(f"asked on the function's tree in {files} file(s), each with a control")


if __name__ == "__main__":
    main()
