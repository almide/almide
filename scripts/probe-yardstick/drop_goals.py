#!/usr/bin/env python3
"""Statements for proofs/StructuralDrop.v: which functions of a kept module are bodies of the
release family (the five statements of `$dec_flat`, with the children handed on in front of the
free).

  drop_goals.py <path tools dir> <out dir> [--mutants] <label>=<module.wasm>,<proved dump> ...

The proved dump is `almide-anchor-check --proved-bytes` (the bytes of the four proven routines
as they ship, `SHIPPED <name> <index> <bytes...>`, and `EXIT <index>`). A module with no `dec`
and no `free` there has no statement.

Every function is a candidate that has one parameter, is none of the four, and whose first
bytes are the first bytes of a release (`local.get 0; global.get _; i32.lt_u; if; return; end;
local.get 0; i32.load 0`): a script's choice of what to ASK, no more. A function this leaves out
is not asked about; a function it lets in that is no release body is answered `false`.

Per module one file DR_<number>.v, about the MODULE'S OWN BYTES (proofs/StructuralDropClosed.v:
the kernel reads a function's body from the module itself):

  wasm            the module's bytes
  FR, EX, DEC     the indices the dump names the free, the exit and the `dec` by
  G               the global the module's own `dec` reads as the floor, computed by the kernel
  dec_ok          function DEC of the module decodes to StructuralRuntime.dec_body with FR, EX
                  and G (the statement proofs/check-shipped-routines.sh makes of the dump)
  free_ok         function FR of the module decodes to StructuralRuntime.free_body
  V, v_ok         per candidate's INDEX, is that function of the module a body of the release
                  family (`release_all wasm FR EX G`): computed, then checked by the kernel
                  (one computation, at `Qed`)

  LV, lv_ok       per candidate's index, its LAYOUT (proofs/StructuralDropLayout.v, `layouts_all`):
                  what the last reference hands on, as a list of items the kernel reads from the
                  body, with 1 when every routine it hands a word to takes one value and leaves
                  none by the module's own sections, 2 when one does not, 0 when the body has no
                  layout (not of the family, or a tail that is not a list of items). Printed
                  under the number 2001, a layout as numbers
                  (1 off k | 2 tag-offset tag n (off k)* | 3 stride n (off k)* | 4 global k)

  REC, RV, rv_ok  the emitter's own record of what each release routine hands on (the
                  `droplayouts` line of the module's .anchors, beside the .wasm; none on a
                  corpus kept before the emitter wrote it: REC is then empty), and per
                  candidate's index (`recorded_all`): 1 its layout, as the kernel reads it from
                  the body, is the record's and its routines have the types they must; 4 the
                  record's layout, a routine of another type; 2 the record names another; 3 the
                  record has none for it; 0 it has no layout. Printed under the number 2003

The dump's bytes of `dec` and of the free are given as the witnesses of dec_ok and free_ok: the
kernel compares them with what it reads from the module. The file prints V, LV and RV.
Writes <out dir>/records.tsv: DR_<number>, function index, the record's numbers. Writes <out dir>/index.tsv: DR_<number>, label, function index,
loads and stores in the function, the function's position among the defined ones (the number
the yardstick's access list names it by), and `-`.

With --mutants every candidate is asked about EIGHT more times, each with ONE byte of its body
changed (its place kept): a control of what `release_ok` refuses and of what it does not look
at. The changed bodies are asked under the number `function index + 1000000 * kind`, and the
index's last column names the kind:

  count-test   the test of the count (`i32.eqz`) becomes `i32.clz`: the children handed on and
               the block freed while it is shared
  free-callee  the callee of the last call with the block becomes another function
  count-store  the count is written 4 bytes further (into the length word)
  trap-test    the test in front of the trap (`i32.eq`) becomes `i32.ne`
  floor-test   the test against the floor (`i32.lt_u`) becomes `i32.ge_u`
  decrement    the count is lowered by 2
  field        the first payload word handed on is read 4 bytes further   } what the family does
  child        the routine the first word is handed to becomes another    } NOT look at: a body
                                                                           } with another layout
                                                                           } is a body of it too
For the changed bodies the file also prints, under the number 2002, each one's layout
(`release_layout` of the changed bytes, as numbers; `[0]` when it has none): a `field` or `child`
change is still a body of the family, and its LAYOUT is another one. And, under 2004, each
changed body's layout against the record of the function it was made from (1 the same, 2
another, 3 no record, 0 no layout).
"""
import os
import sys


def zl(bs):
    return "[" + "; ".join(str(b) for b in bs) + "]"


def record_of(wasm):
    """{shipped function index: numbers} of the `droplayouts` line beside the module, or None
    when the anchor file has no such line."""
    try:
        text = open(wasm[:-5] + ".anchors", encoding="utf-8").read()
    except OSError:
        return None
    for line in text.splitlines():
        if line == "droplayouts" or line.startswith("droplayouts "):
            out = {}
            for tok in line.split()[1:]:
                f, _, nums = tok.partition(":")
                if f.isdigit():
                    out[int(f)] = [] if nums in ("", "-") else [int(x) for x in nums.split(",")]
            return out
    return None


