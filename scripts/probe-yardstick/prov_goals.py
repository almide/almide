#!/usr/bin/env python3
"""Statements for proofs/GuardProv.v, one file per module: where the address of a load or a
store came from, followed over the joins of the function's tree and through the functions it
calls, and how far past that address the access reaches.

  prov_goals.py <tools dir> <out dir> [--closed] <label>=<module.wasm>,<anchors> ...

Per module, <out dir>/PV_<number>.v (the modules in the order given, from 0) states, about the
bytes of the module's type, import and function sections and the bodies of its functions as
this script reads them (`--closed`: about the module's own bytes, see below):

  Example sums : sums_ok ... Sm = true.
      every summary in `Sm` (per function with one result: the sources each result is one of)
      is within what the kernel's own run of that function's tree gives under `Sm`.
  Example c_<k> : prov_ok ... Sm <function> <parameters> W_<k> = true.
      per function with a load or a store: at each access in `W_<k>` the address is one of the
      sources listed there, and the access reaches no further than each of them allows (twelve
      bytes past what a parameter held or an allocation left; twelve and `n` past what an
      allocation called with the constant `n` left).

`Sm` and `W_<k>` are NOT this script's: the file has the kernel compute them (`propose`,
`collect`: proposals nothing is proved of) and then check them (`sums_ok`, `prov_ok`: what
`prov_frame_exec` is about). After each `c_<k>` the file prints

  (k, [bytes: no source], [bytes: parameters only], [bytes: allocations only],
      [bytes: a parameter or an allocation], [bytes: allocations of a known size only])

so a line printed is a line whose statement the kernel had accepted when it printed it. (`no
source`: the statement says the run never stands there. The first four lists reach twelve
bytes at most; the last may reach into the bytes asked for.)

With `--closed` the file states it of the module's own bytes and holds ONE statement:

  Example ok : all_ok wasm <allocator> <loop bound> Sm ASKS = true.
      (proofs/GuardProvClosed.v: the trees are made from `wasm` once inside the computation,
      `Sm` is checked as above, and every function's list in `ASKS` as `c_<k>` above)
  Definition claim := prov_module_all wasm ... Sm ASKS ok.
      (the theorem applied: a term the kernel types)
  Lemma heap_ok : module_heap wasm <allocator> <heap start>.
  Lemma mem_ok : one_memory wasm = true.
  Definition stated : module_prov wasm <allocator> <loop bound> <heap start> Sm ASKS := conj heap_ok (conj mem_ok ok).
  Definition claim_upto := module_prov_upto wasm ... Sm ASKS stated.
      (ONE proposition per module: the allocator's index and the heap's start are the module's
      own, and the lists passed. `module_prov_upto` is about a run that has COME TO a listed
      access: nothing is asked of the call it may stand in, and what the allocator left was
      left before. A module the script reads no frontier for has neither, and none of its
      lists is counted.)

and then prints the five lists of every function as ONE list of such rows.

Writes <out dir>/index.tsv:  PV_<number>  <label>  <position>  <byte>  <instruction>  per load
and store with a constant offset (the kernel finds the offset and the width itself:
`within_at`).
Writes <out dir>/calls.tsv (closed form):  PV_<number>  <position>  <instruction>  n | c  per
such access: `n` when no call of anything but the allocator can run before it in a run of the
body (none stands before it and it is in no loop that holds one), `c` otherwise. The script's
reading, for a breakdown; nothing is stated of it.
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

Definition is_param (r : src) : bool := match r with SParam _ => true | _ => false end.
Definition is_alloc (r : src) : bool := match r with SFresh => true | SSized _ => true | _ => false end.
Definition is_sized (r : src) : bool := match r with SSized _ => true | _ => false end.
Definition none_of (w : Z * nat * list src) : bool := match snd w with [] => true | _ => false end.
Definition bytes_of (ws : list (Z * nat * list src)) : list Z := map (fun w => fst (fst w)) ws.
(* Every entry is in one list: no source; parameters only; allocations only, not all of a known
   size; a parameter among other sources; allocations of a known size only; constants only;
   constants and allocations. (`collect` lists an access only when it reaches no further than
   each of its sources allows, and the checked statement asks that again.) *)
Definition is_const (r : src) : bool := match r with SConst _ => true | _ => false end.
Definition by_source (k : Z) (ws : list (Z * nat * list src))
  : Z * list Z * list Z * list Z * list Z * list Z * list Z * list Z :=
  (k, bytes_of (filter none_of ws),
      bytes_of (filter (fun w => negb (none_of w) && forallb is_param (snd w)) ws),
      bytes_of (filter (fun w => negb (none_of w) && forallb is_alloc (snd w) && negb (forallb is_sized (snd w))) ws),
      bytes_of (filter (fun w => existsb is_param (snd w) && negb (forallb is_param (snd w))) ws),
      bytes_of (filter (fun w => negb (none_of w) && forallb is_sized (snd w)) ws),
      bytes_of (filter (fun w => negb (none_of w) && forallb is_const (snd w)) ws),
      bytes_of (filter (fun w => negb (existsb is_param (snd w)) && existsb is_const (snd w)
                                 && negb (forallb is_const (snd w))) ws)).
(* Of the constants-only entries: those whose every constant is 48 or less (`reach_of` lists
   none below 16: between the large list's sentinel and the free lists' table, not in the static
   data from 100 on). Printed as (k, 48, bytes). *)
Definition is_low (r : src) : bool := match r with SConst c => c <=? 48 | _ => false end.
Definition low_consts (k : Z) (ws : list (Z * nat * list src)) : Z * Z * list Z :=
  (k, 48, bytes_of (filter (fun w => negb (none_of w) && forallb is_low (snd w)) ws)).

"""

