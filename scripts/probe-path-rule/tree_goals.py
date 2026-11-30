#!/usr/bin/env python3
"""Ask the four rules that read a function's tree as CLOSED statements about a module's bytes
(untrusted: it only proposes and writes the questions; proofs/GuardTreeClosed.v's statements
have the module's bytes, the function's number and the allocator's number as their only terms,
and the kernel reads the tree, the allocator, the heap's start and the parameters itself).

  tree_goals.py <work dir> <label>=<module.wasm>=<static cut>=<header cut>=<paths cut>=<paths cut, calls> ...

<static cut>: `cut_static.py <module> <anchors> --calls`; <header cut>: `cut_header_start.py`;
<paths cut> and <paths cut, calls>: `cut_paths.py <module> <allocator>` without and with
`--calls` (the accesses asked are through_goals.py's: a block the path allocated, guessed only
by the path through calls).

Writes, per module with something to ask, <work>/<label>/ --

  M.v         the type, import and function sections
  Wasm.v      the module's bytes
  TreeOk.v    the kernel's reading of the bytes against M.v, and the code section's entries
  TreeHeap.v  `module_heap`: the allocator's body decodes to the proven allocator and its
              frontier global starts as the heap's start (only when the static cutter found
              one; a module it does not compile for has no statement that needs the allocator)
  B_<f>.v     a function's body
  C_<f>_<i>.v the questions about function f, at most PER a file; each prints

  TREE <f> body | not-body              the body is the module's code entry for f
  TREE <f> read | unread                the kernel reads it as a tree
  TREE <f> static <n> | static-not <n>  `function_statics`: the n listed accesses at constant
                                        addresses lie below the heap's start
  TREE <f> start <n> | start-not <n>    `function_header_starts`: the n listed header words are
                                        at what a PARAMETER held when the run started
  TREE <f> fresh <n> | fresh-not <n>    `function_header_fresh`: the n listed header words are
                                        at what an allocation of the run returned
  TREE <f> through <j> | through-not <j>
                                        `function_through`: the access at instruction j lies in
                                        a block the path allocated

and <work>/asks.tsv, one line per access asked:

  <label> <position> <instruction> <static | start | fresh | through> <file>
"""
import collections
import os
import re
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import wasm_read as W
import adequacy_goals as AG

PER = 30
CHUNK = 4096
OPEN = "Import ListNotations.\nOpen Scope Z_scope.\n\n"
HEAD = ("From Stdlib Require Import ZArith List Lia.\n"
        "From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef\n"
        "  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate\n"
        "  GuardModule GuardWrites GuardFunction GuardThrough GuardStaticTree GuardHeaderTree GuardHeaderFreshTree\n"
        "  GuardTreeClosed.\n")


def lit(bs):
    return "[" + "; ".join(str(x) for x in bs) + "]" if len(bs) else "(@nil Z)"


def paths(path):
    out = {}
    if not os.path.exists(path):
        return out
    for line in open(path, encoding="utf-8"):
        if not line.startswith("ACCESS ") or line.count("|") != 5:
            continue
        head, wr, rd, _raw, _rest, _evs = line.split("|")
        _, func, at, kind, alloc, _sig, first = head.split()
        out[(int(func), int(at))] = (kind, alloc, int(first), wr.split(), rd.split())
    return out


