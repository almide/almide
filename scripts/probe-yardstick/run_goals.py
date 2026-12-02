#!/usr/bin/env python3
"""AN EXECUTION OF EACH EXPORTED FUNCTION OF THE WIDER SHAPE, COMPUTED FROM THE MODULE'S START: one
statement per module.

    run_goals.py <prov dir> <out dir> [--all]

proofs/GuardPartTrailWide.v's theorem is of an execution that is handed in. proofs/GuardPartOwnRun.v's
`own_runs` COMPUTES, of a module's own bytes, which of the functions of a list run so from the state the
module starts in (the memory its data segments leave, the globals its global section starts, the pages
its memory section starts with, every local 0): the module's own execution of the function ends in a
state, the allocator's premises holding at each call of it. `own_runs_closed` then says of each such
function, WITH NO PREMISE LEFT, that the state it ends in is one the chain comes to from the module's
start and that the heap's invariant holds in it.

The statement written here, per module:
  - REQUIRES the module's compiled statement of the fifth rule (<prov dir>/PV_<n>.v: its bytes `wasm`,
    its lists `Sm` and `ASKS`, and `stated`, the proposition its kernel accepted);
  - has the kernel compute `own_runs` of THE FUNCTIONS THE MODULE EXPORTS (each once) -- the functions
    that run so, each with the calls of the allocator its execution came to and the stores its tree
    holds -- and check the equation with the list written out (`runs`): each execution is computed
    twice, once for the list and once by the kernel for the equation;
  - applies the theorem (`closed`) and asks what it stands on (`Print Assumptions closed`);
  - prints the list.
Nothing is copied by a tool but the three numbers the first statement was written with (the allocator's
index, the loop bound and the heap's start: read from the text of its `stated`).

Which modules are asked: those whose statement of the fifth rule printed, in its own column (7791,
`own_why`), an exported function of the wider shape that holds a store. A module without one has no
function this could say more of than "it only reads". `--all` asks every module.

The bounds: 64 globals, 48 calls deep, 20000 instructions per function, the functions that only read to a
depth of 8 calls (the depth of the column above).

Writes <out dir>/RV_<n>.v and <out dir>/index.tsv:  RV_<n>  <label>  PV_<n>
"""
import os
import re
import sys

NG, DEPTH, FUEL, K = 64, 48, 20000, 8
HEAD = """From Stdlib Require Import ZArith List Bool.
From AlmideTrust Require Import GuardWasmRef GuardProv GuardProvClosed GuardFunction GuardPartOwnShape
  GuardPartOwnRun GuardPartWithinRun.
"""
TAIL = """Import ListNotations.
Open Scope Z_scope.
"""


def main():
    prov, out = sys.argv[1], sys.argv[2]
    every = "--all" in sys.argv[3:]
    goals = {}
    for line in open(f"{prov}/index.tsv", encoding="utf-8"):
        f = line.split("\t")
        if len(f) >= 2 and re.fullmatch(r"PV_\d+", f[0]):
            goals.setdefault(f[0], f[1].rstrip("\n"))
    n = unstated = none = 0
    with open(f"{out}/index.tsv", "w", encoding="utf-8") as idx:
        for g in sorted(goals):
            if not os.path.exists(f"{prov}/{g}.vo"):
                continue
            m = re.search(r"Definition stated : module_prov wasm (\d+) (\d+) (\d+) Sm ASKS",
                          open(f"{prov}/{g}.v", encoding="utf-8").read())
            if not m:
                unstated += 1
                continue
            al, loop, hp = m.groups()
            if not every:
                try:
                    text = re.sub(r"\s+", "", open(f"{prov}/{g}.log", encoding="utf-8", errors="replace").read())
                except OSError:
                    text = ""
                w = re.search(r"=\(7791,\[([^\]]*)\]\)", text)
                why = [int(x.replace("%nat", "")) for x in w.group(1).split(";") if x] if w else []
                if len(why) != 36 or why[29] == 0:
                    none += 1
                    continue
            goal = f"RV_{n:05d}"
            n += 1
            args = f"{g}.wasm {al} {hp} {g}.ASKS {NG} {DEPTH} {FUEL} {K}"
            with open(f"{out}/{goal}.v", "w", encoding="utf-8") as o:
                o.write(HEAD + f"Require {g}.\n" + TAIL
                        # `own_runs_e` (proofs/GuardPartWithinRun.v): `own_runs`'s computation with one more answer a
                        # function -- whether the frontier its execution ends with is within the pages the module
                        # starts with. `closed`: what `own_run_closed` says, of each function of the list; `within`:
                        # of those with `true`, EVERY STORE OF THE FUNCTION'S OWN TREE WITHIN THOSE PAGES
                        + f"Definition FS : list (Z * (nat * nat * bool)) := Eval vm_compute in\n"
                          f"  (own_runs_e {args} (exports_once {g}.wasm)).\n"
                        + f"Example runs : own_runs_e {args} (exports_once {g}.wasm) = FS.\n"
                        + "Proof. vm_cast_no_check (@eq_refl (list (Z * (nat * nat * bool))) FS). Qed.\n"
                        + f"Definition closed :=\n  own_runs_e_chain {g}.wasm {al} {loop}%nat {hp} {g}.Sm {g}.ASKS {g}.stated "
                          f"{NG}%nat {DEPTH}%nat {FUEL}%nat {K}%nat (exports_once {g}.wasm) FS runs.\n"
                        + "Check closed.\nPrint Assumptions closed.\n"
                        + f"Definition within :=\n  own_runs_within {g}.wasm {al} {loop}%nat {hp} {g}.Sm {g}.ASKS {g}.stated "
                          f"{NG}%nat {DEPTH}%nat {FUEL}%nat {K}%nat (exports_once {g}.wasm) FS runs.\n"
                        + "Check within.\nPrint Assumptions within.\n"
                        + f"Eval vm_compute in (1040, FS, length (exports_once {g}.wasm)).\n")
            idx.write(f"{goal}\t{goals[g]}\t{g}\n")
    print(f"{n} statement(s) written; compiled statements of the fifth rule not stated as one proposition (no "
          f"`stated`: not asked) {unstated}"
          + ("" if every else f"; stated, but with no exported function of the wider shape that holds a store in "
                              f"their own column (not asked) {none}"))


if __name__ == "__main__":
    main()