# how often a loop's body is run to find its locals; rounds of summaries; rounds of dropping
LOOP, ROUNDS, DROPS = 3, 8, 6
CHUNK = 4096
# The computation is run ONCE, by the kernel when it checks the term (`vm_cast_no_check` hands it
# the cast unchecked; `vm_compute. reflexivity.` ran it and `Qed` ran it again).
QED_TRUE = "Proof. vm_cast_no_check (@eq_refl bool true). Qed."

# `--closed` (anywhere after the out dir): state it of the trees the kernel reads from the
# module's own bytes (proofs/GuardProvClosed.v, `prov_module_exec`) instead of the bodies this
# script cut.
CLOSED = "--closed" in sys.argv
if CLOSED:
    sys.argv.remove("--closed")


def lit(bs):
    return "[" + "; ".join(str(x) for x in bs) + "]" if len(bs) else "(@nil Z)"


def frontier(static_cut, alloc):
    """(the global cut_static.py read as the allocator's frontier, the value it starts as): its
    `HEAP` line, when that line names the same allocator; None when there is no such line. Both
    are hints: the file states them (`module_heap`) and the kernel checks that."""
    if not static_cut or not os.path.exists(static_cut):
        return None
    for line in open(static_cut, encoding="utf-8"):
        t = line.split()
        if len(t) == 4 and t[0] == "HEAP" and t[1] == str(alloc) and t[2].isdigit() and t[3].isdigit():
            return int(t[2]), int(t[3])
    return None


def call_free(ins, alloc):
    """Per instruction of a body: True when no call of anything but the allocator can run before
    it in a run of the body -- none stands before it, and it is in no loop that holds one. The
    script's reading, for a breakdown of the totals: no statement rests on it."""
    calls = [j for j, x in enumerate(ins)
             if (x.op in (0x10, 0x12) and x.imm != alloc) or x.op in (0x11, 0x13)]
    loops, stack = [], []
    for j, x in enumerate(ins):
        if x.op in (0x02, 0x03, 0x04):
            stack.append((x.op, j))
        elif x.op == 0x0B and stack:
            op, start = stack.pop()
            if op == 0x03:
                loops.append((start, j))
    first = calls[0] if calls else len(ins)
    held = [(a, b) for a, b in loops if any(a <= c <= b for c in calls)]
    return [j < first and not any(a <= j <= b for a, b in held) for j in range(len(ins))]


