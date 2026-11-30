#!/usr/bin/env python3
"""Turn cut_views.py output into Rocq files.

  view_goals.py <work dir> <label>=<cut file> [<label>=<cut file>...]

Per `GLOBAL` line: <work>/W_<n>.v (`Example c : rebinders_closed <g> [the functions that may
rebind it] <ind> [the table's functions] [(function, [body]); ...] = true.`), every defined
function of the module given. Per `VIEW` line: <work>/V_<n>.v (`Example c : views_ok <alloc>
<g> [the functions that may rebind it] <ind> [body] = true.`), and <work>/C_<n>.v, the
kernel's own count of the calls that may rebind g in that body (`rebind_points ... = <the
count the cutter printed>`). <work>/index.tsv has one line per statement:

  <goal> <label> <closed | views | count> <position or -> <function or -> <g> <calls that may rebind g, or the functions listed>
"""
import sys

HEAD = ("From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardAcquire GuardView.\n"
        "From Stdlib Require Import ZArith List.\nImport ListNotations.\nOpen Scope Z_scope.\n\n")
PROOF = "Proof. vm_compute. reflexivity. Qed.\n"


def zs(text):
    t = text.split()
    if t == ["-"]:
        return []
    if not all(x.isdigit() for x in t):
        sys.exit(f"not numbers: {text[:60]}")
    return t


def main():
    work = sys.argv[1]
    rows, nw, nv = [], 0, 0
    for arg in sys.argv[2:]:
        label, path = arg.split("=", 1)
        alloc, fns, globs, views = None, {}, {}, []
        for line in open(path, encoding="utf-8"):
            t = line.split()
            if not t:
                continue
            if t[0] == "MODULE":
                alloc = t[1]
            elif t[0] == "FN":
                head, body = line.split("|")
                fns[head.split()[1]] = zs(body)
            elif t[0] == "GLOBAL":
                head, reb, tbl = line.split("|")
                _, g, ind = head.split()
                globs[g] = (ind == "1", zs(reb), zs(tbl))
            elif t[0] == "VIEW":
                views.append(t[1:5])
            else:
                sys.exit(f"{path}: not a cutter line: {line.strip()[:80]}")
        if alloc is None:
            sys.exit(f"{path}: no MODULE line")
        for g, (ind, reb, tbl) in globs.items():
            name = f"W_{nw:05d}"
            nw += 1
            every = "; ".join(f"({f}, [{'; '.join(b)}])" for f, b in fns.items())
            with open(f"{work}/{name}.v", "w", encoding="utf-8") as f:
                f.write(HEAD + f"Example c : rebinders_closed {g} [{'; '.join(reb)}] {'true' if ind else 'false'} "
                        f"[{'; '.join(tbl)}]\n  [{every}] = true.\n" + PROOF)
            rows.append((name, label, "closed", "-", "-", g, str(len(reb))))
        for pos, func, g, points in views:
            ind, reb, _ = globs[g]
            body = "; ".join(fns[func])
            given = f"[{'; '.join(reb)}] {'true' if ind else 'false'}"
            name = f"V_{nv:05d}"
            with open(f"{work}/{name}.v", "w", encoding="utf-8") as f:
                f.write(HEAD + f"Example c : views_ok {alloc} {g} {given}\n  [{body}] = true.\n" + PROOF)
            rows.append((name, label, "views", pos, func, g, points))
            cname = f"C_{nv:05d}"
            with open(f"{work}/{cname}.v", "w", encoding="utf-8") as f:
                f.write(HEAD + f"Example c : rebind_points {len(fns[func]) + 1} {given}\n  [{body}] = {points}%nat.\n" + PROOF)
            rows.append((cname, label, "count", pos, func, g, points))
            nv += 1
    with open(f"{work}/index.tsv", "w", encoding="utf-8") as f:
        for r in rows:
            f.write("\t".join(r) + "\n")
    print(f"{nw} counted global(s) with a list of the functions that may rebind it, and {nv} function(s) with a call "
          f"that may, written as statements")


if __name__ == "__main__":
    main()
