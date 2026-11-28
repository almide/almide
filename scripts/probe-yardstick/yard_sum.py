#!/usr/bin/env python3
"""The yardstick: every load and store of the corpus, and which check judged it, in two columns
(a reader that only counts what the kernel's answers and the listings say).

  yard_sum.py <dir>

<dir> holds
  acc/<label>.tsv        access_list.py's listing of a module (position, function index,
                         instruction, load|store, kind of function)
  gates/routines.tsv     proofs/check-shipped-routines.sh's verdicts (label, routines, ok|...)
  gates/windows.tsv      proofs/check-shipped-windows.sh's (label, function, access, bytes, ok|REFUSED)
  gates/fresh.tsv        proofs/check-shipped-fresh.sh's (label, function, access, ok|REFUSED)
  gates/loops.tsv        proofs/check-shipped-loops.sh's (label, function, access, class; accepted above 4)
  ranges.tsv             path_verdicts.py's (label, function index, instruction, kind, signature,
                         range, verdict, ...): an access counts when every range of it is `proved`
  field/acc.tsv          field_goals.py's (goal, label, position, instruction, kind) and
  field/<goal>.rc        the kernel's answer for the frame's statement (`0 <seconds>`: accepted)
  tag/acc.tsv, .rc       tag_goals.py's (goal, label, position, instruction): a variant field past
                         the tag the kernel put under its tag test; such a field counts as a
                         located field judged in full, any other stays `layout only`
  static/acc.tsv, .rc    static_goals.py's (goal, label, position, instruction): an access at a
                         constant address the kernel put below the heap

A file that is missing counts nothing and is named in the output. The two columns:

  the parts' column      functions with no ownership record of their own (the runtime's routines,
                         the release routines, the signed helpers, everything else unrecorded):
                         counted by BODY (the shipped body is one the kernel decodes to a proven
                         routine), with what the per-access checks judge there listed beside it
  the recorded column    functions the witness has an ownership record for: counted ACCESS BY
                         ACCESS (windows, fresh blocks, loops, located fields, paths)
"""
import collections
import glob
import os
import sys


def pct(n, d):
    return f"{100.0 * n / d:.1f}%" if d else "-"


def rows(path, missing):
    if not os.path.exists(path):
        missing.append(path)
        return []
    return [l.rstrip("\n").split("\t") for l in open(path, encoding="utf-8")]


