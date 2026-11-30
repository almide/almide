#!/usr/bin/env python3
"""For a statement of the defect module that has a refutation on file, ask the kernel for a RUN
of the function's tree in which the range is outside the block (proofs/GuardEscape.v), and for
the same about the module's own bytes (proofs/GuardEscapeClosed.v).

  escape_goals.py <goals dir> <goal> <refutation.v> <module.wasm> <path cut file> <out.v>

<goals dir>/index.tsv (path_goals.py) says which function and instruction of the `defect`
module the statement <goal> is about; the cut file has the path (its first instruction); the
module gives the type, import and function sections and the function's body. The refutation
(proofs/fixtures/history-replay/refuted/) gives the state it was shown false in:

  Proof. false_at (fun x : Z => if x =? <local> then <value> else ... else 0)
                  (tile <n> [<bytes of one word>]) <what the allocator answers>. Qed.

Untrusted: it only writes what the kernel is asked. <out.v> always compiles and prints

  ESC start <byte>                 the byte the path starts at (0: the function's first instruction)
  ESC read | unread                the body is a tree
  ESC apart | not-apart            no two instructions at one byte
  ESC escapes | no-escape          the kernel ran the tree from the state (the locals as the
                                   refutation names them, the memory its bytes, every call
                                   leaving that memory and answering the allocator's number)
                                   and came to the access with the range outside the block, in
                                   every reading the statement allows (`escapes_run ... = true`,
                                   and so `escapes ...` by `escapes_run_sound`)
  ESC same | not-same              (after escapes) the tree's path is the window's (`same_reading`)
  ESC refutes | not-refuted        (after same) `~ path_vc ...` by `escapes_refutes`
  ESC module | not-module          (after escapes) `function_escapes <the module's bytes> ...`:
                                   the tree is the kernel's own reading of the module's bytes

The run is of the tree's own list of instructions headed by the path's first (GuardEscape.v's
`escapes`: the rest of the block that instruction stands in), from the state the refutation
names for the path's first instruction. When the path starts at byte 0 that is a run of the
function from its entry; when it starts later, nothing is said of how a run of the function
comes there in that state.

Prints one line: `asked` and the byte the path starts at, or why nothing was written.
"""
import os
import re
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import adequacy_goals as AG
import wasm_read as W

FUEL = 20000
CHUNK = 4096        # bytes of the module in one definition
STATED = re.compile(r"Example c :\s*path_false\s+(\d+)\s*\[(.*?)\]\s*\[(.*?)\]\s*(true|false)\s*\((.*?)\)\.\s*Proof\.", re.S)
STATE = re.compile(r"Proof\.\s*false_at\s*\((.*?)\)\s*\(tile\s+(\d+)\s*\[(.*?)\]\)\s*(\d+)\.\s*Qed\.", re.S)


