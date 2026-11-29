#!/usr/bin/env python3
"""For every path cut_paths.py proposed, ask the kernel whether proofs/GuardPathAdequate.v's
theorem is about it: whether the path read off the function's TREE is the path the rule reads
off the window's BYTES.

  adequacy_goals.py <work dir> <label>=<module.wasm>=<path cut file> [...]

Untrusted: it only writes what the kernel is asked. Per module, <work>/<label>/M.v holds the
contents of the module's type, import and function sections, and per function with a path
<work>/<label>/B_<function>.v holds the body's instruction bytes. That those four are the
module's is the kernel's own reading, not this script's: <work>/<label>/Mod.v holds the
module's bytes, every one, and a proof that always compiles and prints

  MOD sections | sections-differ        `module_ok`: the module is framed as a module is, and
                                        its type, import and function sections hold what M.v says
  MOD <function> body | body-differs    `body_ok`: the instruction bytes of that function's entry
                                        in the code section are what B_<function>.v says

<work>/<label>/F_<function>_<n>.v (a function's paths, at most 120 a file) holds a name for the
tree the kernel reads from the body (`tree_or_nil`, with the signatures of the sections; not
written out: a tree's positions are unary numbers, and a function of a few thousand
instructions written out took gigabytes), and one proof that always compiles and prints what
the kernel could show:

  ADQ <function> read | unread          the body is a tree (`tree_read ... = true`, and so
                                        `tree_of ... = Some tree` by `tree_read_some`)
  ADQ <function> apart | not-apart      no two instructions at one byte (`incb (poss tree)`)
  ADQ <function> <instruction> same     `same_reading`: the two readings are one path
  ADQ <function> <instruction> now (Some <v>)
                                        (after `same`) the number the path gives the memory the
                                        access finds, as the kernel computes it (`now_of`): a
                                        statement about a length word in memory <v> is about the
                                        memory the access itself finds
  ADQ <function> <instruction> unread   the tree gives no path here (`tree_reading = WBad`)
  ADQ <function> <instruction> differs  neither could be shown

A line is printed only after the kernel's tactic proved the statement, and the file's `Qed`
checks every such proof again. <work>/index.tsv lists what was asked:

  <label> <function> <instruction> <byte of the path's first instruction> <byte of the access>
  <the file the path is asked in>
"""
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import wasm_read as W

HEAD = ("From Stdlib Require Import ZArith List.\n"
        "From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef "
        "GuardPathAdequate.\n")
OPEN = "Import ListNotations.\nOpen Scope Z_scope.\n\n"
CHUNK = 4096        # bytes of the module in one definition
PER = 120           # paths of a function in one file, at most
BUDGET = 500000     # ... and paths times bytes of body, about


def sections(b):
    """The content of each section of a module, by its id (the first of each)."""
    out, p = {}, 8
    while p < len(b):
        sid = b[p]
        size, p = W.uleb(b, p + 1)
        out.setdefault(sid, b[p:p + size])
        p += size
    return out


def lit(bs):
    return "[" + "; ".join(str(x) for x in bs) + "]"