HEAD = """From AlmideTrust Require Import GuardModule.
From AlmideTrust Require Import RuntimeModel StructuralRuntime StructuralAlloc StructuralDecode StructuralShipped StructuralDrop StructuralDropClosed StructuralDropLayout.
From Stdlib Require Import ZArith List Bool.
Import ListNotations.
Open Scope Z_scope.
"""
CHUNK = 4096
# local.get 0; global.get <index>; i32.lt_u; if; return; end; local.get 0; i32.load 0
OPEN = [(0x20, 0), (0x23, None), (0x49, None), (0x04, None), (0x0F, None), (0x0B, None), (0x20, 0), (0x28, 0)]


KINDS = ["count-test", "free-callee", "count-store", "trap-test", "floor-test", "decrement", "field", "child", "flag"]


def mutants(W, ins, code, free_ix, exit_ix):
    """(kind, changed body) for each kind whose one byte this body has."""
    base = ins[0].at
    out = []

    def changed(at, value):
        b = list(code)
        if b[at - base] == value:
            return None
        b[at - base] = value
        return b

    def one_byte(x, width):
        return x.end == x.at + width

    def add(kind, b):
        if b is not None:
            out.append((kind, b))

    x = next((x for x in ins if x.op == 0x45), None)
    if x is not None:
        add("count-test", changed(x.at, 0x67))
    frees = [i for i in range(1, len(ins)) if ins[i].op == 0x10 and ins[i - 1].op == 0x20 and ins[i - 1].imm == 0
             and one_byte(ins[i], 2)]
    if frees:
        x = ins[frees[-1]]
        other = exit_ix if 0 <= exit_ix < 128 and exit_ix != x.imm else x.imm ^ 1
        add("free-callee", changed(x.at + 1, other))
    x = next((x for x in ins if x.op == 0x36 and x.imm == 0 and one_byte(x, 3)), None)
    if x is not None:
        add("count-store", changed(x.at + 2, 4))
    x = next((x for x in ins if x.op == 0x46), None)
    if x is not None:
        add("trap-test", changed(x.at, 0x47))
    x = next((x for x in ins if x.op == 0x49), None)
    if x is not None:
        add("floor-test", changed(x.at, 0x4F))
    x = next((x for x in ins if x.op == 0x41 and x.imm == 1 and one_byte(x, 2)), None)
    if x is not None:
        add("decrement", changed(x.at + 1, 2))
    x = next((x for x in ins if x.op == 0x28 and isinstance(x.imm, int) and 12 <= x.imm < 120 and one_byte(x, 3)), None)
    if x is not None:
        add("field", changed(x.at + 2, x.imm + 4))
    kids = [i for i in range(1, len(ins)) if ins[i].op == 0x10 and ins[i - 1].op == 0x28 and one_byte(ins[i], 2)]
    if kids:
        x = ins[kids[0]]
        other = x.imm ^ 1
        if other == free_ix:
            other = x.imm ^ 2
        if 0 <= other < 128:
            add("child", changed(x.at + 1, other))
    # the global a side entry's clearing is done under: the LAST global read of the body, when it
    # is not the first (the first is the floor's) -- another global, one byte
    reads = [x for x in ins if x.op == 0x23 and isinstance(x.imm, int) and one_byte(x, 2)]
    if len(reads) >= 2 and reads[-1].imm != reads[0].imm:
        x = reads[-1]
        other = x.imm ^ 1
        if other == reads[0].imm:
            other = x.imm ^ 2
        if 0 <= other < 128:
            add("flag", changed(x.at + 1, other))
    return out


