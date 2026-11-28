#!/usr/bin/env python3
"""Turn cut_tags.py output into one Rocq file per frame.

  tag_goals.py <work dir> <label>=<cut file> [<label>=<cut file>...]

Per `TAGS` line with a placed access: <work>/T_<n>.v (`Example c : tags_ok <alloc> [body]
[(start, access, case); ...] = true. Proof. vm_compute. reflexivity. Qed.`). <work>/index.tsv
has one line per frame with an access of a variant's field past the tag:

  <goal, or `-` when no access is placed> <label> <position> <function> <accesses> <placed>

and <work>/acc.tsv one line per placed access (goal, label, position, instruction).
"""
import sys

HEAD = ("From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardAcquire GuardTag.\n"
        "From Stdlib Require Import ZArith List.\nImport ListNotations.\nOpen Scope Z_scope.\n\n")


def main():
    work = sys.argv[1]
    rows, acc, n = [], [], 0
    for arg in sys.argv[2:]:
        label, path = arg.split("=", 1)
        alloc, frames = None, []
        for line in open(path, encoding="utf-8"):
            t = line.split()
            if not t or t[0] == "UNREAD":
                continue
            if t[0] == "ALLOC":
                alloc = t[1]
            elif t[0] == "TAGS" and line.count("|") == 3:
                frames.append(line)
            else:
                sys.exit(f"{path}: not a cutter line: {line.strip()[:80]}")
        if alloc is None:
            sys.exit(f"{path}: no ALLOC line")
        for line in frames:
            head, certs, _, body = line.split("|")
            _, pos, func, frac = head.split()
            placed, total = frac.split("/")
            cs = []
            for c in certs.split():
                if c == "-":
                    continue
                a, p, case, j = c.split(":")
                if not all(x.isdigit() for x in (a, p, case, j)):
                    sys.exit(f"{path}: not a certificate: {c}")
                cs.append((a, p, case, j))
            if not all(b.isdigit() for b in body.split()) or len(cs) != int(placed):
                sys.exit(f"{path}: a TAGS line is not numbers")
            if not cs:
                rows.append(("-", label, pos, func, total, placed))
                continue
            name = f"T_{n:05d}"
            n += 1
            given = "; ".join(f"({a}%nat, {p}%nat, {case})" for a, p, case, _ in cs)
            with open(f"{work}/{name}.v", "w", encoding="utf-8") as f:
                f.write(HEAD + f"Example c : tags_ok {alloc}\n  [{'; '.join(body.split())}]\n  [{given}] = true.\n"
                        "Proof. vm_compute. reflexivity. Qed.\n")
            rows.append((name, label, pos, func, total, placed))
            acc.extend((name, label, pos, j) for _, _, _, j in cs)
    with open(f"{work}/index.tsv", "w", encoding="utf-8") as f:
        for r in rows:
            f.write("\t".join(r) + "\n")
    with open(f"{work}/acc.tsv", "w", encoding="utf-8") as f:
        for r in acc:
            f.write("\t".join(r) + "\n")
    print(f"{len(rows)} frame(s) with an access of a variant's field past the tag "
          f"({sum(int(r[4]) for r in rows)} access(es), {sum(int(r[5]) for r in rows)} placed); {n} written as statements")


if __name__ == "__main__":
    main()
