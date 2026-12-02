#!/usr/bin/env python3
"""AN EXECUTION THAT MEETS THE ENTRY CONDITION, COMPUTED: one statement per module.

    ref_goals.py <kind dir> <prov dir> <out dir>

proofs/GuardPartTrailRef.v's `own_ref_chain` is of a function that stores into what it allocated and hands
what a parameter held to the routine that takes a reference, UNDER A CONDITION ON THE STATE IT IS ENTERED IN:
each such parameter the pointer of a live object of the list. proofs/GuardPartRefRun.v's `ref_runs`
COMPUTES, of a module's own bytes, an execution that meets it -- from the state the module starts in, the
module's own allocator is run for a block of 16 bytes (a step of the chain), and the function is entered
with the pointer it answered in every parameter -- and `ref_runs_closed` says of each function that runs so
to a state, WITH NO PREMISE LEFT, that the state it ends in is one the chain comes to from the module's
start and that the heap's invariant holds in it.

The statement written here, per module:
  - REQUIRES the module's compiled statement of the fifth rule (<prov dir>/PV_<n>.v: its bytes `wasm`, its
    lists `Sm` and `ASKS`, and `stated`, the proposition its kernel accepted);
  - has the kernel compute `ref_runs` of EVERY FUNCTION THE STATEMENT LISTS and check the equation with the
    list written out (`runs`);
  - applies the theorem (`closed`) and asks what it stands on (`Print Assumptions closed`);
  - prints the list (each function with the calls of the reference routine and of the allocator its
    execution came to) and the functions the module exports.
Nothing is copied by a tool but the three numbers the first statement was written with (the allocator's
index, the loop bound and the heap's start: read from the text of its `stated`).

Which modules are asked: those whose statement of the kinds (<kind dir>/KV_<n>.log, kind_goals.py) counted,
in its column `own_args` (1043), a tree of the shape `own_ref` that is not of the wider shape. A module
without one has no function this could say anything of.

The bounds: 16 bytes asked of the allocator, 64 globals, 48 calls deep, 20000 instructions per function,
the functions that only read to a depth of 8 calls (those of run_goals.py).

Writes <out dir>/RW_<n>.v and <out dir>/index.tsv:  RW_<n>  <label>  PV_<n>  <counted>  <counted, exported>
"""
import re
import sys

N0, NG, DEPTH, FUEL, K = 16, 64, 48, 20000, 8
HEAD = """From Stdlib Require Import ZArith List Bool.
From AlmideTrust Require Import GuardWasmRef GuardProv GuardProvClosed GuardFunction GuardPartOwnShape
  GuardPartOwnRun GuardPartRefRun.
"""
TAIL = """Import ListNotations.
Open Scope Z_scope.
"""


def main():
    kind, prov, out = sys.argv[1], sys.argv[2], sys.argv[3]
    n = none = unread = unstated = 0
    with open(f"{out}/index.tsv", "w", encoding="utf-8") as idx:
        for line in open(f"{kind}/index.tsv", encoding="utf-8"):
            goal, label, pv, _how = line.rstrip("\n").split("\t")
            try:
                text = re.sub(r"\s+|%nat", "", open(f"{kind}/{goal}.log", encoding="utf-8", errors="replace").read())
            except OSError:
                text = ""
            got = re.search(r"=\(1043,\[([^\]]*)\]\)", text)
            v = [int(x) for x in got.group(1).split(";") if x] if got else []
            if len(v) != 32:
                unread += 1
                continue
            if v[30] == 0:
                none += 1
                continue
            m = re.search(r"Definition stated : module_prov wasm (\d+) (\d+) (\d+) Sm ASKS",
                          open(f"{prov}/{pv}.v", encoding="utf-8").read())
            if not m:
                unstated += 1
                continue
            al, loop, hp = m.groups()
            g = f"RW_{n:05d}"
            n += 1
            args = f"{pv}.wasm {al} {loop}%nat {hp} {pv}.Sm {pv}.ASKS {N0} {NG} {DEPTH} {FUEL} {K}"
            fs = f"(map (fun a : ask => fst (fst a)) {pv}.ASKS)"
            with open(f"{out}/{g}.v", "w", encoding="utf-8") as o:
                o.write(HEAD + f"Require {pv}.\n" + TAIL
                        + f"Definition FS : list (Z * (nat * nat)) := Eval vm_compute in\n  (ref_runs {args} {fs}).\n"
                        + f"Example runs : ref_runs {args} {fs} = FS.\n"
                        + "Proof. vm_cast_no_check (@eq_refl (list (Z * (nat * nat))) FS). Qed.\n"
                        + f"Definition closed :=\n  ref_runs_closed {pv}.wasm {al} {loop}%nat {hp} {pv}.Sm {pv}.ASKS "
                          f"{pv}.stated {N0} {NG}%nat {DEPTH}%nat {FUEL}%nat {K}%nat {fs} FS runs.\n"
                        + "Check closed.\nPrint Assumptions closed.\n"
                        + f"Eval vm_compute in (1045, FS, exports_once {pv}.wasm).\n")
            idx.write(f"{g}\t{label}\t{pv}\t{v[30]}\t{v[31]}\n")
    print(f"{n} statement(s) written; statements of the kinds that counted no tree of the shape (not asked) {none}; "
          f"that printed no such column (not asked) {unread}; with a tree of the shape but a statement of the fifth "
          f"rule that states no proposition (not asked) {unstated}")


if __name__ == "__main__":
    main()
