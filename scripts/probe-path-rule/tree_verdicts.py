#!/usr/bin/env python3
"""Total the kernel's answers to tree_goals.py's closed statements.

  tree_verdicts.py <work dir> <mods dir>

<work>/asks.tsv lists every access asked (label, position, instruction, kind, file);
<work>/<label>/<file>.adq holds the `TREE` lines the kernel's tactic printed for that file (a
line is printed only after the statement was proved, and the file's `Qed` checks every such
proof again: a file that did not compile to the end counts for nothing, whatever it printed);
<mods>/<label>/a.anchors says which functions have an ownership record (the `recorded` column).

Prints, per rule and column, the accesses asked and those whose closed statement the kernel
proved, and writes <work>/tree.tsv (label, position, instruction, kind, the answer).
"""
import collections
import os
import sys


def frames_of(path):
    out = set()
    if not os.path.exists(path):
        return out
    for line in open(path, encoding="utf-8"):
        s = line.rstrip("\n")
        if s.startswith("rc ") and " " in s:
            for part in s.split(" ", 1)[1].split(";"):
                if "|" in part and part.split("|", 1)[0].strip().isdigit():
                    out.add(int(part.split("|", 1)[0]))
    return out


def main():
    work, mods = sys.argv[1], sys.argv[2]
    said, rcs, frames = {}, {}, {}
    tot = collections.defaultdict(collections.Counter)
    files = collections.Counter()
    out = []
    for line in open(f"{work}/asks.tsv", encoding="utf-8"):
        label, pos, j, kind, name = line.rstrip("\n").split("\t")
        key = (label, name)
        if key not in said:
            rc = "98"
            try:
                rc = open(f"{work}/{label}/{name}.rc", encoding="utf-8").read().split()[0]
            except (OSError, IndexError):
                pass
            rcs[key] = rc
            lines = set()
            p = f"{work}/{label}/{name}.adq"
            if rc == "0" and os.path.exists(p):
                for l in open(p, encoding="utf-8"):
                    t = l.split()
                    if len(t) >= 3 and t[0] == "TREE":
                        lines.add(tuple(x.strip('"') for x in t[1:]))
            said[key] = lines
            files["accepted to the end" if rc == "0" else "out of time" if rc in ("124", "137") else
                  "out of memory" if rc == "96" else "no answer" if rc == "98" else "did not compile"] += 1
        if label not in frames:
            frames[label] = frames_of(f"{mods}/{label}/a.anchors")
        col = "recorded" if int(pos) in frames[label] else "parts"
        func_lines = said[key]
        rc = rcs[key]
        if rc != "0":
            # 96: the file (or a file it needs) was stopped for the memory it came to hold
            ans = "out of time" if rc in ("124", "137") else "out of memory" if rc == "96" else "no answer"
        elif kind == "through":
            ans = "proved" if any(t[1] == "through" and t[2] == j for t in func_lines if len(t) >= 3) else "not proved"
        else:
            ans = "proved" if any(t[1] == kind for t in func_lines if len(t) >= 2) else "not proved"
        tot[(kind, col)][ans] += 1
        out.append((label, pos, j, kind, ans, col))
    with open(f"{work}/tree.tsv", "w", encoding="utf-8") as f:
        for r in out:
            f.write("\t".join(r) + "\n")
    print(f"== closed statements about the module's bytes (proofs/GuardTreeClosed.v): {len(out)} access(es) asked in "
          f"{sum(files.values())} file(s): " + "; ".join(f"{k} {v}" for k, v in sorted(files.items())))
    table(tot, len(out))


def table(tot, n_all):
    names = {"static": "constant addresses below the heap's start (function_statics)",
             "start": "header words at a parameter's start value (function_header_starts)",
             "fresh": "header words of a block the run allocated (function_header_fresh)",
             "through": "ranges inside a block the path allocated (function_through)"}
    print(f"   {'rule':<66} {'column':<9} {'asked':>7} {'proved':>7} {'not proved':>11} {'out of time':>12} {'out of memory':>14} {'no answer':>10}")
    for kind in ("static", "start", "fresh", "through"):
        for col in ("parts", "recorded"):
            c = tot[(kind, col)]
            n = sum(c.values())
            if n:
                print(f"   {names[kind]:<66} {col:<9} {n:>7} {c['proved']:>7} {c['not proved']:>11} {c['out of time']:>12} {c['out of memory']:>14} {c['no answer']:>10}")
    allp = sum(c["proved"] for c in tot.values())
    print(f"   proved in all: {allp} of {n_all} access(es) (recorded {sum(c['proved'] for (k, col), c in tot.items() if col == 'recorded')}, "
          f"parts {sum(c['proved'] for (k, col), c in tot.items() if col == 'parts')})")


def total(paths):
    """The same table over several shards' tree.tsv."""
    tot = collections.defaultdict(collections.Counter)
    n = 0
    for p in paths:
        for line in open(p, encoding="utf-8"):
            t = line.rstrip("\n").split("\t")
            if len(t) == 6:
                tot[(t[3], t[5])][t[4]] += 1
                n += 1
    print(f"== closed statements about the module's bytes (proofs/GuardTreeClosed.v), {len(paths)} shard(s): {n} access(es) asked")
    table(tot, n)


if __name__ == "__main__":
    if len(sys.argv) > 1 and sys.argv[1] == "--sum":
        total(sys.argv[2:])
    else:
        main()