def main():
    tools, out = sys.argv[1], sys.argv[2]
    specs = sys.argv[3:]
    with_mutants = "--mutants" in specs
    specs = [a for a in specs if a != "--mutants"]
    sys.path.insert(0, tools)
    import wasm_read as W
    os.makedirs(out, exist_ok=True)
    written = 0
    with_record = 0
    recs = open(f"{out}/records.tsv", "w", encoding="utf-8")
    with open(f"{out}/index.tsv", "w", encoding="utf-8") as idx:
        for number, spec in enumerate(specs):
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
                cands.append((m.nimp + k, code, accesses, k, "-"))
                if with_mutants:
                    for kind, b in mutants(W, ins, code, shipped["free"][0], exit_ix):
                        cands.append((m.nimp + k + 1000000 * (KINDS.index(kind) + 1), b, accesses, k, kind))
            if not cands:
                continue
            goal = f"DR_{number:05d}"
            real = [c for c in cands if c[4] == "-"]
            changed = [c for c in cands if c[4] != "-"]
            chunks = [m.bytes[i:i + CHUNK] for i in range(0, len(m.bytes), CHUNK)]
            with open(f"{out}/{goal}.v", "w", encoding="utf-8") as f:
                f.write(HEAD)
                f.write(f"(* {label} *)\n")
                f.write("".join(f"Definition wasm_{i} : list Z := {zl(c)}.\n" for i, c in enumerate(chunks)))
                f.write("Definition wasm : list Z := " + " ++ ".join(f"wasm_{i}" for i in range(len(chunks))) + ".\n")
                f.write(f"Definition FR : Z := {shipped['free'][0]}.\nDefinition EX : Z := ({exit_ix}).\n"
                        f"Definition DEC : Z := {shipped['dec'][0]}.\n")
                f.write("Definition G : Z := Eval vm_compute in (floor_of wasm FR EX DEC).\n")
                f.write("Example dec_ok : module_dec wasm FR EX DEC G.\n"
                        f"Proof. exists {zl(shipped['dec'][1])}. split; vm_compute; reflexivity. Qed.\n")
                f.write("Example free_ok : module_free wasm FR.\n"
                        f"Proof. exists {zl(shipped['free'][1])}. split; vm_compute; reflexivity. Qed.\n")
                f.write("Definition FS : list Z := [" + "; ".join(str(i) for i, _, _, _, _ in real) + "].\n")
                f.write("Definition V : list (Z * bool) := Eval vm_compute in (release_all wasm FR EX G FS).\n")
                f.write("Example v_ok : release_all wasm FR EX G FS = V.\n"
                        "Proof. vm_cast_no_check (@eq_refl (list (Z * bool)) V). Qed.\n")
                f.write("Eval vm_compute in V.\n")
                f.write("Definition LV : list (Z * Z * list Z) := Eval vm_compute in (layouts_all wasm FR EX G FS).\n")
                f.write("Example lv_ok : layouts_all wasm FR EX G FS = LV.\n"
                        "Proof. vm_cast_no_check (@eq_refl (list (Z * Z * list Z)) LV). Qed.\n")
                f.write("Eval vm_compute in (2001, LV).\n")
                rec = record_of(wasm)
                with_record += rec is not None
                for fi, nums in sorted((rec or {}).items()):
                    recs.write(f"{goal}\t{fi}\t{','.join(str(x) for x in nums) or '-'}\n")
                f.write("Definition REC : list (Z * list Z) := "
                        + ("[" + "; ".join(f"({fi}, {zl(nums) if nums else '(@nil Z)'})"
                                           for fi, nums in sorted((rec or {}).items())) + "]"
                           if rec else "(@nil (Z * list Z))") + ".\n")
                f.write("Definition RV : list (Z * Z) := Eval vm_compute in (recorded_all wasm FR EX G REC FS).\n")
                f.write("Example rv_ok : recorded_all wasm FR EX G REC FS = RV.\n"
                        "Proof. vm_cast_no_check (@eq_refl (list (Z * Z)) RV). Qed.\n")
                f.write("Eval vm_compute in (2003, RV).\n")
                if changed:
                    # the control: bodies with one byte changed are no function of the module; they
                    # are asked about as lists of bytes (StructuralDrop.release_ok, what
                    # `release_all` applies to a function's body)
                    f.write("Definition CHANGED : list (Z * list Z) :=\n  [ "
                            + ";\n    ".join(f"({i}, {zl(code)})" for i, code, _, _, _ in changed) + " ].\n")
                    f.write("Definition W : list (Z * bool) := Eval vm_compute in\n"
                            "  (map (fun c : Z * list Z => (fst c, release_ok FR EX G (snd c))) CHANGED).\n")
                    f.write("Example w_ok : map (fun c : Z * list Z => (fst c, release_ok FR EX G (snd c))) CHANGED = W.\n"
                            "Proof. vm_cast_no_check (@eq_refl (list (Z * bool)) W). Qed.\n")
                    f.write("Eval vm_compute in W.\n")
                    f.write("Definition WL : list (Z * Z * list Z) := Eval vm_compute in\n"
                            "  (map (fun c : Z * list Z => match release_layout FR EX G (snd c) with\n"
                            "                               | Some L => (fst c, 1, layout_code L)\n"
                            "                               | None => (fst c, 0, [0]) end) CHANGED).\n")
                    f.write("Eval vm_compute in (2002, WL).\n")
                    f.write("Definition WR : list (Z * Z) := Eval vm_compute in\n"
                            "  (map (fun c : Z * list Z => (fst c, match release_layout FR EX G (snd c) with\n"
                            "     | Some L => match rec_of REC (Z.modulo (fst c) 1000000) with\n"
                            "                 | Some r => if zs_eqb (layout_rec L) r then 1 else 2\n"
                            "                 | None => 3 end\n"
                            "     | None => 0 end)) CHANGED).\n")
                    f.write("Eval vm_compute in (2004, WR).\n")
            for i, _, n, k, kind in cands:
                idx.write(f"{goal}\t{label}\t{i}\t{n}\t{k}\t{kind}\n")
            written += 1
    recs.close()
    print(f"{written} module statement(s) written; {with_record} of them with the emitter's record of what its "
          f"release routines hand on (the `droplayouts` line)")


if __name__ == "__main__":
    main()
