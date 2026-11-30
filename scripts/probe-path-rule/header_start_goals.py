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

  header_start_goals.py --fresh <work dir> <label>=<cut file> ...

reads the `HFRESH` lines of the same files instead: `Example c : headers_fresh_tree_ok <alloc>
(tree_or_nil ...) [(start, access); ...] = true.` (proofs/GuardHeaderFreshTree.v: per listed
access, a path of the tree from the start byte to the access, a call on the way or not, and the
access addressed, with nothing added, by what an allocation OF THAT PATH returned, in the first
twelve bytes.) <work>/HF_<n>.v; acc.tsv then has (goal, label, position, instruction).
"""
import hashlib
import sys

HEAD = ("From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardWasmRef GuardPathAdequate\n"
        "  GuardAcquire GuardTag GuardStatic GuardThrough GuardFunction GuardHeaderTree.\n"
        "From Stdlib Require Import ZArith List.\nImport ListNotations.\nOpen Scope Z_scope.\n\n")
HEAD_F = ("From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardWasmRef GuardPathAdequate\n"
          "  GuardAcquire GuardTag GuardStatic GuardThrough GuardHeaderFreshTree.\n"
          "From Stdlib Require Import ZArith List.\nImport ListNotations.\nOpen Scope Z_scope.\n\n")


def nums(s):
    t = s.split()
    return "[" + "; ".join(t) + "]" if t else "(@nil Z)"


def main():
    fresh = len(sys.argv) > 1 and sys.argv[1] == "--fresh"
    args = sys.argv[2:] if fresh else sys.argv[1:]
    work = args[0]
    want, skip, prefix, head_text, nfields = (("HFRESH", "HSTART", "HF", HEAD_F, 3) if fresh
                                              else ("HSTART", "HFRESH", "HS", HEAD, 5))
    rows, acc, known = [], [], {}
    for arg in args[1:]:
        label, path = arg.split("=", 1)
        secs = None
        for line in open(path, encoding="utf-8"):
            t = line.split()
            if not t or t[0] == skip:
                continue
            if t[0] == "SECS" and line.count("|") == 3:
                secs = [x.strip() for x in line.rstrip("\n").split("|")[1:]]
                if not all(b.isdigit() for s in secs for b in s.split()):
                    sys.exit(f"{path}: a SECS line is not numbers")
                continue
            if t[0] != want or line.count("|") != 2 or secs is None:
                sys.exit(f"{path}: not a cutter line: {line.strip()[:80]}")
            head, certs, body = line.split("|")
            _, pos, func, alloc, count = head.split()
            cs = []
            for c in certs.split():
                f = c.split(":")
                if len(f) != nfields or not all(x.isdigit() for x in f[:nfields - (0 if fresh else 1)]) \
                        or (not fresh and f[4] not in ("P", "L")):
                    sys.exit(f"{path}: not a certificate: {c}")
                cs.append(f)
            if not all(b.isdigit() for b in body.split()) or len(cs) != int(count) or not alloc.isdigit():
                sys.exit(f"{path}: an {want} line is not numbers")
            tree = (f"(tree_or_nil {nums(secs[0])}\n     {nums(secs[1])}\n"
                    f"     {nums(secs[2])}\n     [{'; '.join(body.split())}])")
            if fresh:
                given = "; ".join(f"({a}%nat, {p}%nat)" for a, p, _ in cs)
                stated = f"headers_fresh_tree_ok {alloc}\n  {tree}\n  [{given}]"
            else:
                given = "; ".join(f"({a}%nat, {p}%nat, {n})" for n, a, p, _, _ in cs)
                stated = f"headers_start_ok {alloc}\n  {tree}\n  [{given}]"
            key = hashlib.sha256(stated.encode()).hexdigest()
            if key not in known:
                known[key] = f"{prefix}_{len(known):05d}"
                with open(f"{work}/{known[key]}.v", "w", encoding="utf-8") as f:
                    f.write(head_text + f"Example c : {stated} = true.\nProof. vm_compute. reflexivity. Qed.\n")
            name = known[key]
            rows.append((name, label, pos, func, count))
            if fresh:
                acc.extend((name, label, pos, j) for _, _, j in cs)
            else:
                acc.extend((name, label, pos, j, n, kind) for n, _, _, j, kind in cs)
    with open(f"{work}/index.tsv", "w", encoding="utf-8") as f:
        for r in rows:
            f.write("\t".join(r) + "\n")
    with open(f"{work}/acc.tsv", "w", encoding="utf-8") as f:
        for r in acc:
            f.write("\t".join(r) + "\n")
    if fresh:
        print(f"{len(rows)} function(s) with a header word at what an allocation returned, kept across a call "
              f"({len(acc)} access(es)); {len(known)} distinct statement(s) written")
    else:
        params = sum(1 for r in acc if r[5] == "P")
        print(f"{len(rows)} function(s) with a header word at what a never-assigned local held at the start "
              f"({len(acc)} access(es), {params} of them at a parameter); {len(known)} distinct statement(s) written")


if __name__ == "__main__":
    main()
