#!/usr/bin/env python3
"""A CALLER'S EXECUTION THROUGH ITS CALLEES, COMPUTED: one statement per module.

    call_goals.py <prov dir> <out dir>

proofs/GuardPartTrailCall.v's `own_call_chain` is of a function that stores into what was allocated -- by
itself or BY A FUNCTION IT CALLS --, and calls functions of proofs/GuardPartTrailRef.v's shape (functions that
store into what they allocated and may hand what a parameter held to the routine that takes a reference: a
shape with a condition on the state it is entered in). The theorem follows the caller's execution THROUGH the
called functions' own executions, and the condition each is entered under is DERIVED at the call, not asked.
proofs/GuardPartCallRun.v's `call_runs` COMPUTES, of a module's own bytes, such an execution with every
premise of that theorem -- from the state the module starts in, the module's own allocator is run for a
block of 16 bytes, and the function is entered with the pointer it answered in every parameter -- and
`call_runs_closed` says of each function that runs so to a state, WITH NO PREMISE LEFT, that the state it ends
in is one the chain comes to from the module's start and that the heap's invariant holds in it.

The statement written here, per module:
  - REQUIRES the module's compiled statement of the fifth rule (<prov dir>/PV_<n>.v: its bytes `wasm`, its
    lists `Sm` and `ASKS`, and `stated`, the proposition its kernel accepted);
  - has the kernel compute `call_runs` of EVERY FUNCTION THE STATEMENT LISTS and check the equation with the
    list written out (`runs`);
  - applies the theorem (`closed`) and asks what it stands on (`Print Assumptions closed`);
  - prints the list (each function with the calls of such a function, of the reference routine and of the
    allocator its execution came to), how many functions the first test let through (`call_asked`: a tree
    that asks no `memory.grow`, writes only into blocks of a constant size, and holds a call of a function
    that is none of the allocator, a function that only reads, a reference routine) and the functions the
    module exports.
Nothing is copied by a tool but the three numbers the first statement was written with (the allocator's
index, the loop bound and the heap's start: read from the text of its `stated`).

Which modules are asked: every module whose statement of the fifth rule compiled and states a proposition.

The bounds: 16 bytes asked of the allocator, 64 globals, 48 calls deep under the caller, 20000 instructions
per function, the functions that only read to a depth of 8 calls (those of run_goals.py).

Writes <out dir>/CW_<n>.v and <out dir>/index.tsv:  CW_<n>  <label>  PV_<n>
"""
import os
import re
import sys

N0, NG, DEPTH, FUEL, K = 16, 64, 48, 20000, 8
HEAD = """From Stdlib Require Import ZArith List Bool.
From AlmideTrust Require Import GuardWasmRef GuardProv GuardProvClosed GuardFunction GuardPartOwnShape
  GuardPartOwnRun GuardPartRefRun GuardPartCallRun GuardPartCallCount.
"""
TAIL = """Import ListNotations.
Open Scope Z_scope.
"""
TY = "list (Z * (nat * nat * nat))"


def main():
    prov, out = sys.argv[1], sys.argv[2]
    goals = {}
    for line in open(f"{prov}/index.tsv", encoding="utf-8"):
        f = line.split("\t")
        if len(f) >= 2 and re.fullmatch(r"PV_\d+", f[0]):
            goals.setdefault(f[0], f[1].rstrip("\n"))
    n = unstated = 0
    with open(f"{out}/index.tsv", "w", encoding="utf-8") as idx:
        for pv in sorted(goals):
            label = goals[pv]
            if not os.path.exists(f"{prov}/{pv}.vo"):
                continue
            m = re.search(r"Definition stated : module_prov wasm (\d+) (\d+) (\d+) Sm ASKS",
                          open(f"{prov}/{pv}.v", encoding="utf-8").read())
            if not m:
                unstated += 1
                continue
            al, loop, hp = m.groups()
            g = f"CW_{n:05d}"
            n += 1
            args = f"{pv}.wasm {al} {loop}%nat {hp} {pv}.Sm {pv}.ASKS {N0} {NG} {DEPTH} {FUEL} {K}"
            fs = f"(map (fun a : ask => fst (fst a)) {pv}.ASKS)"
            with open(f"{out}/{g}.v", "w", encoding="utf-8") as o:
                o.write(HEAD + f"Require {pv}.\n" + TAIL
                        + f"Definition GS : {TY} := Eval vm_compute in\n  (call_runs {args} {fs}).\n"
                        + f"Example runs : call_runs {args} {fs} = GS.\n"
                        + f"Proof. vm_cast_no_check (@eq_refl ({TY}) GS). Qed.\n"
                        + f"Definition closed :=\n  call_runs_closed {pv}.wasm {al} {loop}%nat {hp} {pv}.Sm {pv}.ASKS "
                          f"{pv}.stated {N0} {NG}%nat {DEPTH}%nat {FUEL}%nat {K}%nat {fs} GS runs.\n"
                        + "Check closed.\nPrint Assumptions closed.\n"
                        + f"Eval vm_compute in (1046, GS, call_asked {pv}.wasm {al} {hp} {pv}.ASKS {NG} {K} {fs}, "
                          f"exports_once {pv}.wasm).\n"
                        # numbers beside the list (proofs/GuardPartCallCount.v; nothing is proved of them):
                        # of each function that ran, what its execution came to at the calls of the theorem
                        + f"Eval vm_compute in (1047, call_counts_of {args} (map fst GS)).\n")
            idx.write(f"{g}\t{label}\t{pv}\n")
    print(f"{n} statement(s) written; statements of the fifth rule that state no proposition (not asked) {unstated}")


if __name__ == "__main__":
    main()
