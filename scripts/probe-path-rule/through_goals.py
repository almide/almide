#!/usr/bin/env python3
"""State, per load and store that only a path THROUGH CALLS places in a block the path
allocated, the path rule's statement about the function's tree (untrusted: it only proposes;
the kernel reads the tree from the module's own bytes and proves or does not prove each).

  through_goals.py <work dir> <label>=<module.wasm>,<plain cut>,<calls cut> ...

<plain cut> is `cut_paths.py <module> <allocator>` and <calls cut> the same with `--calls`: a
path that may pass a call of another function. An access is asked here when the path through
calls guesses its range to lie in a block allocation number k of the path returned (`F<k>`) and
the plain path has no such guess (the plain statement, about a window of bytes, is asked
elsewhere). Per such access,

  Definition T := tree_or_nil [types] [imports] [functions] [body].
  Example c : incb (poss T) = true /\\ tree_vc <alloc> <start byte> <access byte> T <written?> (WFresh <k>).
  Proof. split; [vm_compute; reflexivity | tree_auto]. Qed.

(proofs/GuardThrough.v: `tree_vc` is the path rule's verification condition for the path the
tree gives from the start byte to the access, a call on the way or not; `adequate_tree` then
says of EVERY run of the tree that the access's range lies in the block that allocation
returned.) A statement is written once (<work>/PT_<n>.v) and shared by every module that holds
the same body and sections. <work>/acc.tsv has one line per access asked:

  <goal> <label> <position> <instruction> <load | store> <plain guess: - | h | L>
"""
import hashlib
import os
import re
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import wasm_read as W
import adequacy_goals as AG

HEAD = ("From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef\n"
        "  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate\n"
        "  GuardModule GuardWrites GuardThrough.\n"
        "From Stdlib Require Import ZArith List Lia.\nImport ListNotations.\nOpen Scope Z_scope.\n\n")


def accesses(path):
    out = {}
    for line in open(path, encoding="utf-8"):
        if not line.startswith("ACCESS ") or line.count("|") != 5:
            continue
        head, wr, rd, _raw, _rest, _evs = line.split("|")
        _, func, at, kind, alloc, _sig, first = head.split()
        out[(int(func), int(at))] = (kind, alloc, int(first), wr.split(), rd.split())
    return out


def lit(bs):
    return "[" + "; ".join(str(x) for x in bs) + "]" if len(bs) else "(@nil Z)"


def main():
    work = sys.argv[1]
    acc, known = [], {}
    for arg in sys.argv[2:]:
        label, rest = arg.split("=", 1)
        wasm, plain, calls = rest.split(",")
        m = W.Module(wasm)
        secs = AG.sections(m.bytes)
        P, C = accesses(plain), accesses(calls)
        per_func = {}
        for (func, at), (kind, alloc, first, wr, rd) in sorted(C.items()):
            if kind not in ("load", "store") or not alloc.isdigit():
                continue
            guess = wr if kind == "store" else rd
            ks = [g[1:] for g in guess if re.fullmatch(r"F\d+", g)]
            if not ks:
                continue
            pg = P.get((func, at))
            pguess = (pg[3] if kind == "store" else pg[4]) if pg else []
            if any(re.fullmatch(r"F\d+", g) for g in pguess):
                continue
            k = func - m.nimp
            if not 0 <= k < len(m.bodies):
                continue
            if k not in per_func:
                try:
                    per_func[k] = W.instructions(m, k)
                except W.Unread:
                    per_func[k] = None
            ins = per_func[k]
            if ins is None or not (0 <= first <= at < len(ins)):
                continue
            base = ins[0].at
            body = m.bytes[base:ins[-1].end]
            dst = "true" if kind == "store" else "false"
            stated = (f"Definition T : list node :=\n  tree_or_nil {lit(secs.get(1, b''))}\n    {lit(secs.get(2, b''))}\n"
                      f"    {lit(secs.get(3, b''))}\n    {lit(body)}.\n\n"
                      f"Example c : incb (poss T) = true\n  /\\ tree_vc {alloc} {ins[first].at - base}%nat {ins[at].at - base}%nat T {dst} "
                      f"(WFresh {ks[0]}%nat).\n")
            key = hashlib.sha256(stated.encode()).hexdigest()
            if key not in known:
                known[key] = f"PT_{len(known):05d}"
                with open(f"{work}/{known[key]}.v", "w", encoding="utf-8") as f:
                    f.write(HEAD + stated + "Proof. split; [vm_compute; reflexivity | tree_auto]. Qed.\n")
            was = "h" if pguess == ["h"] else "L" if any(g.startswith("L") for g in pguess) else "-"
            acc.append((known[key], label, str(k), str(at), kind, was))
    with open(f"{work}/acc.tsv", "w", encoding="utf-8") as f:
        for r in acc:
            f.write("\t".join(r) + "\n")
    print(f"{len(acc)} access(es) only a path through calls places in a block the path allocated "
          f"({sum(1 for r in acc if r[4] == 'store')} store(s), {sum(1 for r in acc if r[4] == 'load')} load(s)); "
          f"{len(known)} distinct statement(s) written")


if __name__ == "__main__":
    main()
