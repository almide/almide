#!/usr/bin/env python3
"""Statements for proofs/GuardProv.v, one file per module: where the address of a header word
came from, followed over the joins of the function's tree and through the functions it calls.

  prov_goals.py <tools dir> <out dir> <label>=<module.wasm>,<anchors> ...

Per module, <out dir>/PV_<number>.v (the modules in the order given, from 0) states, about the
bytes of the module's type, import and function sections and the bodies of its functions as
this script reads them:

  Example sums : sums_ok ... Sm = true.
      every summary in `Sm` (per function with one result: the sources each result is one of)
      is within what the kernel's own run of that function's tree gives under `Sm`.
  Example c_<k> : prov_ok ... Sm <function> <parameters> W_<k> = true.
      per function with a load or a store of the first twelve bytes past its address: at each
      access in `W_<k>` the address is one of the sources listed there.

`Sm` and `W_<k>` are NOT this script's: the file has the kernel compute them (`propose`,
`collect`: proposals nothing is proved of) and then check them (`sums_ok`, `prov_ok`: what
`prov_frame_exec` is about). After each `c_<k>` the file prints

  (k, [bytes: no source], [bytes: parameters only], [bytes: allocations only], [bytes: both])

so a line printed is a line whose statement the kernel had accepted when it printed it. (`no
source`: the statement says the run never stands there.)

Writes <out dir>/index.tsv:  PV_<number>  <label>  <position>  <byte>  <instruction>  per load
and store of the first twelve bytes past its address (the script's reading of the offset and
the width, which `prov_ok` checks again: `header_at`).
"""
import os
import sys

sys.path.insert(0, sys.argv[1])
import wasm_read as W
import adequacy_goals as AG

WIDTH = {0x28: 4, 0x29: 8, 0x2A: 4, 0x2B: 8, 0x2C: 1, 0x2D: 1, 0x2E: 2, 0x2F: 2, 0x30: 1, 0x31: 1, 0x32: 2,
         0x33: 2, 0x34: 4, 0x35: 4, 0x36: 4, 0x37: 8, 0x38: 4, 0x39: 8, 0x3A: 1, 0x3B: 2, 0x3C: 1, 0x3D: 2, 0x3E: 4}

HEAD = """From Stdlib Require Import ZArith List Bool.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate GuardWrites
  GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec GuardFrameExec GuardProv.
Import ListNotations.
Open Scope Z_scope.

Definition has_param (w : nat * nat * list src) : bool :=
  existsb (fun r : src => match r with SParam _ => true | SFresh => false end) (snd w).
Definition has_fresh (w : nat * nat * list src) : bool :=
  existsb (fun r : src => match r with SFresh => true | SParam _ => false end) (snd w).
Definition bytes_of (ws : list (nat * nat * list src)) : list Z := map (fun w => Z.of_nat (fst (fst w))) ws.
Definition by_source (k : Z) (ws : list (nat * nat * list src)) : Z * list Z * list Z * list Z * list Z :=
  (k, bytes_of (filter (fun w => negb (has_param w) && negb (has_fresh w)) ws),
      bytes_of (filter (fun w => has_param w && negb (has_fresh w)) ws),
      bytes_of (filter (fun w => negb (has_param w) && has_fresh w) ws),
      bytes_of (filter (fun w => has_param w && has_fresh w) ws)).

"""

# how often a loop's body is run to find its locals; rounds of summaries; rounds of dropping
LOOP, ROUNDS, DROPS = 3, 8, 6
CHUNK = 4096

# `--closed` (anywhere after the out dir): state it of the trees the kernel reads from the
# module's own bytes (proofs/GuardProvClosed.v, `prov_module_exec`) instead of the bodies this
# script cut.
CLOSED = "--closed" in sys.argv
if CLOSED:
    sys.argv.remove("--closed")


def lit(bs):
    return "[" + "; ".join(str(x) for x in bs) + "]" if len(bs) else "(@nil Z)"


