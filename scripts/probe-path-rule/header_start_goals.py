#!/usr/bin/env python3
"""Turn cut_header_start.py output into Rocq files, one per distinct statement.

  header_start_goals.py <work dir> <label>=<cut file> [<label>=<cut file>...]

Per `HSTART` line: `Example c : headers_start_ok <alloc> (tree_or_nil [types] [imports]
[functions] [body]) [(start, access, local); ...] = true. Proof. vm_compute. reflexivity. Qed.`
(proofs/GuardHeaderTree.v: the function's tree as the kernel reads it from the body and the
module's sections, no two instructions at one byte, and per listed access -- the tree never
assigns the local, a path of the tree from the start byte to the access, a call on the way or
not, and the access addressed, with nothing added, by what the local held where the path
starts, in the first twelve bytes.) A statement is written once (<work>/HS_<n>.v) and shared by
every module that holds the same body and sections. <work>/index.tsv has one line per function
with a listed access:

  <goal> <label> <position> <function> <accesses listed>

and <work>/acc.tsv one line per listed access:

  <goal> <label> <position> <instruction> <local> <P | L>

(`P`: the local is a parameter of the function -- the cutter's reading of the signature, which
the statement does not repeat; `L`: it is not.)
"""
import hashlib
import sys

HEAD = ("From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardWasmRef GuardPathAdequate\n"
        "  GuardAcquire GuardTag GuardStatic GuardThrough GuardFunction GuardHeaderTree.\n"
        "From Stdlib Require Import ZArith List.\nImport ListNotations.\nOpen Scope Z_scope.\n\n")


def nums(s):
    t = s.split()
    return "[" + "; ".join(t) + "]" if t else "(@nil Z)"


def main():
    work = sys.argv[1]
    rows, acc, known = [], [], {}
    for arg in sys.argv[2:]:
        label, path = arg.split("=", 1)
        secs = None
        for line in open(path, encoding="utf-8"):
            t = line.split()
            if not t:
                continue
            if t[0] == "SECS" and line.count("|") == 3:
                secs = [x.strip() for x in line.rstrip("\n").split("|")[1:]]
                if not all(b.isdigit() for s in secs for b in s.split()):
                    sys.exit(f"{path}: a SECS line is not numbers")
                continue
            if t[0] != "HSTART" or line.count("|") != 2 or secs is None:
                sys.exit(f"{path}: not a cutter line: {line.strip()[:80]}")
            head, certs, body = line.split("|")
            _, pos, func, alloc, count = head.split()
            cs = []
            for c in certs.split():
                f = c.split(":")
                if len(f) != 5 or not all(x.isdigit() for x in f[:4]) or f[4] not in ("P", "L"):
                    sys.exit(f"{path}: not a certificate: {c}")
                cs.append(f)
            if not all(b.isdigit() for b in body.split()) or len(cs) != int(count) or not alloc.isdigit():
                sys.exit(f"{path}: an HSTART line is not numbers")
            given = "; ".join(f"({a}%nat, {p}%nat, {n})" for n, a, p, _, _ in cs)
            stated = (f"headers_start_ok {alloc}\n  (tree_or_nil {nums(secs[0])}\n     {nums(secs[1])}\n"
                      f"     {nums(secs[2])}\n     [{'; '.join(body.split())}])\n  [{given}]")
            key = hashlib.sha256(stated.encode()).hexdigest()
            if key not in known:
                known[key] = f"HS_{len(known):05d}"
                with open(f"{work}/{known[key]}.v", "w", encoding="utf-8") as f:
                    f.write(HEAD + f"Example c : {stated} = true.\nProof. vm_compute. reflexivity. Qed.\n")
            name = known[key]
            rows.append((name, label, pos, func, count))
            acc.extend((name, label, pos, j, n, kind) for n, _, _, j, kind in cs)
    with open(f"{work}/index.tsv", "w", encoding="utf-8") as f:
        for r in rows:
            f.write("\t".join(r) + "\n")
    with open(f"{work}/acc.tsv", "w", encoding="utf-8") as f:
        for r in acc:
            f.write("\t".join(r) + "\n")
    params = sum(1 for r in acc if r[5] == "P")
    print(f"{len(rows)} function(s) with a header word at what a never-assigned local held at the start "
          f"({len(acc)} access(es), {params} of them at a parameter); {len(known)} distinct statement(s) written")


if __name__ == "__main__":
    main()
