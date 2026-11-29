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

A second set, SA (SA.v, SA.tsv, SA.why, the line `SETA ...`), may besides hold a function whose
closed theorem names locals (`THM <f> kept-args`): proofs/GuardComposeArgs.v's `set_keeps_a`,
whose members come with the certificates of their writes (each file's `certs`, `is_judged_a`).

A third, SP (SP.v, SP.tsv, SP.why, the line `SETP ...`), is SA's with members that may besides
call a PART: an import of the module, or the function adequacy_goals.py proposed as the free
routine (calls.tsv's last column). proofs/GuardParts.v's `set_keeps_parts`: of a call of a part
the theorem takes a premise (it leaves the bytes asked about as it found them), as of the
allocator's; and the kernel computes, of the module's own bytes, that each part named is an
import or decodes to the proven free routine's tree. SP.prem lists the parts the members call:

  <function> <import <module.name> | free> <members that call it>

(the import's name is this script's reading of calls.tsv; the theorem names the number).

A fourth, SF (SF.v, SF.tsv, the line `SETF ...`), has SP's members when they call the free
routine: proofs/GuardFreeSet.v's `set_keeps_f`. A call of the free routine is there no premise:
it is a run of the routine's own tree (proofs/GuardFreeRun.v's `free_tree`, which the kernel
reads off the module's bytes at that number) that does not take the large free list's path.
The imports the members call stay premises.

A fifth, SR (SR.v, SR.tsv, the line `SETR ...`), is SF's with the allocator's calls runs of its
own tree too: proofs/GuardPartsRun.v's `set_keeps_p`. The kernel reads the allocator's tree off
the module's bytes and proves proofs/GuardAllocRun.v's `alloc_writes` of it (that file's one
script, run on this module's tree); a call of it is a run of that tree that makes no call,
grows no memory and enters no loop.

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
        "GuardFunction GuardCompose GuardSet GuardCalls GuardComposeArgs GuardParts.\n")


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
    every, calls, kinds = {}, {}, {}
    # The parts a set may take premises about (proofs/GuardParts.v): the module's imports, by
    # the name the reader read, and the function adequacy_goals.py proposed as the free routine.
    parts = {}
    for g, t in rows.items():
        _label, _g, kind, a, h, callees, bad, nw = t[:8]
        kinds[g] = kind
        if kind == "I":
            parts[g] = "import " + (t[8] if len(t) > 8 else "?")
        elif len(t) > 8 and t[8] == "F":
            parts[g] = "free"
        calls[g] = [] if callees == "-" else [int(c) for c in callees.split(",")]
        if a != "-":
            alloc, heap = int(a), h
        if bad == "1" or kind == "I":
            continue
        if kind == "T" and proved(d, f"T_{g}", f"THM {g} kept"):
            every[g] = ("T", int(nw))
        elif kind == "N" and proved(d, f"N_{g}", f"NOW {g} judged"):
            every[g] = ("N", int(nw))
        elif proved(d, f"T_{g}", f"THM {g} kept-args"):
            every[g] = ("A", int(nw))

    def one_set(name, line, cand, argsform, prem=(), free_run=False, alloc_run=False):
        """Choose the set among `cand`, write <name>.tsv / <name>.why, and <name>.v when it is
        not empty. `argsform`: GuardComposeArgs.v's statement (members with certificates).
        `prem`: the functions a member may besides call, a premise at each such call
        (GuardParts.v's statement; <name>.prem lists the ones the members do call).
        `free_run`: GuardFreeSet.v's statement -- the free routine is no premise, its calls are
        runs of its own tree; written only when the members call exactly one such function.
        `alloc_run` (with `free_run`): GuardPartsRun.v's statement -- the allocator's calls are
        runs of its own tree too."""
        member = set(cand) - {alloc} - set(prem)
        changed = True
        while changed:
            changed = False
            for g in sorted(member):
                if any(c != alloc and c not in member and c not in prem for c in calls[g]):
                    member.discard(g)
                    changed = True
        why = collections.Counter()
        for g in sorted(set(cand) - member):
            if cand[g][1] == 0:
                continue
            for c in calls[g]:
                if c == alloc or c in member or c in prem:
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
        with open(f"{d}/{name}.why", "w", encoding="utf-8") as f:
            for k, v in why.most_common():
                f.write(f"WHY {k}\t{v}\n")
        order = sorted(member)
        if free_run and len({c for g in order for c in calls[g] if c in prem and prem[c] == "free"}) != 1:
            # No member calls the free routine: the statement would say no more than SP's.
            # An empty list: no set proposed.
            open(f"{d}/{name}.tsv", "w", encoding="utf-8").close()
            return
        with open(f"{d}/{name}.tsv", "w", encoding="utf-8") as f:
            for g in order:
                f.write(f"{g}\t{cand[g][0]}\t{cand[g][1]}\t{1 if any(c in member for c in calls[g]) else 0}\n")
        # The parts the members call: the list the theorem names, no longer than it must be.
        called = sorted({c for g in order for c in calls[g] if c in prem})
        if prem:
            with open(f"{d}/{name}.prem", "w", encoding="utf-8") as f:
                for c in called:
                    if free_run and prem[c] == "free":
                        continue        # no premise: its calls are runs of its tree
                    f.write(f"{c}\t{prem[c]}\t{sum(1 for g in order if c in calls[g])}\n")
        if not order or alloc is None:
            return
        frees = [c for c in called if prem[c] == "free"] if prem else []
        # A function with a theorem that names locals has its file under T_ as well.
        mod = {g: ("N" if cand[g][0] == "N" else "T") + f"_{g}" for g in order}
        out = [HEAD, "From AlmideTrust Require StructuralRuntime StructuralDecode StructuralShipped.\n" if prem else "",
               "From AlmideTrust Require Import GuardFreeRun GuardFreeSet.\n" if free_run else "",
               "From AlmideTrust Require Import GuardAllocRun GuardPartsRun.\n" if alloc_run else "",
               "From W Require " + ("M " if free_run else "") + "Wasm Ok" + "".join(f" {mod[g]}" for g in order) + ".\n",
               "Import ListNotations.\nOpen Scope Z_scope.\n\n"]
        if free_run:
            # The free routine's calls are runs of its own tree (GuardFreeRun.v's `free_tree`):
            # the kernel reads that tree off the module's bytes at the routine's number. The
            # other parts the members call are imports, a premise at each call as before.
            fr = frees[0]
            imps = [c for c in called if c != fr]
            lst = "[" + "; ".join(f"({g}, {mod[g]}.certs)" for g in order) + "]"
            out += [f"Definition parts : list Z := [{'; '.join(str(c) for c in imps)}].\n",
                    f"Definition members : list (Z * list wcert) := {lst}.\n\n",
                    "Lemma parts_ok : Forall (fun x => is_import Wasm.wasm x = true) parts.\nProof.\n  unfold parts.\n"]
            for _c in imps:
                out.append("  apply Forall_cons; [unfold is_import; rewrite Ok.code_ok; vm_compute; reflexivity |].\n")
            out += ["  exact (Forall_nil _).\nQed.\n\n",
                    f"Lemma free_ok : free_shipped Wasm.wasm {fr}.\nProof.\n"
                    f"  apply (module_tree_intro Wasm.wasm M.types M.imps M.funcs {fr} StructuralDecode.free_bytes free_tree "
                    "Ok.sections_ok);\n"
                    "    [ rewrite Ok.code_ok; vm_compute; reflexivity | vm_compute; reflexivity | vm_compute; reflexivity ].\n"
                    "Qed.\n\n",
                    f"Lemma heap_high : 100 <= {heap}.\nProof. vm_compute. discriminate. Qed.\n\n"]
            if alloc_run:
                # The allocator's tree, as the kernel reads it off the module's bytes (its
                # body is Ok.v's hint), and GuardAllocRun.v's theorem of that tree, by that
                # file's one script.
                out += ["Definition atree : list node :=\n"
                        "  Eval vm_compute in tree_or_nil M.types M.imps M.funcs Ok.alloc_bytes.\n\n",
                        "Lemma atree_writes : alloc_writes atree.\nProof. alloc_auto atree. Qed.\n\n",
                        f"Lemma atree_ok : alloc_shown Wasm.wasm {alloc} atree.\nProof.\n  split.\n"
                        f"  - apply (module_tree_intro Wasm.wasm M.types M.imps M.funcs {alloc} Ok.alloc_bytes atree "
                        "Ok.sections_ok);\n"
                        "      [ rewrite Ok.code_ok; vm_compute; reflexivity | vm_compute; reflexivity "
                        "| vm_compute; reflexivity ].\n"
                        "  - exact atree_writes.\nQed.\n\n",
                        f"Theorem set : set_keeps_p Wasm.wasm {alloc} {fr} parts members.\nProof.\n",
                        f"  apply (set_keeps_p_intro Wasm.wasm {alloc} {fr} atree ({heap}) parts members Ok.memory_ok free_ok "
                        "parts_ok atree_ok Ok.heap_ok heap_high).\n"]
            else:
                out += [f"Theorem set : set_keeps_f Wasm.wasm {alloc} {fr} parts members.\nProof.\n",
                        f"  apply (set_keeps_f_intro Wasm.wasm {alloc} {fr} ({heap}) parts members Ok.memory_ok free_ok "
                        "parts_ok Ok.heap_ok heap_high).\n"]
            out.append("  - unfold set_closed_a, closed_in, members, parts. cbn [map fst app].\n")
        elif argsform and prem:
            lst = "[" + "; ".join(f"({g}, {mod[g]}.certs)" for g in order) + "]"
            out += [f"Definition parts : list Z := [{'; '.join(str(c) for c in called)}].\n",
                    f"Definition members : list (Z * list wcert) := {lst}.\n\n"]
            # Each part is an import or the free routine: the kernel computes which, of the
            # module's own bytes. The free routine's body is given as a hint (what the kernel
            # reads at that number), and must decode to the proven tree.
            for c in called:
                if prem[c] == "free":
                    out.append(f"Definition free_{c} : list Z :=\n  Eval vm_compute in "
                               f"match body_at Ok.code_v {c} with Some bs => bs | None => [] end.\n")
            out.append("\nLemma parts_ok : Forall (is_part Wasm.wasm) parts.\nProof.\n  unfold parts.\n")
            for c in called:
                if prem[c] == "free":
                    out.append(f"  apply Forall_cons; [right; exists free_{c}; split; "
                               "[rewrite Ok.code_ok; vm_compute; reflexivity | vm_compute; reflexivity] |].\n")
                else:
                    out.append("  apply Forall_cons; [left; unfold is_import; rewrite Ok.code_ok; vm_compute; reflexivity |].\n")
            out += ["  exact (Forall_nil _).\nQed.\n\n",
                    f"Theorem set : set_keeps_parts Wasm.wasm {alloc} parts members.\nProof.\n",
                    f"  apply (set_keeps_parts_intro Wasm.wasm {alloc} ({heap}) parts members parts_ok Ok.memory_ok Ok.heap_ok).\n",
                    "  - unfold set_closed_a, closed_in, members, parts. cbn [map fst app].\n"]
        elif argsform:
            lst = "[" + "; ".join(f"({g}, {mod[g]}.certs)" for g in order) + "]"
            out += [f"Definition members : list (Z * list wcert) := {lst}.\n\n",
                    f"Theorem set : set_keeps_a Wasm.wasm {alloc} [] members.\nProof.\n",
                    f"  apply (set_keeps_a_intro Wasm.wasm {alloc} ({heap}) [] members Ok.memory_ok Ok.heap_ok).\n",
                    "  - unfold set_closed_a, closed_in, members. cbn [map fst app].\n"]
        else:
            lst = "[" + "; ".join(str(g) for g in order) + "]"
            out += [f"Definition members : list Z := {lst}.\n\n",
                    f"Theorem set : set_keeps Wasm.wasm {alloc} members.\nProof.\n",
                    f"  apply (set_keeps_intro Wasm.wasm {alloc} ({heap}) members Ok.memory_ok Ok.heap_ok).\n",
                    "  - unfold set_closed, closed_in, members.\n"]
        for g in order:
            out.append(f"    refine (Forall_cons _ (ex_intro _ {mod[g]}.tree (conj {mod[g]}.tree_ok _)) _); "
                       "[vm_compute; reflexivity |].\n")
        out.append("    exact (Forall_nil _).\n  - unfold " + ("set_judged_a" if argsform else "set_judged") + ", members.\n")
        for g in order:
            out.append(f"    apply Forall_cons; [exact {mod[g]}." + ("is_judged_a" if argsform else "is_judged") + " |].\n")
        out.append("    exact (Forall_nil _).\nQed.\n\nPrint Assumptions set.\n\n")
        with_w = sum(1 for g in order if cand[g][1] > 0)
        calling = sum(1 for g in order if any(c in member for c in calls[g]))
        # The first number is the kernel's count of the list the theorem names; the other
        # two are this script's (<name>.tsv).
        out.append("Goal True. let n := eval vm_compute in (Z.of_nat (length members)) in "
                   f"idtac \"{line}\" n \"{with_w}\" \"{calling}\". exact I. Qed.\n")
        with open(f"{d}/{name}.v", "w", encoding="utf-8") as f:
            f.write("".join(out))

    # S: no member's theorem names a local (GuardSet.v). SA: a member may write the twelve
    # bytes at an address it was handed (GuardComposeArgs.v).
    # SP: besides, a member may call an import or the free routine, a premise at each such
    # call (GuardParts.v).
    one_set("S", "SET", {g: v for g, v in every.items() if v[0] != "A"}, False)
    one_set("SA", "SETA", every, True)
    one_set("SP", "SETP", every, True, parts)
    # SF: SP's members, the free routine's calls accounted for by runs of its own tree
    # (GuardFreeSet.v); the imports stay premises.
    one_set("SF", "SETF", every, True, parts, True)
    # SR: the same, the allocator's calls too accounted for by runs of its own tree
    # (GuardPartsRun.v): no premise is left about either routine's code.
    one_set("SR", "SETR", every, True, parts, True, True)


if __name__ == "__main__":
    main()
