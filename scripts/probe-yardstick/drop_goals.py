#!/usr/bin/env python3
"""Statements for proofs/StructuralDrop.v: which functions of a kept module are bodies of the
release family (the five statements of `$dec_flat`, with the children handed on in front of the
free).

  drop_goals.py <path tools dir> <out dir> <label>=<module.wasm>,<proved dump> ...

The proved dump is `almide-anchor-check --proved-bytes` (the bytes of the four proven routines
as they ship, `SHIPPED <name> <index> <bytes...>`, and `EXIT <index>`). A module with no `dec`
and no `free` there has no statement.

Every function is a candidate that has one parameter, is none of the four, and whose first
bytes are the first bytes of a release (`local.get 0; global.get _; i32.lt_u; if; return; end;
local.get 0; i32.load 0`): a script's choice of what to ASK, no more. A function this leaves out
is not asked about; a function it lets in that is no release body is answered `false`.

Per module one file DR_<number>.v:

  FR, EX          the indices the dump names the free and the exit by
  G               the global the module's own `dec` reads as the floor, computed by the kernel
  dec_ok          the module's `dec` decodes to StructuralRuntime.dec_body with FR, EX and G
                  (the statement proofs/check-shipped-routines.sh makes of it)
  free_ok         the function FR decodes to StructuralRuntime.free_body
  V, v_ok         per candidate, StructuralDrop.release_ok FR EX G <its bytes>: computed, then
                  checked by the kernel (one computation, at `Qed`)

and the last line prints V. Writes <out dir>/index.tsv: DR_<number>, label, function index,
loads and stores in the function, the function's position among the defined ones (the number
the yardstick's access list names it by).
"""
import os
import sys


def zl(bs):
    return "[" + "; ".join(str(b) for b in bs) + "]"


HEAD = """From AlmideTrust Require Import RuntimeModel StructuralRuntime StructuralAlloc StructuralDecode StructuralShipped StructuralDrop.
From Stdlib Require Import ZArith List Bool.
Import ListNotations.
Open Scope Z_scope.
"""
# local.get 0; global.get <index>; i32.lt_u; if; return; end; local.get 0; i32.load 0
OPEN = [(0x20, 0), (0x23, None), (0x49, None), (0x04, None), (0x0F, None), (0x0B, None), (0x20, 0), (0x28, 0)]


def main():
    tools, out = sys.argv[1], sys.argv[2]
    sys.path.insert(0, tools)
    import wasm_read as W
    os.makedirs(out, exist_ok=True)
    written = 0
    with open(f"{out}/index.tsv", "w", encoding="utf-8") as idx:
        for number, spec in enumerate(sys.argv[3:]):
            label, rest = spec.split("=", 1)
            wasm, proved = rest.split(",")
            shipped, exit_ix = {}, -1
            try:
                for line in open(proved, encoding="utf-8"):
                    t = line.split()
                    if len(t) > 3 and t[0] == "SHIPPED" and t[2].isdigit():
                        shipped[t[1]] = (int(t[2]), [int(x) for x in t[3:]])
                    elif len(t) == 2 and t[0] == "EXIT" and t[1].isdigit():
                        exit_ix = int(t[1])
            except OSError:
                continue
            if "dec" not in shipped or "free" not in shipped:
                continue
            try:
                m = W.Module(wasm)
            except (W.Unread, IndexError, OSError):
                continue
            named = {i for i, _ in shipped.values()}
            cands = []
            for k in range(len(m.bodies)):
                if (m.nimp + k) in named or m.nparams(k) != 1:
                    continue
                try:
                    ins = W.instructions(m, k)
                except (W.Unread, IndexError):
                    continue
                if len(ins) < len(OPEN) or not all(x.op == op and (imm is None or x.imm == imm) for x, (op, imm) in zip(ins, OPEN)):
                    continue
                code = list(m.bytes[ins[0].at:ins[-1].end])
                accesses = sum(1 for x in ins if W.is_load(x.op) or W.is_store(x.op))
                cands.append((m.nimp + k, code, accesses, k))
            if not cands:
                continue
            goal = f"DR_{number:05d}"
            with open(f"{out}/{goal}.v", "w", encoding="utf-8") as f:
                f.write(HEAD)
                f.write(f"(* {label} *)\n")
                f.write(f"Definition FR : Z := {shipped['free'][0]}.\nDefinition EX : Z := ({exit_ix}).\n")
                f.write(f"Definition DEC : list Z := {zl(shipped['dec'][1])}.\n")
                f.write(f"Definition FREE : list Z := {zl(shipped['free'][1])}.\n")
                f.write("Definition G : Z := Eval vm_compute in\n"
                        "  (match dec_verdict FR EX DEC with Some (_, [g], true) => g | _ => -1 end).\n")
                f.write("Example dec_ok : dec_verdict FR EX DEC = Some (dec_body, [G], true).\nProof. vm_compute. reflexivity. Qed.\n")
                f.write("Example free_ok : sdecode_bytes free_naming FREE = Some (free_body 48, no_roles).\nProof. vm_compute. reflexivity. Qed.\n")
                f.write("Definition CANDS : list (Z * list Z) :=\n  [ "
                        + ";\n    ".join(f"({i}, {zl(code)})" for i, code, _, _ in cands) + " ].\n")
                f.write("Definition V : list (Z * bool) := Eval vm_compute in\n"
                        "  (map (fun c : Z * list Z => (fst c, release_ok FR EX G (snd c))) CANDS).\n")
                f.write("Example v_ok : map (fun c : Z * list Z => (fst c, release_ok FR EX G (snd c))) CANDS = V.\n"
                        "Proof. vm_cast_no_check (@eq_refl (list (Z * bool)) V). Qed.\n")
                f.write("Eval vm_compute in V.\n")
            for i, _, n, k in cands:
                idx.write(f"{goal}\t{label}\t{i}\t{n}\t{k}\n")
            written += 1
    print(f"{written} module statement(s) written")


if __name__ == "__main__":
    main()