def main():
    work = sys.argv[1]
    rows = []
    totals = collections.Counter()
    for arg in sys.argv[2:]:
        label, wasm, stc, hsc, pcut, ccut = arg.split("=")
        m = W.Module(wasm)
        asks = collections.defaultdict(lambda: {"static": [], "start": [], "fresh": [], "through": []})
        heap = None                       # (allocator, frontier global, heap's start)
        halloc = {}
        for line in (open(stc, encoding="utf-8") if os.path.exists(stc) else []):
            t = line.split()
            if t and t[0] == "HEAP" and len(t) == 4:
                heap = (t[1], t[2], t[3])
            elif t and t[0] == "STATICT" and line.count("|") == 2:
                head, certs, _ = line.split("|")
                func = int(head.split()[2])
                for c in certs.split():
                    a, p, j = c.split(":")
                    asks[func]["static"].append((int(a), int(p), int(j)))
        for line in (open(hsc, encoding="utf-8") if os.path.exists(hsc) else []):
            t = line.split()
            if not t or t[0] not in ("HSTART", "HFRESH") or line.count("|") != 2:
                continue
            head, certs, _ = line.split("|")
            func = int(head.split()[2])
            halloc[func] = head.split()[3]          # the allocator's number the cutter read with
            for c in certs.split():
                f = c.split(":")
                if t[0] == "HSTART" and len(f) == 5 and f[4] == "P":
                    asks[func]["start"].append((int(f[1]), int(f[2]), int(f[0]), int(f[3])))
                elif t[0] == "HFRESH" and len(f) == 3:
                    asks[func]["fresh"].append((int(f[0]), int(f[1]), int(f[2])))
        P, C = paths(pcut), paths(ccut)
        for (func, at), (kind, alloc, first, wr, rd) in sorted(C.items()):
            if kind not in ("load", "store") or not alloc.isdigit():
                continue
            guess = wr if kind == "store" else rd
            ks = [g[1:] for g in guess if re.fullmatch(r"F\d+", g)]
            pg = P.get((func, at))
            pguess = (pg[3] if kind == "store" else pg[4]) if pg else []
            if not ks or any(re.fullmatch(r"F\d+", g) for g in pguess):
                continue
            if heap is None or alloc != heap[0]:
                continue                 # the path was read with another allocator than the module's
            asks[func]["through"].append((first, at, kind == "store", int(ks[0])))
        asks = {f: q for f, q in asks.items() if 0 <= f - m.nimp < len(m.bodies) and any(q.values())}
        if not asks:
            continue
        d = f"{work}/{label}"
        os.makedirs(d, exist_ok=True)
        secs = AG.sections(m.bytes)
        with open(f"{d}/M.v", "w", encoding="utf-8") as f:
            f.write("From Stdlib Require Import ZArith List.\n" + OPEN
                    + "".join(f"Definition {name} : list Z := {lit(secs.get(sid, b''))}.\n"
                              for name, sid in (("types", 1), ("imps", 2), ("funcs", 3))))
        chunks = [m.bytes[i:i + CHUNK] for i in range(0, len(m.bytes), CHUNK)]
        with open(f"{d}/Wasm.v", "w", encoding="utf-8") as f:
            f.write("From Stdlib Require Import ZArith List.\n" + OPEN
                    + "".join(f"Definition c{i} : list Z := {lit(c)}.\n" for i, c in enumerate(chunks))
                    + "Definition wasm : list Z := " + " ++ ".join(f"c{i}" for i in range(len(chunks))) + ".\n")
        with open(f"{d}/TreeOk.v", "w", encoding="utf-8") as f:
            f.write("From Stdlib Require Import ZArith List.\n"
                    "From AlmideTrust Require Import GuardWindow GuardSigs GuardModule GuardFunction.\n"
                    "From W Require M Wasm.\n" + OPEN
                    + "Lemma sections_ok : module_ok Wasm.wasm M.types M.imps M.funcs = true.\n"
                      "Proof. vm_compute. reflexivity. Qed.\n"
                      "Definition code_v : option (nat * list (list Z)) :=\n"
                      "  Eval vm_compute in code_of (sections_of Wasm.wasm).\n"
                      "Lemma code_ok : code_of (sections_of Wasm.wasm) = code_v.\n"
                      "Proof. vm_compute. reflexivity. Qed.\n")
        has_heap = False
        if heap is not None and 0 <= int(heap[0]) - m.nimp < len(m.bodies):
            try:
                ains = W.instructions(m, int(heap[0]) - m.nimp)
                abody = m.bytes[ains[0].at:ains[-1].end]
                exits = [i for i, (_mod, nm) in enumerate(m.imports) if nm == "proc_exit"]
                ex = exits[0] if exits else -1
                with open(f"{d}/TreeHeap.v", "w", encoding="utf-8") as f:
                    f.write("From Stdlib Require Import ZArith List.\n"
                            "From AlmideTrust Require Import GuardWindow GuardSigs GuardModule GuardFunction.\n"
                            "From AlmideTrust Require StructuralAlloc StructuralShipped.\n"
                            "From W Require M Wasm TreeOk.\n" + OPEN
                            + f"Definition alloc_bytes : list Z := {lit(abody)}.\n"
                              f"Lemma heap_ok : module_heap Wasm.wasm {heap[0]} ({heap[2]}).\n"
                              f"Proof.\n  exists {heap[1]}. split.\n"
                              f"  - exists ({ex}), alloc_bytes. split; [rewrite TreeOk.code_ok; vm_compute; reflexivity | reflexivity].\n"
                              "  - vm_compute. reflexivity.\nQed.\n")
                has_heap = True
            except W.Unread:
                pass
        for func, q in sorted(asks.items()):
            pos = func - m.nimp
            try:
                ins = W.instructions(m, pos)
            except W.Unread:
                continue
            base = ins[0].at
            body = m.bytes[base:ins[-1].end]
            np = m.nparams(pos)
            with open(f"{d}/B_{func}.v", "w", encoding="utf-8") as f:
                f.write("From Stdlib Require Import ZArith List.\n" + OPEN + f"Definition body : list Z := {lit(body)}.\n")
            intro = f"Wasm.wasm types imps funcs {func} body"
            items = []      # (kind, tactic text, [instructions])
            if q["static"] and has_heap:
                cs = sorted(set(q["static"]))
                given = "; ".join(f"({a}%nat, {p}%nat)" for a, p, _ in cs)
                items.append(("static", len(cs),
                              f"  tryif (assert (Hq : function_statics Wasm.wasm {func} {heap[0]} [{given}])\n"
                              f"           by (apply (function_statics_intro {intro} {heap[0]} ({heap[2]}) _ TreeOk.sections_ok Hb Hr\n"
                              "                         TreeHeap.heap_ok); vm_compute; reflexivity); clear Hq)\n"
                              f"  then idtac \"TREE\" \"{func}\" \"static\" \"{len(cs)}\" else idtac \"TREE\" \"{func}\" \"static-not\" \"{len(cs)}\".\n",
                              [j for _, _, j in cs]))
            if q["start"]:
                cs = sorted(set(q["start"]))
                given = "; ".join(f"({a}%nat, {p}%nat, {n})" for a, p, n, _ in cs)
                alloc = halloc.get(func, "0")
                items.append(("start", len(cs),
                              f"  tryif (assert (Hq : function_header_starts Wasm.wasm {func} {alloc} [{given}])\n"
                              f"           by (apply (function_header_starts_intro {intro} {alloc} {np}%nat _ TreeOk.sections_ok Hb Hr);\n"
                              "               vm_compute; reflexivity); clear Hq)\n"
                              f"  then idtac \"TREE\" \"{func}\" \"start\" \"{len(cs)}\" else idtac \"TREE\" \"{func}\" \"start-not\" \"{len(cs)}\".\n",
                              [j for _, _, _, j in cs]))
            if q["fresh"] and has_heap and halloc.get(func) == heap[0]:
                cs = sorted(set(q["fresh"]))
                given = "; ".join(f"({a}%nat, {p}%nat)" for a, p, _ in cs)
                items.append(("fresh", len(cs),
                              f"  tryif (assert (Hq : function_header_fresh Wasm.wasm {func} {heap[0]} [{given}])\n"
                              f"           by (apply (function_header_fresh_intro {intro} {heap[0]} ({heap[2]}) _ TreeOk.sections_ok Hb Hr\n"
                              "                         TreeHeap.heap_ok); vm_compute; reflexivity); clear Hq)\n"
                              f"  then idtac \"TREE\" \"{func}\" \"fresh\" \"{len(cs)}\" else idtac \"TREE\" \"{func}\" \"fresh-not\" \"{len(cs)}\".\n",
                              [j for _, _, j in cs]))
            if has_heap:
                for first, at, dst, k in sorted(set(q["through"])):
                    if not (0 <= first <= at < len(ins)):
                        continue
                    a, p = ins[first].at - base, ins[at].at - base
                    items.append(("through", 1,
                                  f"  tryif (assert (Hq : function_through Wasm.wasm {func} {heap[0]} {a}%nat {p}%nat {'true' if dst else 'false'} {k}%nat)\n"
                                  f"           by (apply (function_through_intro {intro} {heap[0]} ({heap[2]}) {a}%nat {p}%nat\n"
                                  f"                         {'true' if dst else 'false'} {k}%nat TreeOk.sections_ok Hb Hr Hi TreeHeap.heap_ok);\n"
                                  "               rewrite tree_eq; tree_auto); clear Hq)\n"
                                  f"  then idtac \"TREE\" \"{func}\" \"through\" \"{at}\" else idtac \"TREE\" \"{func}\" \"through-not\" \"{at}\".\n",
                                  [at]))
            for i in range(0, len(items), PER):
                name = f"C_{func}_{i // PER}"
                part = items[i:i + PER]
                with open(f"{d}/{name}.v", "w", encoding="utf-8") as f:
                    f.write(HEAD + f"From W Require Import M B_{func}.\nFrom W Require Wasm TreeOk"
                            + (" TreeHeap" if has_heap else "") + ".\n" + OPEN
                            # the tree computed once: a statement about a path would else read the
                            # body again for every path (`tree_eq` puts the computed tree in its place)
                            + "Definition tree : list node := Eval vm_compute in tree_or_nil types imps funcs body.\n"
                              "Lemma tree_eq : tree_or_nil types imps funcs body = tree.\n"
                              "Proof. vm_compute. reflexivity. Qed.\n\nGoal True.\n"
                            + "  tryif (assert (Hb : body_ok (code_of (sections_of Wasm.wasm)) " + str(func) + " body = true)\n"
                              "           by (rewrite TreeOk.code_ok; vm_compute; reflexivity))\n"
                            + f"  then idtac \"TREE\" \"{func}\" \"body\" else idtac \"TREE\" \"{func}\" \"not-body\".\n"
                              "  tryif (assert (Hr : tree_read types imps funcs body = true) by (vm_compute; reflexivity))\n"
                            + f"  then idtac \"TREE\" \"{func}\" \"read\" else idtac \"TREE\" \"{func}\" \"unread\".\n"
                              "  tryif (assert (Hi : incb (poss (tree_or_nil types imps funcs body)) = true) by (vm_compute; reflexivity))\n"
                              "  then idtac else idtac.\n"
                            + "".join(text for _, _, text, _ in part)
                            + "  exact I.\nQed.\n")
                for kind, n, _text, js in part:
                    totals[kind] += len(js)
                    rows.extend((label, str(pos), str(j), kind, name) for j in js)
        if not has_heap:
            totals["modules with no allocator found: only `start` asked"] += 1
    with open(f"{work}/asks.tsv", "w", encoding="utf-8") as f:
        for r in rows:
            f.write("\t".join(r) + "\n")
    print(f"{len(rows)} access(es) asked as closed statements: " + ", ".join(f"{k} {v}" for k, v in sorted(totals.items())))


if __name__ == "__main__":
    main()
