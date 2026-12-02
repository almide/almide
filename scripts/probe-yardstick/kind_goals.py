#!/usr/bin/env python3
"""THE FIFTH RULE'S LISTS AGAINST THE KINDS OF WHAT IS CALLED: one statement per module.

    kind_goals.py <prov dir> <part dir> <out dir>
    kind_goals.py <prov dir> - <out dir> --given <tools dir> <corpus dir>
    kind_goals.py <prov dir> - <out dir> --heap <tools dir> <corpus dir>

A module's statement of the fifth rule (<prov dir>/PV_<n>.v, compiled: prov_goals.py) holds the lists
`ASKS` its kernel computed and accepted; its statement of the routines (<part dir>/PT_<m>.v, compiled:
part_goals.py) holds the answers `ANS` its kernel computed -- which functions are the five routines, and
which their parts. Neither statement has both. The statement written here REQUIRES THE TWO COMPILED
STATEMENTS and asks proofs/GuardPartOnce.v's `own_kinds` of the lists of the one and the answers of the
other: nothing is copied by a tool but the allocator's index (read from the text of the first statement,
where every column of that statement uses it), and the kernel is asked first that the two statements are
of the same bytes (`same_module`).

A module with a statement of the fifth rule and none of the routines (no candidate for a routine was
found in it) is asked with no routine of the five (`own_kinds_given ... [] []`): the answers would have
said `true` of none.

Each statement asks, with `own_kinds` (1039) and in the same computation (`own_both`: the module's trees and
their kinds are read once), `own_reach` (1042): how far a rule that follows calls into functions of the code
could reach, at eight levels of what a function may hold -- an upper bound, of the same lists and the same
routines; and `start_ok` of the allocator the fifth rule's statement names (1041). When the fifth rule's
statement states its lists as one proposition, a third column in that computation (`own_trio`), `own_args`
(1043): what the functions that are of the wider shape but for calls of the bodies that take a reference,
give a block up or free HAND those bodies, by the fifth rule's own analysis run at the calls.

`--heap`: WITHOUT the routines' statements, and no preview. The statement hands the kernel the tool's
candidates for the five routines (part_goals.py's `candidates`: what a statement of the routines would ask of
them) and the kernel computes the five heap lists of them itself, in the computation of the columns
(proofs/GuardPartOnce.v's `own_trio_heap`; `own_trio_heap_all`: the columns are those asked of the answers of
a statement of the routines that asks the same candidates). For a run that writes no statement of the
routines.

`--given`: a PREVIEW without the routines' statements. The five routines and their parts are then THE
TOOL'S CANDIDATES (part_goals.py's `candidates`, read from <corpus dir>/<label>.wasm), not a kernel's
answers: more functions than the kernel says `true` of, so fewer trees counted as the code.

Writes <out dir>/KV_<n>.v and <out dir>/index.tsv:  KV_<n>  <label>  PV_<n>  PT_<m> | - | given
"""
import os
import re
import sys

HEAD = """From Stdlib Require Import ZArith List Bool.
From AlmideTrust Require Import GuardWasmRef GuardProv GuardProvClosed GuardPartHeapStart GuardPartOwnShape
  GuardPartOnce.
"""
TAIL = """Import ListNotations.
Open Scope Z_scope.
"""


def labels(d, prefix):
    """label -> goal, of the goals of <d>/index.tsv that are a module's own statement and are compiled."""
    out = {}
    for line in open(f"{d}/index.tsv", encoding="utf-8"):
        f = line.rstrip("\n").split("\t")
        if len(f) < 2 or not re.fullmatch(prefix + r"_\d+", f[0]):
            continue
        if os.path.exists(f"{d}/{f[0]}.vo"):
            out.setdefault(f[1], f[0])
    return out


def allocator(path):
    """The allocator's index the statement of the fifth rule was written with; and the loop bound of the
    proposition it states (None when it states none: its lists were not accepted as one proposition)."""
    text = open(path, encoding="utf-8").read()
    m = re.search(r"own_count wasm (\d+) ASKS", text)
    k = re.search(r"Definition stated : module_prov wasm (\d+) (\d+) (\d+) Sm ASKS", text)
    return (int(m.group(1)) if m else None), (int(k.group(2)) if k and m and k.group(1) == m.group(1) else None)