def main():
    work = sys.argv[1]
    rows, files, nfuncs = [], 0, 0
    for arg in sys.argv[2:]:
        label, wasm, cut = arg.split("=", 2)
        m = W.Module(wasm)
        secs = sections(m.bytes)
        per = {}
        for line in open(cut, encoding="utf-8"):
            t = line.split()
            if not t or t[0] != "ACCESS":
                continue
            if line.count("|") != 5:
                sys.exit(f"{cut}: not a cutter line: {line.strip()[:80]}")
            head, _wr, _rd, raw, rest, _evs = line.split("|")
            _, func, at, _kind, alloc, _sig, first = head.split()
            if not (func.isdigit() and at.isdigit() and alloc.isdigit() and first.isdigit()):
                sys.exit(f"{cut}: not a cutter line: {line.strip()[:80]}")
            per.setdefault(int(func), []).append((int(at), int(first), int(alloc), raw.split(),
                                                  [] if rest.split() == ["-"] else rest.split()))
        if not per:
            continue
        d = f"{work}/{label}"
        os.makedirs(d, exist_ok=True)
        with open(f"{d}/M.v", "w", encoding="utf-8") as f:
            f.write("From Stdlib Require Import ZArith List.\n" + OPEN
                    + f"Definition types : list Z := {lit(secs.get(1, b''))}.\n"
                    + f"Definition imps : list Z := {lit(secs.get(2, b''))}.\n"
                    + f"Definition funcs : list Z := {lit(secs.get(3, b''))}.\n")
        # The module's own bytes, and the kernel's reading of them against what M.v and every
        # B_<function>.v hold (proofs/GuardModule.v). A file of its own: the function files do
        # not load the module.
        mod = ["From Stdlib Require Import ZArith List.\n",
               "From AlmideTrust Require Import GuardWindow GuardSigs GuardModule.\n",
               "From W Require M" + "".join(f" B_{func}" for func in sorted(per)) + ".\n", OPEN]
        chunks = [m.bytes[i:i + CHUNK] for i in range(0, len(m.bytes), CHUNK)]
        for i, c in enumerate(chunks):
            mod.append(f"Definition c{i} : list Z := {lit(c)}.\n")
        mod.append("Definition wasm : list Z := " + " ++ ".join(f"c{i}" for i in range(len(chunks))) + ".\n")
        mod.append("Definition code : option (nat * list (list Z)) := code_of (sections_of wasm).\n\n")
        mod.append("Goal True.\n"
                   "  tryif (assert (module_ok wasm M.types M.imps M.funcs = true) by (vm_compute; reflexivity))\n"
                   "  then idtac \"MOD\" \"sections\" else idtac \"MOD\" \"sections-differ\".\n")
        for func in sorted(per):
            mod.append(f"  tryif (assert (body_ok code {func} B_{func}.body = true) by (vm_compute; reflexivity))\n"
                       f"  then idtac \"MOD\" \"{func}\" \"body\" else idtac \"MOD\" \"{func}\" \"body-differs\".\n")
        mod.append("  exact I.\nQed.\n")
        with open(f"{d}/Mod.v", "w", encoding="utf-8") as f:
            f.write("".join(mod))
        for func in sorted(per):
            ins = W.instructions(m, func - m.nimp)
            base = ins[0].at
            body = m.bytes[base:ins[-1].end]
            with open(f"{d}/B_{func}.v", "w", encoding="utf-8") as f:
                f.write("From Stdlib Require Import ZArith List.\n" + OPEN + f"Definition body : list Z := {lit(body)}.\n")
            # A function's paths, some a file: one function of the corpus has more than a
            # thousand, and a file holds every proof it made until its `Qed`. Fewer a file the
            # longer the body is (a path's proof walks the tree): at most PER, at least 20.
            paths = sorted(per[func])
            step = max(20, min(PER, BUDGET // max(1, len(body))))
            for n, lo in enumerate(range(0, len(paths), step)):
                name = f"F_{func}_{n}"
                out = [HEAD, f"From W Require Import M B_{func}.\n", OPEN,
                       "Definition tree : list node := tree_or_nil types imps funcs body.\n\n",
                       "Goal True.\n",
                       "  tryif (assert (tree_read types imps funcs body = true) by (vm_compute; reflexivity))\n"
                       f"  then idtac \"ADQ\" \"{func}\" \"read\" else idtac \"ADQ\" \"{func}\" \"unread\".\n",
                       "  tryif (assert (incb (poss tree) = true) by (vm_compute; reflexivity))\n"
                       f"  then idtac \"ADQ\" \"{func}\" \"apart\" else idtac \"ADQ\" \"{func}\" \"not-apart\".\n"]
                for at, first, alloc, raw, rest in paths[lo:lo + step]:
                    if bytes(int(x) for x in raw) != m.bytes[ins[first].at:ins[at].end]:
                        sys.exit(f"{cut}: function {func} instruction {at}: the window is not the body's bytes")
                    a, p = ins[first].at - base, ins[at].at - base
                    # The two bytes as `Z.to_nat` of a binary number: written as unary numbers
                    # they were most of what a function's file held.
                    out.append(f"  let bs := constr:({lit(raw)}) in\n"
                               f"  let rs := constr:({lit(rest) if rest else '(@nil Z)'}) in\n"
                               f"  tryif (assert (same_reading {alloc} (Z.to_nat {a}) (Z.to_nat {p}) tree bs rs) by same_auto)\n"
                               f"  then (idtac \"ADQ\" \"{func}\" \"{at}\" \"same\";\n"
                               f"        let d := eval vm_compute in (now_of {alloc} bs rs) in\n"
                               f"        idtac \"ADQ\" \"{func}\" \"{at}\" \"now\" d)\n"
                               f"  else tryif (assert (tree_reading {alloc} (Z.to_nat {a}) (Z.to_nat {p}) tree = WBad) by (vm_compute; reflexivity))\n"
                               f"  then idtac \"ADQ\" \"{func}\" \"{at}\" \"unread\"\n"
                               f"  else idtac \"ADQ\" \"{func}\" \"{at}\" \"differs\".\n")
                    rows.append((label, str(func), str(at), str(a), str(p), name))
                out.append("  exact I.\nQed.\n")
                with open(f"{d}/{name}.v", "w", encoding="utf-8") as f:
                    f.write("".join(out))
                files += 1
            nfuncs += 1
    with open(f"{work}/index.tsv", "w", encoding="utf-8") as f:
        for r in rows:
            f.write("\t".join(r) + "\n")
    print(f"{len(rows)} path(s) of {nfuncs} function(s) in {len({r[0] for r in rows})} module(s), "
          f"asked in {files} file(s) of at most {PER} paths")


if __name__ == "__main__":
    main()
