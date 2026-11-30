#!/usr/bin/env python3
"""For a statement of the defect module that has a refutation on file, ask the kernel for a
reference RUN in which the range is outside the block (proofs/GuardEscape.v), and for the same
about the module's own bytes (proofs/GuardEscapeClosed.v).

  escape_goals.py <goals dir> <goal> <refutation.v> <module.wasm> <path cut file> <out.v>

<goals dir>/index.tsv (path_goals.py) says which function and instruction of the `defect`
module the statement <goal> is about; the cut file has the path (its first instruction); the
module gives the type, import and function sections and the function's body. The refutation
(proofs/fixtures/history-replay/refuted/) gives the state it was shown false in:

  Proof. false_at (fun x : Z => if x =? <local> then <value> else ... else 0)
                  (tile <n> [<bytes of one word>]) <what the allocator answers>. Qed.

Two runs are asked for, from that one state (the locals as the refutation names them, the
memory its bytes, every call leaving the memory those bytes again and answering the
allocator's number), and they are different things (GuardEscape.v's `form`):

  the WHOLE function from its first instruction. When every local the refutation names is one
      of the function's parameters this is the form `FromEntry <np>` (label `entry`): the
      state is one the function is entered in. When it names a local that is not a parameter
      it is the form `FromTop` (label `top`): a run of the body from its first instruction in
      a state no call enters it in.
  the list of instructions headed by the PATH's first (label `path`, form `FromPath`): the
      rest of the block that instruction stands in. Nothing is said of how a run of the
      function comes there in that state, and a function that guards the access before the
      path has such runs too: by itself not evidence of a defect.

Untrusted: it only writes what the kernel is asked. <out.v> always compiles and prints

  ESC start <byte>                 the byte the path starts at (0: the function's first instruction)
  ESC params <np> beyond <k>       the function's parameters (the kernel checks the number
                                   against the module's sections in the `module` step) and how
                                   many locals the refutation names that are not parameters
  ESC read | unread                the body is a tree
  ESC apart | not-apart            no two instructions at one byte
  ESC same | not-same              the tree's path is the window's (`same_reading`)
  ESC <form> escapes | no-escape   <form> is `entry` or `top`, then `path`: the kernel made the
                                   run and came to the access with the range outside the
                                   block, in every reading the statement allows
                                   (`escapes_run <form> ... = true`, so `escapes <form> ...`)
  ESC <form> refutes | not-refuted (after escapes and same) `~ path_vc ...` by `escapes_refutes`
  ESC <form> module | not-module   (after escapes; for `path` only when the whole function did
                                   not escape) `function_escapes <the module's bytes> ...`: the
                                   tree is the kernel's own reading of the module's bytes, and
                                   for `entry` the number of parameters is the module's

With `--entered <out2.v>` after the six arguments, and when the refutation names a local that is
not a parameter, a second file is written that asks ONE more run: the function ENTERED with the
parameters the refutation names and every other local zero (the locals it names that are not
parameters are dropped: the function's own instructions have to set them). It prints

  ESC entered escapes | no-escape  `escapes_run (FromEntry <np>) ... = true` from that state
  ESC entered refutes | not-refuted
  ESC entered module | not-module

A run that escapes here is a run of the function from a state a caller could enter it in; the
memory is still the refutation's bytes and the calls still answer as written down.

Prints one line: `asked` and what was asked, or why nothing was written.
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
    np = m.nparams(func - m.nimp)
    beyond = sum(1 for n, _v in locs if int(n) >= np)
    whole, wform = ("entry", f"(FromEntry {np})") if beyond == 0 else ("top", "FromTop")
    secs = AG.sections(m.bytes)
    body = m.bytes[base:ins[-1].end]
    lit = AG.lit
    chunks = [m.bytes[i:i + CHUNK] for i in range(0, len(m.bytes), CHUNK)]
    # Hints for `is_allocator` (the closed statement asks it; the kernel checks each): the body of
    # the function the statement takes for the allocator, the import its exits call, the one
    # global it sets.
    abody, ex, frontier = b"", -1, 0
    if alloc.lstrip("-").isdigit() and 0 <= int(alloc) - m.nimp < len(m.bodies):
        try:
            ains = W.instructions(m, int(alloc) - m.nimp)
            abody = m.bytes[ains[0].at:ains[-1].end]
            sets = sorted({x.imm for x in ains if x.op == 0x24})
            frontier = sets[0] if len(sets) == 1 else 0
        except W.Unread:
            pass
    exits = [i for i, (_mod, nm) in enumerate(m.imports) if nm == "proc_exit"]
    ex = exits[0] if exits else -1
    args = f"{alloc} tree (Z.to_nat {a}) (Z.to_nat {p}) {dst} ({why})"
    state = f"(Z.to_nat {FUEL}) locs img {answer}"
    orc = f"(calls_reset (image_of img) {answer})"

    def refutes(label, form, hyp):
        return (f"        (tryif (assert (~ path_vc {alloc} bs rs {dst} ({why}))\n"
                f"                  by exact (escapes_refutes uo_real bo_real {orc} {form} {alloc}\n"
                f"                              (Z.to_nat {a}) (Z.to_nat {p}) tree bs rs {dst} ({why}) Hinc Hsame\n"
                f"                              (escapes_run_sound {form} {args} {state} {hyp})))\n"
                f"         then idtac \"ESC\" \"{label}\" \"refutes\" else idtac \"ESC\" \"{label}\" \"not-refuted\")")

    def module(label, form, hyp):
        return (f"        (tryif (assert (function_escapes wasm {func} {alloc} {form} (Z.to_nat {a}) (Z.to_nat {p}) {dst} ({why}))\n"
                f"                  by (apply (function_escapes_intro wasm types imps funcs {func} body {alloc} {form}\n"
                f"                               (Z.to_nat {a}) (Z.to_nat {p}) {dst} ({why}) {state} abody ({ex}) ({frontier}));\n"
                f"                      [ vm_compute; reflexivity | vm_compute; reflexivity | exact Hread | exact Hinc\n"
                f"                      | vm_compute; reflexivity | vm_compute; reflexivity | vm_compute; reflexivity\n"
                f"                      | exact {hyp} ]))\n"
                f"         then idtac \"ESC\" \"{label}\" \"module\" else idtac \"ESC\" \"{label}\" \"not-module\")")

    def prelude(the_locs):
        return ("From Stdlib Require Import ZArith List Lia.\n"
                "From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardWasmRef GuardPathAdequate\n"
                "  GuardWasmRefDiff GuardEscape GuardModule GuardFunction GuardEscapeClosed.\n"
                "Import ListNotations.\nOpen Scope Z_scope.\n\n"
                + "".join(f"Definition c{i} : list Z := {lit(c)}.\n" for i, c in enumerate(chunks))
                + "Definition wasm : list Z := " + " ++ ".join(f"c{i}" for i in range(len(chunks))) + ".\n"
                f"Definition types : list Z := {lit(secs.get(1, b''))}.\n"
                f"Definition imps : list Z := {lit(secs.get(2, b''))}.\n"
                f"Definition funcs : list Z := {lit(secs.get(3, b''))}.\n"
                f"Definition body : list Z := {lit(body)}.\n"
                f"Definition abody : list Z := {lit(abody) if len(abody) else '(@nil Z)'}.\n"
                "Definition tree : list node := tree_or_nil types imps funcs body.\n"
                f"Definition img : list Z := concat (repeat [{word}] {copies}).\n"
                f"Definition locs : list (Z * Z) := [{'; '.join(f'({n}, {v})' for n, v in the_locs)}].\n"
                f"Definition bs : list Z := {lit(raw)}.\n"
                f"Definition rs : list Z := {lit(rest) if rest else '(@nil Z)'}.\n\n")

    entered = sys.argv[sys.argv.index("--entered") + 1] if "--entered" in sys.argv else None
    if entered and beyond > 0:
        eform = f"(FromEntry {np})"
        with open(entered, "w", encoding="utf-8") as f:
            f.write(prelude([(n, v) for n, v in locs if int(n) < np])
                    + "Goal True.\n"
                    "  tryif (assert (Hread : tree_read types imps funcs body = true) by (vm_compute; reflexivity))\n"
                    "  then idtac else idtac \"ESC\" \"entered\" \"unread\".\n"
                    "  tryif (assert (Hinc : incb (poss tree) = true) by (vm_compute; reflexivity))\n"
                    "  then idtac else idtac \"ESC\" \"entered\" \"not-apart\".\n"
                    f"  tryif (assert (Hsame : same_reading {alloc} (Z.to_nat {a}) (Z.to_nat {p}) tree bs rs) by same_auto)\n"
                    "  then idtac else idtac \"ESC\" \"entered\" \"not-same\".\n"
                    f"  tryif (assert (Hent : escapes_run {eform} {args} {state} = true) by (vm_compute; reflexivity))\n"
                    "  then (idtac \"ESC\" \"entered\" \"escapes\";\n"
                    + refutes("entered", eform, "Hent") + ";\n"
                    + module("entered", eform, "Hent") + ")\n"
                    "  else idtac \"ESC\" \"entered\" \"no-escape\".\n"
                    "  exact I.\nQed.\n")
    with open(out, "w", encoding="utf-8") as f:
        f.write(prelude(locs)
                + "Goal True.\n"
                f"  idtac \"ESC\" \"start\" \"{a}\".\n"
                f"  idtac \"ESC\" \"params\" \"{np}\" \"beyond\" \"{beyond}\".\n"
                "  tryif (assert (Hread : tree_read types imps funcs body = true) by (vm_compute; reflexivity))\n"
                "  then idtac \"ESC\" \"read\" else idtac \"ESC\" \"unread\".\n"
                "  tryif (assert (Hinc : incb (poss tree) = true) by (vm_compute; reflexivity))\n"
                "  then idtac \"ESC\" \"apart\" else idtac \"ESC\" \"not-apart\".\n"
                f"  tryif (assert (Hsame : same_reading {alloc} (Z.to_nat {a}) (Z.to_nat {p}) tree bs rs) by same_auto)\n"
                "  then idtac \"ESC\" \"same\" else idtac \"ESC\" \"not-same\".\n"
                f"  tryif (assert (Hwhole : escapes_run {wform} {args} {state} = true) by (vm_compute; reflexivity))\n"
                f"  then (idtac \"ESC\" \"{whole}\" \"escapes\";\n"
                + refutes(whole, wform, "Hwhole") + ";\n"
                + module(whole, wform, "Hwhole") + ")\n"
                f"  else idtac \"ESC\" \"{whole}\" \"no-escape\".\n"
                f"  tryif (assert (Hpath : escapes_run FromPath {args} {state} = true) by (vm_compute; reflexivity))\n"
                "  then (idtac \"ESC\" \"path\" \"escapes\";\n"
                + refutes("path", "FromPath", "Hpath") + ";\n"
                "        (tryif (assert (Hdone : True) by (pose proof Hwhole; exact I)) then idtac\n"
                "         else\n"
                + module("path", "FromPath", "Hpath") + "))\n"
                "  else idtac \"ESC\" \"path\" \"no-escape\".\n"
                "  exact I.\nQed.\n")
    # The answers of the calls leave the memory the image: a call that comes after a store undoes
    # it in the run asked for. Read off the instructions between the path's first and the access
    # in their order (a stand-in for the path; said, not proved).
    def undone_in(part):
        stored, n = False, 0
        for x in part:
            if 0x36 <= x.op <= 0x3E or (x.op == 0xFC and x.sub in (10, 11)):
                stored = True
            elif x.op in (0x10, 0x11) and stored:
                n += 1
        return n

    # The runs from the function's entry or first instruction execute what stands BEFORE the
    # path's first instruction too: the same count over every instruction before the access
    # (in their order in the body, not the order a run takes them: an upper reading of position).
    print(f"asked: function {func} of {np} parameter(s), the path starts at byte {a}, the access is at byte {p}; "
          f"locals the state names that are not parameters: {beyond}; "
          f"calls that come after a store on the way (their answer undoes it): {undone_in(ins[first:at])}; "
          f"the same counted from the function's first instruction to the access: {undone_in(ins[:at])}")


if __name__ == "__main__":
    main()
