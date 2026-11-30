#!/usr/bin/env python3
"""Turn cut_static.py output into Rocq files, one per distinct statement.

  static_goals.py <work dir> <label>=<cut file> [<label>=<cut file>...]

Per `STATIC` line: `Example c : statics_ok <alloc> <heap start> [body] [(start, access); ...] =
true. Proof. vm_compute. reflexivity. Qed.` Many modules hold the same function body with the
same heap start, so a statement is written once (<work>/K_<n>.v) and shared. <work>/index.tsv
has one line per function with a listed access:

  <goal> <label> <position> <function> <accesses listed>

and <work>/acc.tsv one line per listed access (goal, label, position, instruction).

  static_goals.py --tree <work dir> <label>=<cut file> ...

reads `cut_static.py --calls` output instead (a `SECS` line and `STATICT` lines): per line,
`Example c : statics_tree_ok <alloc> <heap start> (tree_or_nil [types] [imports] [functions]
[body]) [(start, access); ...] = true.` (proofs/GuardStaticTree.v: the function's tree as the
kernel reads it from the body and the module's sections, no two instructions at one byte, and
every listed access placed by a path of the tree that may pass a call). <work>/KT_<n>.v.
"""
import hashlib
import sys

HEAD = ("From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardAcquire GuardTag GuardStatic.\n"
        "From Stdlib Require Import ZArith List.\nImport ListNotations.\nOpen Scope Z_scope.\n\n")
HEAD_T = ("From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardWasmRef GuardPathAdequate\n"
          "  GuardAcquire GuardTag GuardStatic GuardThrough GuardStaticTree.\n"
          "From Stdlib Require Import ZArith List.\nImport ListNotations.\nOpen Scope Z_scope.\n\n")


def nums(s):
    t = s.split()
    return "[" + "; ".join(t) + "]" if t else "(@nil Z)"


def main():
    tree = len(sys.argv) > 1 and sys.argv[1] == "--tree"
    args = sys.argv[2:] if tree else sys.argv[1:]
    work = args[0]
    want, prefix, head_text = ("STATICT", "KT", HEAD_T) if tree else ("STATIC", "K", HEAD)
    rows, acc, known = [], [], {}
    for arg in args[1:]:
        label, path = arg.split("=", 1)
        alloc = heap = secs = None
        for line in open(path, encoding="utf-8"):
            t = line.split()
            if not t:
                continue
            if t[0] == "HEAP":
                alloc, heap = t[1], t[3]
                continue
            if t[0] == "SECS" and line.count("|") == 3:
                secs = [x.strip() for x in line.rstrip("\n").split("|")[1:]]
                if not all(b.isdigit() for s in secs for b in s.split()):
                    sys.exit(f"{path}: a SECS line is not numbers")
                continue
            if t[0] != want or line.count("|") != 2 or alloc is None or (tree and secs is None):
                sys.exit(f"{path}: not a cutter line: {line.strip()[:80]}")
            head, certs, body = line.split("|")
            _, pos, func, count = head.split()
            cs = []
            for c in certs.split():
                a, p, j = c.split(":")
                if not all(x.isdigit() for x in (a, p, j)):
                    sys.exit(f"{path}: not a certificate: {c}")
                cs.append((a, p, j))
            if not all(b.isdigit() for b in body.split()) or len(cs) != int(count):
                sys.exit(f"{path}: a STATIC line is not numbers")
            given = "; ".join(f"({a}%nat, {p}%nat)" for a, p, _ in cs)
            if tree:
                stated = (f"statics_tree_ok {alloc} {heap}\n  (tree_or_nil {nums(secs[0])}\n     {nums(secs[1])}\n"
                          f"     {nums(secs[2])}\n     [{'; '.join(body.split())}])\n  [{given}]")
            else:
                stated = f"statics_ok {alloc} {heap}\n  [{'; '.join(body.split())}]\n  [{given}]"
            key = hashlib.sha256(stated.encode()).hexdigest()
            if key not in known:
                known[key] = f"{prefix}_{len(known):05d}"
                with open(f"{work}/{known[key]}.v", "w", encoding="utf-8") as f:
                    f.write(head_text + f"Example c : {stated} = true.\nProof. vm_compute. reflexivity. Qed.\n")
            name = known[key]
            rows.append((name, label, pos, func, count))
            acc.extend((name, label, pos, j) for _, _, j in cs)
    with open(f"{work}/index.tsv", "w", encoding="utf-8") as f:
        for r in rows:
            f.write("\t".join(r) + "\n")
    with open(f"{work}/acc.tsv", "w", encoding="utf-8") as f:
        for r in acc:
            f.write("\t".join(r) + "\n")
    print(f"{len(rows)} function(s) with an access at a constant address ({len(acc)} access(es)); "
          f"{len(known)} distinct statement(s) written")


if __name__ == "__main__":
    main()
