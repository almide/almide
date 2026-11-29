#!/usr/bin/env python3
"""Turn cut_acquires.py output into one Rocq file per frame.

  acquire_goals.py <work dir> <label>=<cut file> [<label>=<cut file>...]

The statements are GuardAcquireNone.v's, about one rule: every named acquire of the frame, in
the record's order, has a certificate; a certificate names its rc_inc call by its place among
the calls the kernel finds itself; every window lies within W bytes of its call's end
(cut_acquires.WINDOW); the alternatives are every two acquires the record holds in two arms of
one alternative.

For a frame whose acquires are all placed, <work>/A_<n>.v:

  Example c : acquire_frame W <alloc> <rc_inc> [body] [names] [certificates] [alternatives] = true.

For a frame with an acquire not placed and a refusal, <work>/N_<n>.v: the kernel tries every
window and every call the listed acquires may take, and is asked whether those are fewer than
the acquires (`acquire_none_sound`: then no certificates at all make `acquire_frame` accept),

  Example c : acquire_none W <alloc> <rc_inc> [body] [names] [alternatives] [acquires] = true.

For a frame with an acquire not placed, no refusal, and fewer calls of the rc_inc routine than
named acquires, <work>/S_<n>.v (`Example c : acquire_short <rc_inc> [body] <acquires> =
true.`), the kernel's own count. <work>/index.tsv has one line per frame with a named
acquire:

  <goal, or `-` when an acquire is not placed and nothing settles it> <label> <position>
  <function> <acquires> <placed> <the acquires not placed, or `-`>
"""
import os
import re
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import cut_acquires as CA

CERT = re.compile(r"^(L(\d+)|C(\d+)\.(\d+)|G(\d+)):(\d+):(\d+)$")
PAIR = re.compile(r"^P(\d+)-(\d+)$")
RET = re.compile(r"^R(\d+):(\d+):(\d+):(\d+):(\d+):(\d+):(\d+):(\d+(?:,\d+)*)$")
HEAD = ("From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardAcquire GuardRelease GuardSigs GuardReleaseNone GuardAcquireNone.\n"
        "From Stdlib Require Import ZArith List.\nImport ListNotations.\nOpen Scope Z_scope.\n\n")


def holder(m):
    """A certificate's holder as GuardAcquire.v spells it."""
    if m.group(2) is not None:
        return f"HLocal {m.group(2)}"
    if m.group(3) is not None:
        return f"HCell {m.group(3)} {m.group(4)}"
    return f"HGlobal {m.group(5)}"


def main():
    work = sys.argv[1]
    rows, count = [], {"A": 0, "N": 0, "S": 0}
    for arg in sys.argv[2:]:
        label, path = arg.split("=", 1)
        for line in open(path, encoding="utf-8"):
            t = line.split()
            if not t or t[0] == "UNREAD":
                continue
            if t[0] != "FRAME" or line.count("|") != 5:
                sys.exit(f"{path}: not a cutter line: {line.strip()[:80]}")
            head, names, certs, alts, body, refusal = line.split("|")
            names, certs = names.split(), certs.split()
            _, pos, func, alloc, inc, frac, calls = head.split()
            placed, total = frac.split("/")
            if not all(x.isdigit() for x in (pos, func, alloc, inc, placed, total, calls)) \
                    or not all(b.isdigit() for b in body.split()) or not all(n.isdigit() for n in names):
                sys.exit(f"{path}: a FRAME line is not numbers")
            if len(names) != int(total) or len(certs) != len(names):
                sys.exit(f"{path}: a FRAME line has {len(certs)} certificate(s) for {len(names)} name(s) of {total}")
            ps = []
            for a in alts.split():
                if a == "-":
                    continue
                p = PAIR.match(a)
                if not p:
                    sys.exit(f"{path}: not an alternative: {a}")
                ps.append(f"({p.group(1)}%nat, {p.group(2)}%nat)")
            bs = "; ".join(body.split())
            frame = f"{CA.WINDOW}%nat {alloc} {inc}\n  [{bs}]\n  [{'; '.join(names)}]"
            left = " ".join(n for n, c in zip(names, certs) if c == "?") or "-"

            def write(kind, stated):
                name = f"{kind}_{count[kind]:05d}"
                count[kind] += 1
                with open(f"{work}/{name}.v", "w", encoding="utf-8") as f:
                    f.write(HEAD + f"Example c : {stated} = true.\nProof. vm_compute. reflexivity. Qed.\n")
                rows.append((name, label, pos, func, total, placed, left))

            if "?" in certs:
                xs = refusal.split()
                if xs != ["-"]:
                    if not xs or not all(x.isdigit() for x in xs):
                        sys.exit(f"{path}: not a refusal: {refusal.strip()[:80]}")
                    write("N", f"acquire_none {frame}\n  [{'; '.join(ps)}]\n  [{'; '.join(x + '%nat' for x in xs)}]")
                elif int(calls) < int(total):
                    write("S", f"acquire_short {inc}\n  [{bs}]\n  {total}")
                else:
                    rows.append(("-", label, pos, func, total, placed, left))
                continue
            cs = []
            for c in certs:
                r = RET.match(c)
                if r:
                    l, k, npar, a, n1, call, fn, fb = r.groups()
                    cs.append(f"ATwo {l} {k}%nat {npar}%nat {a}%nat {n1}%nat {call}%nat {fn} [{'; '.join(fb.split(','))}]")
                    continue
                m = CERT.match(c)
                if not m:
                    sys.exit(f"{path}: not a certificate: {c}")
                cs.append(f"AOne ({holder(m)}) {m.group(6)}%nat {m.group(7)}%nat")
            # every named acquire of the record, its certificate, and the record's alternatives
            write("A", f"acquire_frame {frame}\n  [{'; '.join(cs)}]\n  [{'; '.join(ps)}]")
    with open(f"{work}/index.tsv", "w", encoding="utf-8") as f:
        for r in rows:
            f.write("\t".join(r) + "\n")
    print(f"{len(rows)} frame(s) with a named acquire, windows within {CA.WINDOW} bytes; {count['A']} with every acquire "
          f"placed, {count['N']} with a refusal to check and {count['S']} with fewer rc_inc calls than acquires, written "
          f"as statements")


if __name__ == "__main__":
    main()
