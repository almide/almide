#!/usr/bin/env python3
"""How long the kernel took a module: every answer file's seconds, added up per module.

  module_seconds.py <corpus dir>

<corpus dir> is scripts/probe-adequacy.sh's, after `sum` has every shard's answers:
goals/index.tsv (goal, label, ...) with goals/<goal>.rc, and adq/<label>/*.rc
(`<exit code> <seconds>`). A path statement several modules share is counted in each of them:
the figure is what checking that module alone would take, one file after another on the
runner's one core. Files that did not finish count the seconds they were given.
"""
import collections
import glob
import os
import sys


def seconds(path):
    try:
        return int(open(path, encoding="utf-8").read().split()[1])
    except (OSError, IndexError, ValueError):
        return None


def spread(xs):
    xs = sorted(xs)
    n = len(xs)
    pick = lambda q: xs[min(n - 1, int(q * n))]
    return f"least {xs[0]}, median {pick(0.5)}, nine in ten under {pick(0.9)}, most {xs[-1]}, all {sum(xs)}"


def main():
    out = sys.argv[1]
    goals = collections.defaultdict(set)
    index = f"{out}/goals/index.tsv"
    if os.path.exists(index):
        for line in open(index, encoding="utf-8"):
            t = line.rstrip("\n").split("\t")
            if len(t) > 1 and t[0] not in ("-", "h"):
                goals[t[1]].add(t[0])
    cache = {}
    path_s, file_s, missing = {}, {}, 0
    labels = sorted(set(goals) | {os.path.basename(d) for d in glob.glob(f"{out}/adq/*") if os.path.isdir(d)})
    for label in labels:
        total = 0
        for g in goals.get(label, ()):
            if g not in cache:
                cache[g] = seconds(f"{out}/goals/{g}.rc")
            if cache[g] is None:
                missing += 1
            else:
                total += cache[g]
        path_s[label] = total
        total = 0
        for rc in glob.glob(f"{out}/adq/{label}/*.rc"):
            s = seconds(rc)
            if s is not None:
                total += s
        file_s[label] = total
    if not labels:
        print("== kernel seconds a module: no module")
        return
    both = [path_s[l] + file_s[l] for l in labels]
    print(f"== kernel seconds a module ({len(labels)} module(s); path statements + function, whole-function and "
          f"module files): {spread(both)}")
    print(f"   of which path statements: {spread(list(path_s.values()))}; answer files missing {missing}")
    print(f"   of which function, whole-function and module files: {spread(list(file_s.values()))}")


if __name__ == "__main__":
    main()