def main():
    gdir, goal, refuted, wasm, cut, out = sys.argv[1:7]
    src = open(refuted, encoding="utf-8").read()
    st, pr = STATED.search(src), STATE.search(src)
    if not st or not pr:
        print("not asked: the refutation is not of the form read here")
        return
    alloc, raw, rest, dst, why = st.groups()
    raw = [x.strip() for x in raw.split(";") if x.strip()]
    rest = [x.strip() for x in rest.split(";") if x.strip()]
    locs = re.findall(r"x =\? (\d+) then (\d+)", pr.group(1))
    copies, word, answer = pr.group(2), pr.group(3), pr.group(4)
    where = None
    for line in open(f"{gdir}/index.tsv", encoding="utf-8"):
        t = line.rstrip("\n").split("\t")
        if len(t) >= 4 and t[0] == goal and t[1] == "defect":
            where = (int(t[2]), int(t[3]))
            break
    if where is None:
        print("not asked: the statement is not one of the defect module's in the index")
        return
    func, at = where
    first = None
    for line in open(cut, encoding="utf-8"):
        t = line.split()
        if not t or t[0] != "ACCESS" or line.count("|") != 5:
            continue
        head, _wr, _rd, craw, _crest, _evs = line.split("|")
        h = head.split()
        if int(h[1]) == func and int(h[2]) == at and craw.split() == raw:
            first = int(h[6])
            break
    if first is None:
        print("not asked: no path of the cut file is the statement's")
        return
    m = W.Module(wasm)
    ins = W.instructions(m, func - m.nimp)
    base = ins[0].at
    if bytes(int(x) for x in raw) != m.bytes[ins[first].at:ins[at].end]:
        print("not asked: the window is not the body's bytes")
        return
    a, p = ins[first].at - base, ins[at].at - base
    secs = AG.sections(m.bytes)
    body = m.bytes[base:ins[-1].end]
    lit = AG.lit
    chunks = [m.bytes[i:i + CHUNK] for i in range(0, len(m.bytes), CHUNK)]
    args = f"{alloc} tree (Z.to_nat {a}) (Z.to_nat {p}) {dst} ({why})"
    state = f"(Z.to_nat {FUEL}) locs img {answer}"
    orc = f"(quiet (image_of img) {answer})"
    with open(out, "w", encoding="utf-8") as f:
        f.write("From Stdlib Require Import ZArith List Lia.\n"
                "From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardWasmRef GuardPathAdequate\n"
                "  GuardWasmRefDiff GuardEscape GuardModule GuardFunction GuardEscapeClosed.\n"
                "Import ListNotations.\nOpen Scope Z_scope.\n\n"
                + "".join(f"Definition c{i} : list Z := {lit(c)}.\n" for i, c in enumerate(chunks))
                + "Definition wasm : list Z := " + " ++ ".join(f"c{i}" for i in range(len(chunks))) + ".\n"
                f"Definition types : list Z := {lit(secs.get(1, b''))}.\n"
                f"Definition imps : list Z := {lit(secs.get(2, b''))}.\n"
                f"Definition funcs : list Z := {lit(secs.get(3, b''))}.\n"
                f"Definition body : list Z := {lit(body)}.\n"
                "Definition tree : list node := tree_or_nil types imps funcs body.\n"
                f"Definition img : list Z := concat (repeat [{word}] {copies}).\n"
                f"Definition locs : list (Z * Z) := [{'; '.join(f'({n}, {v})' for n, v in locs)}].\n"
                f"Definition bs : list Z := {lit(raw)}.\n"
                f"Definition rs : list Z := {lit(rest) if rest else '(@nil Z)'}.\n\n"
                "Goal True.\n"
                f"  idtac \"ESC\" \"start\" \"{a}\".\n"
                "  tryif (assert (Hread : tree_read types imps funcs body = true) by (vm_compute; reflexivity))\n"
                "  then idtac \"ESC\" \"read\" else idtac \"ESC\" \"unread\".\n"
                "  tryif (assert (Hinc : incb (poss tree) = true) by (vm_compute; reflexivity))\n"
                "  then (idtac \"ESC\" \"apart\";\n"
                f"        tryif (assert (Hrun : escapes_run {args} {state} = true) by (vm_compute; reflexivity))\n"
                "        then (idtac \"ESC\" \"escapes\";\n"
                f"              pose proof (escapes_run_sound {args} {state} Hrun) as He;\n"
                f"              (tryif (assert (Hsame : same_reading {alloc} (Z.to_nat {a}) (Z.to_nat {p}) tree bs rs) by same_auto)\n"
                "               then (idtac \"ESC\" \"same\";\n"
                f"                     tryif (assert (~ path_vc {alloc} bs rs {dst} ({why}))\n"
                f"                              by exact (escapes_refutes uo_real bo_real {orc} {alloc}\n"
                f"                                          (Z.to_nat {a}) (Z.to_nat {p}) tree bs rs {dst} ({why}) Hinc Hsame He))\n"
                "                     then idtac \"ESC\" \"refutes\" else idtac \"ESC\" \"not-refuted\")\n"
                "               else idtac \"ESC\" \"not-same\");\n"
                f"              (tryif (assert (function_escapes wasm {func} {alloc} (Z.to_nat {a}) (Z.to_nat {p}) {dst} ({why}))\n"
                f"                        by (apply (function_escapes_intro wasm types imps funcs {func} body {alloc}\n"
                f"                                     (Z.to_nat {a}) (Z.to_nat {p}) {dst} ({why}) {state});\n"
                "                            [ vm_compute; reflexivity | vm_compute; reflexivity | exact Hread | exact Hinc | exact Hrun ]))\n"
                "               then idtac \"ESC\" \"module\" else idtac \"ESC\" \"not-module\"))\n"
                "        else idtac \"ESC\" \"no-escape\")\n"
                "  else idtac \"ESC\" \"not-apart\".\n"
                "  exact I.\nQed.\n")
    # The answers of the calls leave the memory the image: a call that comes after a store undoes
    # it in the run asked for. Read off the instructions between the path's first and the access
    # in their order (a stand-in for the path; said, not proved).
    stored, undone = False, 0
    for x in ins[first:at]:
        if 0x36 <= x.op <= 0x3E or (x.op == 0xFC and x.sub in (10, 11)):
            stored = True
        elif x.op in (0x10, 0x11) and stored:
            undone += 1
    print(f"asked: function {func}, the path starts at byte {a}, the access is at byte {p}; "
          f"calls that come after a store on the way (their answer undoes it): {undone}")


if __name__ == "__main__":
    main()
