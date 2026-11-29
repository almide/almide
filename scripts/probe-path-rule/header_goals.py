#!/usr/bin/env python3
"""Turn cut_headers.py output into Rocq files, one per distinct statement.

  header_goals.py <work dir> <label>=<cut file> [<label>=<cut file>...]

Per `HEADER` line: `Example c : headers_ok <alloc> [body] [(base, start, access); ...] = true.
Proof. vm_compute. reflexivity. Qed.` Many modules hold the same function body, so a statement
is written once (<work>/H_<n>.v) and shared. <work>/index.tsv has one line per function with a
listed access:

  <goal> <label> <position> <function> <accesses listed>

and <work>/acc.tsv one line per listed access (goal, label, position, instruction, base kind:
`L` a local, `W` a 64-bit local, `F` an allocation of the path; and the base's number: the
local, or which allocation).
"""
import hashlib
import re
import sys

HEAD = ("From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardAcquire GuardTag GuardStatic GuardHeader.\n"
        "From Stdlib Require Import ZArith List.\nImport ListNotations.\nOpen Scope Z_scope.\n\n")
CERT = re.compile(r"^([LWF])(\d+):(\d+):(\d+):(\d+)$")
BASE = {"L": "HBLocal {}", "W": "HBWrap {}", "F": "HBFresh {}%nat"}


def main():
    work = sys.argv[1]
    rows, acc, known = [], [], {}
    for arg in sys.argv[2:]:
        label, path = arg.split("=", 1)
        for line in open(path, encoding="utf-8"):
            t = line.split()
            if not t:
                continue
            if t[0] != "HEADER" or line.count("|") != 2:
                sys.exit(f"{path}: not a cutter line: {line.strip()[:80]}")
            head, certs, body = line.split("|")
            _, pos, func, alloc, count = head.split()
            cs = []
            for c in certs.split():
                m = CERT.match(c)
                if not m:
                    sys.exit(f"{path}: not a certificate: {c}")
                cs.append(m.groups())
            if not all(b.isdigit() for b in body.split()) or len(cs) != int(count) or not alloc.isdigit():
                sys.exit(f"{path}: a HEADER line is not numbers")
            given = "; ".join(f"({BASE[k].format(n)}, {a}%nat, {p}%nat)" for k, n, a, p, _ in cs)
            stated = f"headers_ok {alloc}\n  [{'; '.join(body.split())}]\n  [{given}]"
            key = hashlib.sha256(stated.encode()).hexdigest()
            if key not in known:
                known[key] = f"H_{len(known):05d}"
                with open(f"{work}/{known[key]}.v", "w", encoding="utf-8") as f:
                    f.write(HEAD + f"Example c : {stated} = true.\nProof. vm_compute. reflexivity. Qed.\n")
            name = known[key]
            rows.append((name, label, pos, func, count))
            acc.extend((name, label, pos, j, k, n) for k, n, _, _, j in cs)
    with open(f"{work}/index.tsv", "w", encoding="utf-8") as f:
        for r in rows:
            f.write("\t".join(r) + "\n")
    with open(f"{work}/acc.tsv", "w", encoding="utf-8") as f:
        for r in acc:
            f.write("\t".join(r) + "\n")
    print(f"{len(rows)} function(s) with a header-word access through a local or a fresh block ({len(acc)} access(es)); "
          f"{len(known)} distinct statement(s) written")


if __name__ == "__main__":
    main()