def main():
    d = sys.argv[1]
    missing = []
    cls, kind, fidx = {}, {}, {}          # (label, k, j) -> class / load|store ; (label, f) -> k
    labels = []
    for p in sorted(glob.glob(f"{d}/acc/*.tsv")):
        label = os.path.basename(p)[:-4]
        labels.append(label)
        for line in open(p, encoding="utf-8"):
            t = line.split()
            if len(t) != 5 or t[0] == "UNREAD":
                continue
            k, f, j = int(t[0]), int(t[1]), int(t[2])
            cls[(label, k, j)] = t[4]
            kind[(label, k, j)] = t[3]
            fidx[(label, f)] = k
    total = len(cls)
    print(f"== yardstick: {len(labels)} module(s), {total} loads and stores "
          f"(load {sum(1 for v in kind.values() if v == 'load')}, store {sum(1 for v in kind.values() if v == 'store')})")

    judged = collections.defaultdict(set)     # rule -> set of accesses
    stray = collections.Counter()             # rule -> verdicts that name no listed load or store

    def add(rule, key):
        if key in cls:
            judged[rule].add(key)
        else:
            stray[rule] += 1

    proven_ok = {r[0] for r in rows(f"{d}/gates/routines.tsv", missing) if len(r) > 2 and r[2] == "ok"}
    for key, c in cls.items():
        if c.startswith("proven:") and key[0] in proven_ok:
            judged["proven body"].add(key)
    for r in rows(f"{d}/gates/windows.tsv", missing):
        if len(r) > 4 and r[4] == "ok" and r[1].isdigit() and r[2].isdigit():
            add("windows", (r[0], int(r[1]), int(r[2])))
    for r in rows(f"{d}/gates/fresh.tsv", missing):
        if len(r) > 3 and r[3] == "ok" and r[1].isdigit() and r[2].isdigit():
            add("fresh blocks", (r[0], int(r[1]), int(r[2])))
    for r in rows(f"{d}/gates/loops.tsv", missing):
        if len(r) > 3 and r[3].isdigit() and int(r[3]) > 4 and r[1].isdigit() and r[2].isdigit():
            add("loops", (r[0], int(r[1]), int(r[2])))

    per = collections.defaultdict(list)
    bulk = collections.Counter()
    for r in rows(f"{d}/ranges.tsv", missing):
        if len(r) < 7:
            continue
        label, f, j, k_, verdict = r[0], int(r[1]), int(r[2]), r[3], r[6]
        if k_ in ("copy", "fill"):
            bulk[(k_, verdict)] += 1
            continue
        per[(label, fidx.get((label, f), -1), j)].append(verdict)
    for key, vs in per.items():
        if set(vs) == {"proved"}:
            add("paths", key)

    frame_ok = {}
    for r in rows(f"{d}/field/acc.tsv", missing):
        if len(r) < 5:
            continue
        goal, label, pos, j, k_ = r
        if goal not in frame_ok:
            try:
                frame_ok[goal] = open(f"{d}/field/{goal}.rc", encoding="utf-8").read().split()[0] == "0"
            except OSError:
                frame_ok[goal] = False
        if frame_ok[goal]:
            add("fields: a variant field past the tag (inside its layout; its tag test is not judged)" if k_ == "v"
                else "fields", (label, int(pos), int(j)))

    def accepted(sub):
        """The accesses <dir>/<sub>/acc.tsv lists (goal, label, position, instruction) whose
        statement the kernel accepted."""
        ok, out = {}, []
        for r in rows(f"{d}/{sub}/acc.tsv", missing):
            if len(r) < 4:
                continue
            goal, label, pos, j = r[:4]
            if goal not in ok:
                try:
                    ok[goal] = open(f"{d}/{sub}/{goal}.rc", encoding="utf-8").read().split()[0] == "0"
                except OSError:
                    ok[goal] = False
            if ok[goal]:
                out.append((label, int(pos), int(j)))
        return out

    # the tag rule: a variant field past the tag that the kernel put under its tag test is a
    # located field judged in full (its layout by the field rule, its case by this one)
    VAR = "fields: a variant field past the tag (inside its layout; its tag test is not judged)"
    tagged = set()
    for key in accepted("tag"):
        if key in cls:
            tagged.add(key)
        else:
            stray["tag tests"] += 1
    under = judged[VAR] & tagged
    judged["fields"] |= under
    judged[VAR] -= under
    for key in accepted("static"):
        add("constant addresses", key)

    for p in missing:
        print(f"   MISSING, counted as nothing: {os.path.relpath(p, d)}")
    for rule, n in sorted(stray.items()):
        print(f"   {rule}: {n} verdict(s) name an instruction that is no listed load or store (not counted)")
    if bulk:
        print("   bulk copies and fills are not in this count; the path rule's ranges for them: "
              + ", ".join(f"{k} {v} {n}" for (k, v), n in sorted(bulk.items())))

    access_rules = ["windows", "fresh blocks", "loops", "fields", "constant addresses", "paths"]
    by_access = set().union(*(judged[r] for r in access_rules)) if judged else set()

    parts = {k for k, c in cls.items() if not c.startswith("recorded")}
    recorded = set(cls) - parts

    def table(title, col, body_rule):
        n = len(col)
        print(f"\n== {title}: {n} loads and stores ({pct(n, total)} of the corpus)")
        sub = collections.Counter(cls[k].split(":")[0] if not cls[k].startswith("proven:") else cls[k] for k in col)
        print("   by kind of function: " + ", ".join(f"{c} {m}" for c, m in sub.most_common()))
        if body_rule:
            b = judged["proven body"] & col
            print(f"   in a body the kernel decodes to a proven routine   {len(b):>8}  {pct(len(b), n)} of the column, {pct(len(b), total)} of the corpus")
        for r in access_rules:
            x = judged[r] & col
            print(f"   {r:<50} {len(x):>8}  {pct(len(x), n)}")
        x = under & col
        print(f"   (of the fields: a variant field under its tag test {len(x):>8}  {pct(len(x), n)})")
        x = judged[VAR] & col
        print(f"   fields, a variant field past the tag (layout only) {len(x):>8}  {pct(len(x), n)}")
        u = by_access & col
        print(f"   any access-by-access check                         {len(u):>8}  {pct(len(u), n)}")
        if body_rule:
            a = (judged["proven body"] | by_access) & col
            print(f"   a proven body, or an access-by-access check        {len(a):>8}  {pct(len(a), n)}")
        return u

    table("the parts' column (functions with no ownership record)", parts, True)
    table("the recorded column (functions with an ownership record)", recorded, False)

    acc_all = judged["proven body"] | by_access
    print(f"\n== both columns: {len(acc_all)} of {total} ({pct(len(acc_all), total)})")
    gates = judged["windows"] | judged["fresh blocks"] | judged["loops"]
    print(f"   develop's three access checks together                {len(gates):>8}  {pct(len(gates), total)}")
    print(f"   with the proven bodies                                {len(gates | judged['proven body']):>8}  {pct(len(gates | judged['proven body']), total)}")
    print(f"   the path rule alone                                   {len(judged['paths']):>8}  {pct(len(judged['paths']), total)}")
    print(f"   the three checks and the path rule together           {len(gates | judged['paths']):>8}  {pct(len(gates | judged['paths']), total)}")
    print(f"   the field rule alone                                  {len(judged['fields']):>8}  {pct(len(judged['fields']), total)}")
    print(f"   the static-area rule alone                            {len(judged['constant addresses']):>8}  {pct(len(judged['constant addresses']), total)}")
    whole = collections.Counter()
    for k in cls:
        whole[(k[0], k[1])] += 1
    hit = collections.Counter()
    for k in acc_all:
        hit[(k[0], k[1])] += 1
    full = {f for f, n in whole.items() if hit[f] == n}
    in_full = sum(whole[f] for f in full)
    print(f"   functions whose EVERY load and store is judged: {len(full)} of {len(whole)} with one; they hold "
          f"{in_full} of the {total} ({pct(in_full, total)})")
    print("   overlaps (accesses two checks both judge):")
    names = ["proven body"] + access_rules
    for i, a in enumerate(names):
        for b in names[i + 1:]:
            m = len(judged[a] & judged[b])
            if m:
                print(f"      {a} and {b}: {m}")
    only = collections.Counter()
    for r in access_rules:
        others = set().union(*(judged[o] for o in access_rules if o != r))
        only[r] = len(judged[r] - others)
    print("   judged by one access-by-access check and no other: " + ", ".join(f"{r} {n}" for r, n in only.items()))


if __name__ == "__main__":
    main()