def module(out, goal, label, wasm, anchors, index):
    m = W.Module(wasm)
    alloc = None
    for line in open(anchors, encoding="utf-8"):
        t = line.rstrip("\n").split(" ")
        if t[0] == "alloc" and len(t) > 1 and t[1].isdigit():
            alloc = int(t[1])
    if alloc is None:
        return "no allocator"
    secs = AG.sections(m.bytes)
    fns, single, asked, rows = [], [], [], []
    for k in range(len(m.bodies)):
        try:
            ins = W.instructions(m, k)
        except (W.Unread, IndexError):
            continue
        if not ins:
            continue
        f = m.nimp + k
        base = ins[0].at
        fns.append((f, m.bytes[base:ins[-1].end]))
        ps, rs = m.sig(f)
        if len(rs) == 1 and f != alloc:
            single.append((f, len(ps)))
        heads = [(x.at - base, j) for j, x in enumerate(ins)
                 if x.op in WIDTH and isinstance(x.imm, int) and 0 <= x.imm and x.imm + WIDTH[x.op] <= 12]
        if heads:
            asked.append((k, f, len(ps)))
            rows.extend(f"{goal}\t{label}\t{k}\t{byte}\t{j}\n" for byte, j in heads)
    if not asked:
        return "no header word"
    listed = "[" + "; ".join(f"({f}, {n}%nat)" for f, n in single) + "]"
    with open(f"{out}/{goal}.v", "w", encoding="utf-8") as o:
        if CLOSED:
            # The trees are the ones the kernel reads from the module's own bytes
            # (GuardFunction.v's `module_tree`): nothing this script cut is in the statement
            # but the bytes of the file and the numbers of the functions.
            o.write(HEAD.replace("GuardFrameExec GuardProv.", "GuardFrameExec GuardProv GuardModule GuardFunction GuardProvClosed."))
            # in pieces: one list literal of a whole module overflows the reader's stack
            chunks = [m.bytes[i:i + CHUNK] for i in range(0, len(m.bytes), CHUNK)]
            o.write("".join(f"Definition wasm_{i} : list Z := {lit(c)}.\n" for i, c in enumerate(chunks)))
            o.write("Definition wasm : list Z := " + " ++ ".join(f"wasm_{i}" for i in range(len(chunks))) + ".\n")
            # the module's sections are read once: `MT` is every function's tree, and `mt` the
            # kernel's check that it is what `module_trees` computes from the bytes
            o.write("Definition MT : list (Z * list node) := Eval vm_compute in (module_trees wasm).\n")
            o.write("Example mt : module_trees wasm = MT.\nProof. vm_compute. reflexivity. Qed.\n")
            o.write(f"Definition T : list tent := Eval vm_compute in (tab_trees_of MT {listed}).\n")
            trees, sums_ok, prov_ok = "tab MT", "tsums_ok (tab MT)", "tprov_ok (tab MT)"
        else:
            o.write(HEAD)
            o.write(f"Definition types : list Z := {lit(secs.get(1, b''))}.\n")
            o.write(f"Definition imps : list Z := {lit(secs.get(2, b''))}.\n")
            o.write(f"Definition funcs : list Z := {lit(secs.get(3, b''))}.\n")
            o.write("Definition fns : list (Z * list Z) :=\n  [" + ";\n   ".join(f"({f}, {lit(b)})" for f, b in fns) + "].\n")
            o.write(f"Definition T : list tent := Eval vm_compute in\n  (trees_of types imps funcs fns {listed}).\n")
            trees, sums_ok, prov_ok = ("tree_at types imps funcs fns", "sums_ok types imps funcs", "prov_ok types imps funcs")
        fns_arg = "" if CLOSED else " fns"
        o.write(f"Definition Sm : list entry := Eval vm_compute in (propose {alloc} {LOOP} T {ROUNDS} {DROPS}).\n")
        o.write(f"Example sums : {sums_ok} {alloc} {LOOP}{fns_arg} Sm = true.\n"
                "Proof. vm_compute. reflexivity. Qed.\n")
        o.write("Eval vm_compute in (length T, length Sm).\n\n")
        for k, f, n in asked:
            o.write(f"Definition W_{k} : list (nat * nat * list src) := Eval vm_compute in\n"
                    f"  (match {trees} {f} with Some t => collect {alloc} {LOOP} Sm t {n} | None => [] end).\n")
            o.write(f"Example c_{k} : {prov_ok} {alloc} {LOOP}{fns_arg} Sm {f} {n} W_{k} = true.\n"
                    "Proof. vm_compute. reflexivity. Qed.\n")
            if CLOSED:
                # the claim itself, as a term the kernel types: GuardProvClosed.v's theorem
                # applied to this module's bytes and the three computations above
                o.write(f"Definition claim_{k} := prov_module_exec wasm MT {alloc} {LOOP} Sm {f} {n} W_{k} mt sums c_{k}.\n")
            o.write(f"Eval vm_compute in (by_source {k} W_{k}).\n")
    index.writelines(rows)
    return f"{len(asked)} function(s) asked, {len(single)} with one result"


def main():
    out = sys.argv[2]
    os.makedirs(out, exist_ok=True)
    written = 0
    with open(f"{out}/index.tsv", "w", encoding="utf-8") as index:
        for i, arg in enumerate(sys.argv[3:]):
            label, rest = arg.split("=", 1)
            wasm, anchors = rest.split(",")
            goal = f"PV_{i:05d}"
            try:
                r = module(out, goal, label, wasm, anchors, index)
            except (W.Unread, IndexError, KeyError) as e:
                r = f"not read ({type(e).__name__})"
            if os.path.exists(f"{out}/{goal}.v"):
                written += 1
            if len(sys.argv) <= 6:
                print(f"{label}: {r}")
    print(f"{written} module statement(s) written")


if __name__ == "__main__":
    main()
