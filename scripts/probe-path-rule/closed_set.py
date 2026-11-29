#!/usr/bin/env python3
"""Choose, for one module, the set of its functions the kernel is asked ONE theorem about
through their calls (proofs/GuardSet.v's `set_keeps`), and write that question.

  closed_set.py <adq dir> <label>

Run after the kernel answered the module's T_<function>.v and N_<function>.v
(adequacy_goals.py; <adq dir>/calls.tsv lists every function with what it calls). Untrusted:
it only proposes a set. A candidate is a function whose file compiled with its line and with
no axiom -- `THM <f> kept` (every writing instruction judged, no local named) or `NOW <f>
judged` (no writing instruction). The set is the largest set of candidates in which every
member calls, directly, only the allocator or a member (none has a call through a table or
`memory.grow`: adequacy_goals.py asks no N file of one, and closedness below refuses a T one).

<adq dir>/<label>/S.v then states `set_keeps Wasm.wasm <allocator> [<members>]` and proves it
from the members' own lemmas: `tree_ok` and a kernel computation (`calls_only`) for
closedness, `is_judged` for judgedness. It compiles or it does not; when it does it prints
what it rests on and

  SET <members> <members with a writing instruction> <members that call a member>

No S.v is written when the set is empty. <adq dir>/<label>/S.tsv lists the members proposed
(function, T | N, writing instructions, whether it calls a member), and S.why, for the
candidates with a writing instruction left out, what they call that kept them out (a count
per caller and callee; this script's reading, not the kernel's):

  WHY <an import | a call through a table or memory.grow inside | a theorem that names a local
       | a write no statement is asked of | a write at what a local it assigns holds
       | a write not judged | not read | a candidate left out> <count>
"""
import collections
import os
import sys

HEAD = ("From Stdlib Require Import ZArith List.\n"
        "From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef "
        "GuardPathAdequate GuardAcquire GuardTag GuardStatic GuardHeader GuardRulesAdequate GuardModule GuardWrites "
        "GuardFunction GuardCompose GuardSet.\n")


def proved(d, name, line):
    """The file compiled, printed its line, and its theorem rests on no axiom."""
    try:
        rc = open(f"{d}/{name}.rc", encoding="utf-8").read().split()
        adq = open(f"{d}/{name}.adq", encoding="utf-8").read().splitlines()
    except OSError:
        return False
    return (rc[:1] == ["0"] and line in adq and "Closed under the global context" in adq
            and not any(a.startswith("Axioms:") for a in adq))


def has_line(path, line):
    try:
        return line in open(path, encoding="utf-8").read().splitlines()
    except OSError:
        return False


def main():
    work, label = sys.argv[1:3]
    d = f"{work}/{label}"
    rows = {}
    for raw in open(f"{work}/calls.tsv", encoding="utf-8"):
        t = raw.rstrip("\n").split("\t")
        if t[0] == label:
            rows[int(t[1])] = t
    alloc = heap = None
    cand, calls, kinds = {}, {}, {}
    for g, t in rows.items():
        _label, _g, kind, a, h, callees, bad, nw = t[:8]
        kinds[g] = kind
        calls[g] = [] if callees == "-" else [int(c) for c in callees.split(",")]
        if a != "-":
            alloc, heap = int(a), h
        if bad == "1" or kind == "I":
            continue
        if kind == "T" and proved(d, f"T_{g}", f"THM {g} kept"):
            cand[g] = ("T", int(nw))
        elif kind == "N" and proved(d, f"N_{g}", f"NOW {g} judged"):
            cand[g] = ("N", int(nw))
    member = set(cand) - {alloc}
    changed = True
    while changed:
        changed = False
        for g in sorted(member):
            if any(c != alloc and c not in member for c in calls[g]):
                member.discard(g)
                changed = True
    why = collections.Counter()
    for g in sorted(set(cand) - member):
        if cand[g][1] == 0:
            continue
        for c in calls[g]:
            if c == alloc or c in member:
                continue
            if c in cand:
                why["a candidate left out"] += 1
            elif c not in rows:
                why["not read"] += 1
            elif kinds[c] == "I":
                why["an import"] += 1
            elif rows[c][6] == "1":
                why["a call through a table or memory.grow inside"] += 1
            elif proved(d, f"T_{c}", f"THM {c} kept-args") or proved(d, f"T_{c}", f"THM {c} kept-given"):
                why["a theorem that names a local"] += 1
            elif not os.path.exists(f"{d}/T_{c}.rc"):
                why["a write no statement is asked of"] += 1
            elif has_line(f"{d}/K_{c}.adq", f"WHOLE {c} kept-held"):
                why["a write at what a local it assigns holds"] += 1
            else:
                why["a write not judged"] += 1
    with open(f"{d}/S.why", "w", encoding="utf-8") as f:
        for k, v in why.most_common():
            f.write(f"WHY {k}\t{v}\n")
    order = sorted(member)
    with open(f"{d}/S.tsv", "w", encoding="utf-8") as f:
        for g in order:
            f.write(f"{g}\t{cand[g][0]}\t{cand[g][1]}\t{1 if any(c in member for c in calls[g]) else 0}\n")
    if not order or alloc is None:
        return
    mod = {g: f"{cand[g][0]}_{g}" for g in order}
    lst = "[" + "; ".join(str(g) for g in order) + "]"
    out = [HEAD, "From W Require Wasm Ok" + "".join(f" {mod[g]}" for g in order) + ".\n",
           "Import ListNotations.\nOpen Scope Z_scope.\n\n",
           f"Definition members : list Z := {lst}.\n\n",
           f"Theorem set : set_keeps Wasm.wasm {alloc} members.\nProof.\n",
           f"  apply (set_keeps_intro Wasm.wasm {alloc} ({heap}) members Ok.memory_ok Ok.heap_ok).\n",
           "  - unfold set_closed, closed_in, members.\n"]
    for g in order:
        out.append(f"    refine (Forall_cons _ (ex_intro _ {mod[g]}.tree (conj {mod[g]}.tree_ok _)) _); "
                   "[vm_compute; reflexivity |].\n")
    out.append("    exact (Forall_nil _).\n  - unfold set_judged, members.\n")
    for g in order:
        out.append(f"    apply Forall_cons; [exact {mod[g]}.is_judged |].\n")
    out.append("    exact (Forall_nil _).\nQed.\n\nPrint Assumptions set.\n\n")
    with_w = sum(1 for g in order if cand[g][1] > 0)
    calling = sum(1 for g in order if any(c in member for c in calls[g]))
    # The first number is the kernel's count of the list the theorem names; the other two
    # are this script's (S.tsv).
    out.append("Goal True. let n := eval vm_compute in (Z.of_nat (length members)) in "
               f"idtac \"SET\" n \"{with_w}\" \"{calling}\". exact I. Qed.\n")
    with open(f"{d}/S.v", "w", encoding="utf-8") as f:
        f.write("".join(out))


if __name__ == "__main__":
    main()
