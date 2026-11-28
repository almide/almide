#!/usr/bin/env python3
"""Turn cut_fields.py output into one Rocq file per frame.

  field_goals.py <work dir> <label>=<cut file> [<label>=<cut file>...]

Per `FIELDS` line: <work>/F_<n>.v (`Example c : fields_walk [body] [(byte, o, w, z); ...] =
true. Proof. vm_compute. reflexivity. Qed.`, the accesses in the order they stand in the body:
GuardField.v's one walk over it). <work>/index.tsv has one line per frame:

  <goal> <label> <position> <function> <site stores> <accesses> <variant fields past the tag>
  <tag reads>

<work>/miss.tsv one line per `MISS` line (label, position, instruction, why), and
<work>/acc.tsv one line per located instruction (goal, label, position, instruction, kind).
"""
import collections
import sys

HEAD = ("From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardAcquire GuardField.\n"
        "From Stdlib Require Import ZArith List.\nImport ListNotations.\nOpen Scope Z_scope.\n\n")


def main():
    work = sys.argv[1]
    rows, miss, acc, n = [], [], [], 0
    for arg in sys.argv[2:]:
        label, path = arg.split("=", 1)
        for line in open(path, encoding="utf-8"):
            if line.startswith("MISS "):
                t = line.rstrip("\n").split(" ", 3)
                miss.append((label, t[1], t[2], t[3] if len(t) > 3 else ""))
                continue
            if not line.startswith("FIELDS ") or line.count("|") != 2:
                sys.exit(f"{path}: not a cutter line: {line.strip()[:80]}")
            head, certs, body = line.split("|")
            _, pos, func, count = head.split()
            kinds = collections.Counter()
            cs, located = [], []
            for c in certs.split():
                p, o, w, z, kind, j = c.split(":")
                if not all(x.isdigit() for x in (p, o, w, z, j)) or kind not in "savt":
                    sys.exit(f"{path}: not a located access: {c}")
                kinds[kind] += 1
                cs.append((int(p), f"({p}%nat, {o}, {w}, {z})"))
                located.append((j, kind))
            if not all(b.isdigit() for b in body.split()) or len(cs) != int(count):
                sys.exit(f"{path}: a FIELDS line is not numbers")
            name = f"F_{n:05d}"
            n += 1
            acc.extend((name, label, pos, j, kind) for j, kind in located)
            # `fields_walk` reads the body once and meets the accesses in the order they stand
            cs = [text for _, text in sorted(cs, key=lambda c: c[0])]
            with open(f"{work}/{name}.v", "w", encoding="utf-8") as f:
                f.write(HEAD + f"Example c : fields_walk\n  [{'; '.join(body.split())}]\n  [{'; '.join(cs)}] = true.\n"
                        "Proof. vm_compute. reflexivity. Qed.\n")
            rows.append((name, label, pos, func, str(kinds["s"]), str(kinds["a"]), str(kinds["v"]), str(kinds["t"])))
    with open(f"{work}/index.tsv", "w", encoding="utf-8") as f:
        for r in rows:
            f.write("\t".join(r) + "\n")
    with open(f"{work}/miss.tsv", "w", encoding="utf-8") as f:
        for r in miss:
            f.write("\t".join(r) + "\n")
    # one line per located instruction: its frame's statement, label, position, instruction, kind
    with open(f"{work}/acc.tsv", "w", encoding="utf-8") as f:
        for r in acc:
            f.write("\t".join(r) + "\n")
    tot = [sum(int(r[i]) for r in rows) for i in (4, 5, 6, 7)]
    print(f"{len(rows)} frame(s) with a located field event, written as statements: {tot[0]} site store(s), {tot[1]} access(es), "
          f"{tot[2]} variant field(s) past the tag, {tot[3]} tag read(s); {len(miss)} event(s) could not be stated")


if __name__ == "__main__":
    main()