def lit(xs):
    return "[" + "; ".join(str(x) for x in xs) + "]"


def main():
    prov, part, out = sys.argv[1], sys.argv[2], sys.argv[3]
    given = None
    heap = False
    if len(sys.argv) > 4:
        if sys.argv[4] not in ("--given", "--heap") or len(sys.argv) != 7:
            sys.exit(__doc__)
        heap = sys.argv[4] == "--heap"
        tools, corpus = sys.argv[5], sys.argv[6]
        sys.argv[1:] = [tools]                        # part_goals.py reads its tools' directory from there
        sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
        import part_goals as G
        import wasm_read as W
        given = (G, W, corpus)
    pv = labels(prov, "PV")
    pt = labels(part, "PT") if part != "-" else {}
    n = both = lone = skipped = 0
    with open(f"{out}/index.tsv", "w", encoding="utf-8") as idx:
        for label in sorted(pv):
            g = pv[label]
            al, loop = allocator(f"{prov}/{g}.v")
            if al is None:
                skipped += 1
                continue
            goal = f"KV_{n:05d}"
            n += 1
            body = HEAD + f"Require {g}.\n"
            if given:
                G, W, corpus = given
                m = W.Module(f"{corpus}/{label.removesuffix('.almd')}.wasm") if os.path.exists(
                    f"{corpus}/{label.removesuffix('.almd')}.wasm") else W.Module(f"{corpus}/{label}.wasm")
                cands = G.candidates(m)
                if heap:
                    def tups(rows):
                        return "[" + "; ".join("(" + ", ".join(str(v) for v in c) + ")" for c in rows) + "]"
                    # the five lists a statement of the routines asks its heap lists of (part_goals.py's `write`)
                    ms = [(f,) + d1 + d2 for kd, _k, f, _i, d1, d2 in cands if kd == "mset"]
                    p8 = [(f,) + d1 for kd, _k, f, _i, d1, _d2 in cands if kd == "push8"]
                    rs = [(f,) + d1 + (d2,) for kd, _k, f, _i, d1, d2 in cands if kd == "resv"]
                    mn = [(f, al_) for kd, _k, f, _i, al_, _d2 in cands if kd == "mnew"]
                    jc = [(f, callee) for kd, _k, f, _i, callee, _park in cands if kd == "concat"]
                    five5 = f"{tups(ms)} {tups(p8)} {tups(rs)} {tups(mn)} {tups(jc)}"
                    body += TAIL
                    expr = (f"own_both_heap {g}.wasm {five5} {al} {g}.ASKS" if loop is None else
                            f"own_trio_heap {g}.wasm {five5} {al} {loop}%nat {g}.Sm {g}.ASKS")
                    expr2 = f"own_reach2_heap {g}.wasm {five5} {al} {g}.ASKS"
                    how = "heap"
                else:
                    five, parts = [], []
                    for kind, _k, f, _i, d1, d2 in cands:
                        if kind == "mset":
                            five.append(f)
                            parts += [f] + list(d1) + list(d2)      # (alloc, release, insert) + (cmp, bal, ra, rb)
                        elif kind == "push8":
                            five.append(f)
                            parts += [f] + list(d1)                 # (alloc, copy, release)
                        elif kind == "resv":
                            five.append(f)
                            parts += [f, d1[0], d1[1], d1[3]]       # (alloc, copy, exit, release): the exit is no part
                        elif kind in ("mnew", "concat"):
                            five.append(f)
                            parts += [f, d1]
                    body += TAIL
                    expr = (f"own_both_given {g}.wasm {lit(five)} {lit(parts)} {al} {g}.ASKS" if loop is None else
                            f"own_trio_given {g}.wasm {lit(five)} {lit(parts)} {al} {loop}%nat {g}.Sm {g}.ASKS")
                    expr2 = f"own_reach2_given {g}.wasm {lit(five)} {lit(parts)} {al} {g}.ASKS"
                    how = "given"
            elif label in pt:
                t = pt[label]
                body += (f"Require {t}.\n" + TAIL
                         + f"Example same_module : {g}.wasm = {t}.wasm.\n"
                         + f"Proof. vm_cast_no_check (@eq_refl (list Z) {g}.wasm). Qed.\n")
                expr = (f"own_both {g}.wasm {t}.ANS {al} {g}.ASKS" if loop is None else
                        f"own_trio {g}.wasm {t}.ANS {al} {loop}%nat {g}.Sm {g}.ASKS")
                expr2 = f"own_reach2 {g}.wasm {t}.ANS {al} {g}.ASKS"
                how = t
                both += 1
            else:
                body += TAIL
                expr = (f"own_both_given {g}.wasm [] [] {al} {g}.ASKS" if loop is None else
                        f"own_trio_given {g}.wasm [] [] {al} {loop}%nat {g}.Sm {g}.ASKS")
                expr2 = f"own_reach2_given {g}.wasm [] [] {al} {g}.ASKS"
                how = "-"
                lone += 1
            # THE TWO COLUMNS, the module's trees and their kinds read once (proofs/GuardPartOnce.v's `own_both`: its
            # halves are `own_kinds` -- `own_both_kinds` -- and `own_reach` -- `own_both_reach`). The second is HOW FAR A
            # RULE THAT FOLLOWS CALLS COULD REACH: an upper bound, of the same lists and the same routines
            # With the loop bound of the proposition the fifth rule's statement states, a third column in the same
            # computation (`own_trio`): WHAT THE ROUTINES ARE HANDED -- the fifth rule's own analysis, run with that
            # statement's summaries and that bound, at the calls of the bodies that take a reference, give a block up
            # or free (`own_args`). Without one (the lists were not stated as one proposition): the two columns
            if loop is None:
                body += (f"Definition BOTH : list nat * list nat := Eval vm_compute in ({expr}).\n"
                         "Eval vm_compute in (1039, fst BOTH).\nEval vm_compute in (1042, snd BOTH).\n")
            else:
                body += (f"Definition ALL : list nat * list nat * list nat := Eval vm_compute in ({expr}).\n"
                         "Eval vm_compute in (1039, fst (fst ALL)).\nEval vm_compute in (1042, snd (fst ALL)).\n"
                         "Eval vm_compute in (1043, snd ALL).\n")
            # THE NUMBERS AS EQUALITIES THE KERNEL CHECKS: `Definition X := Eval vm_compute in e` has the kernel check
            # the VALUE's type, not that the value is `e`'s; the lemma has it compute `e` again and compare. And THE
            # REACH COUNTED AGAIN (proofs/GuardPartOnce.v's `own_reach2`): at each level every tree of the set, the set
            # when a call of a function that is not of the code is not asked about, and what is allowed with nothing
            # followed; the wider shape without the runs that come to `unreachable`; the parameter stores by offset
            name, typ = ("BOTH", "list nat * list nat") if loop is None else ("ALL", "list nat * list nat * list nat")
            body += (f"Lemma {name}_is : ({expr}) = {name}.\nProof. vm_cast_no_check (@eq_refl ({typ}) {name}). Qed.\n"
                     f"Print Assumptions {name}_is.\n"
                     f"Definition R2 : list nat := Eval vm_compute in ({expr2}).\n"
                     f"Lemma R2_is : ({expr2}) = R2.\nProof. vm_cast_no_check (@eq_refl (list nat) R2). Qed.\n"
                     "Print Assumptions R2_is.\nEval vm_compute in (1044, R2).\n")
            # THE ALLOCATOR THE FIFTH RULE'S STATEMENT NAMES IS THE ONE THE HEAP'S START IS SAID OF: the module's start
            # is a heap in the invariant with THAT function as its allocator (proofs/GuardPartHeapStart.v's `start_ok`)
            body += f"Eval vm_compute in (1041, start_ok {g}.wasm {al}).\n"
            with open(f"{out}/{goal}.v", "w", encoding="utf-8") as o:
                o.write(body)
            idx.write(f"{goal}\t{label}\t{g}\t{how}\n")
    print(f"{n} statement(s) written: {both} of a module with both statements, {lone} of one with no statement of "
          f"the routines" + (f", {n - both - lone} with the five heap lists computed in the statement of the tool's "
                             f"candidates" if given and heap else
                             f", {n - both - lone} with the tool's candidates for the five routines (a preview)"
                             if given else "")
          + f"; {skipped} compiled statement(s) of the fifth rule name no allocator and are not asked")


if __name__ == "__main__":
    main()