def module(out, goal, label, wasm, anchors, index, static_cut=None):
    m = W.Module(wasm)
    alloc = None
    for line in open(anchors, encoding="utf-8"):
        t = line.rstrip("\n").split(" ")
        if t[0] == "alloc" and len(t) > 1 and t[1].isdigit():
            alloc = int(t[1])
    if alloc is None:
        return "no allocator"
    secs = AG.sections(m.bytes)
    fns, single, asked, rows, crows = [], [], [], [], []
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
        # every load and store (the kernel lists the ones it can say something of: `collect`)
        heads = [(x.at - base, j) for j, x in enumerate(ins)
                 if x.op in WIDTH and isinstance(x.imm, int) and 0 <= x.imm]
        if heads:
            asked.append((k, f, len(ps)))
            rows.extend(f"{goal}\t{label}\t{k}\t{byte}\t{j}\n" for byte, j in heads)
            free = call_free(ins, alloc)
            crows.extend(f"{goal}\t{k}\t{j}\t{'n' if free[j] else 'c'}\n" for _byte, j in heads)
    if not asked:
        return "no header word"
    listed = "[" + "; ".join(f"({f}, {n}%nat)" for f, n in single) + "]"
    with open(f"{out}/{goal}.v", "w", encoding="utf-8") as o:
        if CLOSED:
            # The trees are the ones the kernel reads from the module's own bytes
            # (GuardFunction.v's `module_tree`): nothing this script cut is in the statement
            # but the bytes of the file and the numbers of the functions.
            o.write(HEAD.replace("GuardFrameExec GuardProv.", "GuardFrameExec GuardProv GuardModule GuardFunction GuardProvClosed\n"
                                 "  GuardPartOwnShape.\n"
                                 "From AlmideTrust Require StructuralAlloc StructuralShipped."))
            # in pieces: one list literal of a whole module overflows the reader's stack
            chunks = [m.bytes[i:i + CHUNK] for i in range(0, len(m.bytes), CHUNK)]
            o.write("".join(f"Definition wasm_{i} : list Z := {lit(c)}.\n" for i, c in enumerate(chunks)))
            o.write("Definition wasm : list Z := " + " ++ ".join(f"wasm_{i}" for i in range(len(chunks))) + ".\n")
            # ONE computation proposes (`propose_all`) and ONE checks (`all_ok`): each makes the
            # module's trees once, inside the kernel's machine. No tree is written back as a
            # term (a node holds its byte as a unary natural: the trees of one module, written
            # back, took four gigabytes; left as `module_trees wasm` per statement, the machine
            # made them again for each and a module took more than ten minutes).
            asked_lit = "[" + "; ".join(f"({f}, {n}%nat)" for _k, f, n in asked) + "]"
            # The heap's start: what the allocator's frontier global starts as. An access at a
            # constant is listed only when it ends at or below it. The number is a hint; the
            # lemma `heap_ok` below is what makes it the heap's start. A module the static cutter
            # read no frontier for is stated with 0 and gets no lemma: none of its lists is counted
            # (a constant of 16 to 48 would still be listed: that range does not depend on it).
            fr = frontier(static_cut, alloc)
            try:
                ains = W.instructions(m, alloc - m.nimp) if 0 <= alloc - m.nimp < len(m.bodies) else None
            except (W.Unread, IndexError):
                ains = None
            if fr is None or not ains:
                fr = None
            hp = fr[1] if fr else 0
            o.write(f"Definition P : list entry * list ask := Eval vm_compute in\n"
                    f"  (propose_all wasm {alloc} {LOOP} {hp} {listed} {ROUNDS} {DROPS} {asked_lit}).\n")
            o.write("Definition Sm : list entry := Eval vm_compute in (fst P).\n")
            o.write("Definition ASKS : list ask := Eval vm_compute in (snd P).\n")
            o.write(f"Example ok : all_ok wasm {alloc} {LOOP} {hp} Sm ASKS = true.\n{QED_TRUE}\n")
            # the claim itself, as a term the kernel types: GuardProvClosed.v's theorem applied
            # to this module's bytes, the summaries, the lists and the one computation above
            o.write(f"Definition claim := prov_module_all wasm {alloc} {LOOP} {hp} Sm ASKS ok.\n")
            # That function <alloc> IS the allocator, and <hp> the heap's start: the function's
            # body, as the module's code section has it, decodes to the proven allocator's tree,
            # and its frontier global starts as <hp> (GuardFunction.v's `module_heap`). The
            # frontier global and the exit import are hints the kernel checks.
            if fr:
                exits = [i for i, (_mod, nm) in enumerate(m.imports) if nm == "proc_exit"]
                ex = exits[0] if exits else -1
                o.write(f"Definition alloc_bytes : list Z := {lit(m.bytes[ains[0].at:ains[-1].end])}.\n"
                        f"Lemma heap_ok : module_heap wasm {alloc} {hp}.\n"
                        f"Proof.\n  exists {fr[0]}. split.\n"
                        f"  - exists ({ex}), alloc_bytes. split; vm_compute; reflexivity.\n"
                        "  - vm_compute. reflexivity.\nQed.\n"
                        "Check heap_ok.\n")
                # ONE proposition per module (GuardProvClosed.v's `module_prov`): the lemma about
                # the two numbers and the computation the lists passed, together. `claim_upto`
                # is the theorem about a run that has COME TO a listed access applied to it.
                o.write(f"Lemma mem_ok : one_memory wasm = true.\n{QED_TRUE}\n"
                        f"Definition stated : module_prov wasm {alloc} {LOOP} {hp} Sm ASKS := conj heap_ok (conj mem_ok ok).\n"
                        f"Definition claim_upto := module_prov_upto wasm {alloc} {LOOP} {hp} Sm ASKS stated.\n"
                        "Check stated.\n")
            o.write(f"Eval vm_compute in ({len(single)}%nat, length Sm).\n")
            # Of the functions the lists are of: how many have the shape proofs/GuardPartTrail.v's `own_fun_chain`
            # is about (they call the allocator only, and every store of theirs is listed here as into the bytes
            # asked of a call of it with a constant size) -- computed by the kernel of the module's bytes and of
            # THESE lists (proofs/GuardPartOwnShape.v's `own_count`: listed, of the shape, of those with a store,
            # with a call, exported, exported with a store)
            o.write(f"Eval vm_compute in (7790, own_count wasm {alloc} ASKS).\n")
            # ... and WHERE THE SHAPE FAILS: of the listed functions that hold a store, the first thing that keeps
            # each outside the shape, asked in a fixed order (`own_why`: fourteen numbers, then the same of the
            # exported ones, then how many of each have the wider shape `own_wide`, and how many are reached
            # through calls of functions of the same shape: a count no theorem is about; then four denominators:
            # the functions with a tree, those that only read, the exported ones, the exported ones that only read)
            o.write(f"Eval vm_compute in (7791, own_why wasm {alloc} ASKS).\n")
            # ... and WHAT THE COUNTED FUNCTIONS ARE (`own_more`: eleven numbers -- the listed functions each once;
            # the stores of the listed functions, of those of the shape, of those of the wider shape; and of the
            # functions of the shape that hold a store: the straight ones, those with one and with two calls of
            # the allocator, the most stores, the most calls, the largest size asked, those every list of whose
            # statement has a source)
            o.write(f"Eval vm_compute in (7792, own_more wasm {alloc} ASKS).\n")
            o.write(f"Eval vm_compute in (map (fun a : ask => by_source (fst (fst a) - {m.nimp}) (snd a)) ASKS).\n")
            o.write(f"Eval vm_compute in (map (fun a : ask => low_consts (fst (fst a) - {m.nimp}) (snd a)) ASKS).\n")
            # How many of the module's bodies the kernel reads a tree for (`module_trees`), of how
            # many the code section holds: a function with no tree is, to an execution through the
            # calls, a function not accounted for.
            o.write("Definition trees_read : nat * nat := Eval vm_compute in\n"
                    "  (length (module_trees wasm),\n"
                    "   match module_sections wasm with\n"
                    "   | Some ss => match code_of ss with Some (_, es) => length es | None => 0%nat end\n"
                    "   | None => 0%nat\n   end).\n"
                    "Print trees_read.\n")
            index.writelines(rows)
            with open(f"{out}/calls.tsv", "a", encoding="utf-8") as cf:
                cf.writelines(crows)
            return f"{len(asked)} function(s) asked, {len(single)} with one result"
        else:
            o.write(HEAD)
            o.write(f"Definition types : list Z := {lit(secs.get(1, b''))}.\n")
            o.write(f"Definition imps : list Z := {lit(secs.get(2, b''))}.\n")
            o.write(f"Definition funcs : list Z := {lit(secs.get(3, b''))}.\n")
            o.write("Definition fns : list (Z * list Z) :=\n  [" + ";\n   ".join(f"({f}, {lit(b)})" for f, b in fns) + "].\n")
            o.write(f"Definition T : list tent := Eval vm_compute in\n  (trees_of types imps funcs fns {listed}).\n")
            trees, sums_ok, prov_ok = ("tree_at types imps funcs fns", "sums_ok types imps funcs", "prov_ok types imps funcs")
        o.write(f"Definition Sm : list entry := Eval vm_compute in (propose {alloc} {LOOP} T {ROUNDS} {DROPS}).\n")
        o.write(f"Example sums : {sums_ok} {alloc} {LOOP} fns Sm = true.\n{QED_TRUE}\n")
        o.write("Eval vm_compute in (length T, length Sm).\n\n")
        for k, f, n in asked:
            o.write(f"Definition W_{k} : list (Z * nat * list src) := Eval vm_compute in\n"
                    f"  (match {trees} {f} with Some t => collect {alloc} {LOOP} 0 Sm t {n} | None => [] end).\n")
            o.write(f"Example c_{k} : {prov_ok} {alloc} {LOOP} fns 0 Sm {f} {n} W_{k} = true.\n{QED_TRUE}\n")
            o.write(f"Eval vm_compute in (by_source {k} W_{k}).\n")
    index.writelines(rows)
    return f"{len(asked)} function(s) asked, {len(single)} with one result"


def main():
    out = sys.argv[2]
    os.makedirs(out, exist_ok=True)
    written = 0
    open(f"{out}/calls.tsv", "w", encoding="utf-8").close()
    with open(f"{out}/index.tsv", "w", encoding="utf-8") as index:
        for i, arg in enumerate(sys.argv[3:]):
            label, rest = arg.split("=", 1)
            # <module.wasm>,<anchors>[,<cut_static.py's output for the module>]
            wasm, anchors, *more = rest.split(",")
            goal = f"PV_{i:05d}"
            try:
                r = module(out, goal, label, wasm, anchors, index, more[0] if more else None)
            except (W.Unread, IndexError, KeyError) as e:
                r = f"not read ({type(e).__name__})"
            if os.path.exists(f"{out}/{goal}.v"):
                written += 1
            if len(sys.argv) <= 6:
                print(f"{label}: {r}")
    print(f"{written} module statement(s) written")


if __name__ == "__main__":
    main()
