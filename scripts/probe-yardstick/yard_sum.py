#!/usr/bin/env python3
"""The yardstick: every load and store of the corpus, and which check judged it, in two columns
(a reader that only counts what the kernel's answers and the listings say).

  yard_sum.py <dir> [--only <prefix> | --except <prefix>]

With `--only`, the modules whose label starts with the prefix are counted and no other; with
`--except`, the others (the contract programs are `spec_...`; a program kept from outside any
check's fixture list has another prefix).

<dir> holds
  acc/<label>.tsv        access_list.py's listing of a module (position, function index,
                         instruction, load|store, kind of function, body hash)
  gates/routines.tsv     proofs/check-shipped-routines.sh's verdicts (label, routines, ok|...)
  gates/windows.tsv      proofs/check-shipped-windows.sh's (label, function, access, bytes, ok|REFUSED)
  gates/fresh.tsv        proofs/check-shipped-fresh.sh's (label, function, access, ok|REFUSED)
  gates/loops.tsv        proofs/check-shipped-loops.sh's (label, function, access, class; accepted above 4)
  ranges.tsv             path_verdicts.py's (label, function index, instruction, kind, signature,
                         range, verdict, guess, seconds, basis)
  field/acc.tsv          field_goals.py's (goal, label, position, instruction, kind) and
  field/<goal>.rc        the kernel's answer for the frame's statement (`<exit code> <seconds>`)
  tag/acc.tsv, .rc       tag_goals.py's (goal, label, position, instruction): a variant field past
                         the tag the kernel put under its tag test; such a field counts as a
                         located field judged in full, any other stays `layout only`
  static/acc.tsv, .rc    static_goals.py's (goal, label, position, instruction): an access at a
                         constant address the kernel put below the heap

A file that is missing counts nothing and is named in the output.

ONE VOCABULARY for every check, per load and store:

  proposed       the proposer (a script, or the witness) put a statement about it to the kernel
  accepted       the kernel checked that statement
  not accepted   the kernel was asked and did not accept it (the statement is false, or the one
                 fixed proof script did not find its proof: this count does not say which)
  out of time    the kernel's time for it ran out (exit code 124), or it was not reached (97, 98)
  not proposed   everything else: outside what the check reaches

The two columns:

  the parts' column      functions with no ownership record of their own (the runtime's routines,
                         the release routines, the signed helpers, everything else unrecorded):
                         counted by BODY (the shipped body is one the kernel decodes to a proven
                         routine), with what the per-access checks judge there listed beside it
  the recorded column    functions the witness has an ownership record for: counted ACCESS BY
                         ACCESS (windows, fresh blocks, loops, located fields, constant
                         addresses, paths)

Kept apart from both, and never in a column's total:

  paths, carried         a path statement the kernel accepted about a length word as an EARLIER
                         memory had it, counted for the access by path_verdicts.py (a script)
                         under the heap model; the kernel did not check that step
  fields, layout only    a variant field past the tag that lies in its case's layout, with no
                         accepted statement that its tag test stands before it
"""
import collections
import glob
import os
import sys

OUT_OF_TIME = ("124", "97", "98")
VAR = "fields, layout only"
CARRIED = "paths, carried"


def pct(n, d):
    return f"{100.0 * n / d:.1f}%" if d else "-"


def rows(path, missing):
    if not os.path.exists(path):
        missing.append(path)
        return []
    return [l.rstrip("\n").split("\t") for l in open(path, encoding="utf-8")]


def quantiles(xs):
    xs = sorted(xs)
    if not xs:
        return "-"

    def q(p):
        return xs[min(len(xs) - 1, int(p * len(xs)))]

    return (f"least {xs[0]:.1f}%, a tenth of the programs under {q(0.10):.1f}%, a quarter under {q(0.25):.1f}%, "
            f"half under {q(0.50):.1f}%, three quarters under {q(0.75):.1f}%, most {xs[-1]:.1f}%")


def main():
    d = sys.argv[1]
    only = sys.argv[sys.argv.index("--only") + 1] if "--only" in sys.argv else None
    other = sys.argv[sys.argv.index("--except") + 1] if "--except" in sys.argv else None

    def mine(label):
        """Is this module in the group being counted (labels with, or without, a prefix)?"""
        return (only is None or label.startswith(only)) and (other is None or not label.startswith(other))

    missing = []
    cls, kind, fidx, body = {}, {}, {}, {}    # (label, k, j) -> class / load|store / body ; (label, f) -> k
    labels = []
    for p in sorted(glob.glob(f"{d}/acc/*.tsv")):
        label = os.path.basename(p)[:-4]
        if not mine(label):
            continue
        labels.append(label)
        for line in open(p, encoding="utf-8"):
            t = line.split()
            if len(t) not in (5, 6) or t[0] == "UNREAD":
                continue
            k, f, j = int(t[0]), int(t[1]), int(t[2])
            cls[(label, k, j)] = t[4]
            kind[(label, k, j)] = t[3]
            fidx[(label, f)] = k
            body[(label, k, j)] = t[5] if len(t) == 6 else f"{label}/{k}"
    total = len(cls)
    if not labels:
        print("== yardstick: no module in this group")
        return
    print(f"== yardstick: {len(labels)} module(s), {total} loads and stores "
          f"(load {sum(1 for v in kind.values() if v == 'load')}, store {sum(1 for v in kind.values() if v == 'store')})")

    status = collections.defaultdict(dict)    # rule -> access -> accepted | not accepted | out of time
    stray = collections.Counter()             # rule -> verdicts that name no listed load or store

    def put(rule, key, st):
        if not mine(key[0]):
            return
        if key not in cls:
            stray[rule] += 1
            return
        old = status[rule].get(key)
        # two statements about one access: accepted only if neither failed
        rank = {"accepted": 0, "out of time": 1, "not accepted": 2}
        if old is None or rank[st] > rank[old]:
            status[rule][key] = st

    def judged(rule):
        return {k for k, st in status[rule].items() if st == "accepted"}

    proven_ok = {r[0] for r in rows(f"{d}/gates/routines.tsv", missing) if len(r) > 2 and r[2] == "ok"}
    proven = {key for key, c in cls.items() if c.startswith("proven:") and key[0] in proven_ok}
    for r in rows(f"{d}/gates/windows.tsv", missing):
        if len(r) > 4 and r[1].isdigit() and r[2].isdigit():
            put("windows", (r[0], int(r[1]), int(r[2])), "accepted" if r[4] == "ok" else "not accepted")
    for r in rows(f"{d}/gates/fresh.tsv", missing):
        if len(r) > 3 and r[1].isdigit() and r[2].isdigit():
            put("fresh blocks", (r[0], int(r[1]), int(r[2])), "accepted" if r[3] == "ok" else "not accepted")
    for r in rows(f"{d}/gates/loops.tsv", missing):
        if len(r) > 3 and r[3].isdigit() and r[1].isdigit() and r[2].isdigit():
            put("loops", (r[0], int(r[1]), int(r[2])), "accepted" if int(r[3]) > 4 else "not accepted")

    bulk = collections.Counter()
    per = collections.defaultdict(list)
    for r in rows(f"{d}/ranges.tsv", missing):
        if len(r) < 7:
            continue
        label, f, j, k_, verdict = r[0], int(r[1]), int(r[2]), r[3], r[6]
        if not mine(label):
            continue
        basis = r[9] if len(r) > 9 else "direct"
        if k_ in ("copy", "fill"):
            bulk[(k_, verdict if verdict != "proved" else f"proved, {basis}")] += 1
            continue
        per[(label, fidx.get((label, f), -1), j)].append((verdict, basis))
    for key, vs in per.items():
        verdicts = {v for v, _ in vs}
        if verdicts <= {"header", "no guess"}:
            continue                                   # not proposed
        if verdicts == {"proved"}:
            if all(b == "direct" for _, b in vs):
                put("paths", key, "accepted")
            else:
                put(CARRIED, key, "accepted")
        elif "out of time" in verdicts:
            put("paths", key, "out of time")
        else:
            put("paths", key, "not accepted")          # not proved, or proved and not carried

    def answers(sub):
        """(goal, label, position, instruction, rest...) of <dir>/<sub>/acc.tsv with the kernel's
        answer for the goal's statement."""
        ans, out = {}, []
        for r in rows(f"{d}/{sub}/acc.tsv", missing):
            if len(r) < 4:
                continue
            goal = r[0]
            if goal not in ans:
                try:
                    rc = open(f"{d}/{sub}/{goal}.rc", encoding="utf-8").read().split()[0]
                except (OSError, IndexError):
                    rc = "98"
                ans[goal] = "accepted" if rc == "0" else "out of time" if rc in OUT_OF_TIME else "not accepted"
            out.append(((r[1], int(r[2]), int(r[3])), ans[goal], r[4:]))
        return out

    variant = set()
    for key, st, more in answers("field"):
        put("fields", key, st)
        if more and more[0] == "v":
            variant.add(key)
    for key, st, _ in answers("tag"):
        put("tag tests", key, st)
    for key, st, _ in answers("static"):
        put("constant addresses", key, st)
    # a variant field past the tag is judged in full only with BOTH statements accepted: its
    # layout by the field rule, its case by the tag rule
    tagged = judged("tag tests")
    layout_only = (judged("fields") & variant) - tagged
    for key in layout_only:
        status["fields"][key] = "layout only"
    under = judged("fields") & variant

    for p in missing:
        print(f"   MISSING, counted as nothing: {os.path.relpath(p, d)}")
    for rule, n in sorted(stray.items()):
        print(f"   {rule}: {n} verdict(s) name an instruction that is no listed load or store (not counted)")

    access_rules = ["windows", "fresh blocks", "loops", "fields", "constant addresses", "paths"]
    J = {r: judged(r) for r in access_rules}
    by_access = set().union(*J.values())
    carried = judged(CARRIED) - by_access
    parts = {k for k, c in cls.items() if not c.startswith("recorded")}
    recorded = set(cls) - parts

    print("\n== every check in one vocabulary (loads and stores; a check's `not proposed` is the rest of the corpus)")
    print(f"   {'check':<22} {'proposed':>9} {'accepted':>9} {'not accepted':>13} {'out of time':>12}")
    for r in access_rules + ["tag tests"]:
        c = collections.Counter(status[r].values())
        extra = f"   (+ {c['layout only']} accepted for the layout only)" if c["layout only"] else ""
        print(f"   {r:<22} {len(status[r]):>9} {c['accepted']:>9} {c['not accepted']:>13} {c['out of time']:>12}{extra}")
    c = collections.Counter(status[CARRIED].values())
    print(f"   {CARRIED:<22} {len(status[CARRIED]):>9} {c['accepted']:>9}   (the kernel accepted the statement; a script "
          f"carried it to the access: kept out of every total below)")
    if bulk:
        print("   memory.copy and memory.fill are not loads or stores and are in no count here; the path rule's "
              "ranges for them: " + ", ".join(f"{k} {v}: {n}" for (k, v), n in sorted(bulk.items())))

    def table(title, col, body_rule):
        n = len(col)
        print(f"\n== {title}: {n} loads and stores ({pct(n, total)} of the corpus)")
        sub = collections.Counter(cls[k].split(":")[0] if not cls[k].startswith("proven:") else cls[k] for k in col)
        print("   by kind of function: " + ", ".join(f"{c} {m}" for c, m in sub.most_common()))
        if body_rule:
            b = proven & col
            print(f"   in a body the kernel decodes to a proven routine   {len(b):>8}  {pct(len(b), n)} of the column, {pct(len(b), total)} of the corpus")
        for r in access_rules:
            x = J[r] & col
            print(f"   {r:<50} {len(x):>8}  {pct(len(x), n)}")
        x = under & col
        print(f"   (of the fields: a variant field under its tag test {len(x):>8}  {pct(len(x), n)})")
        u = by_access & col
        print(f"   ANY access-by-access check (each access once)      {len(u):>8}  {pct(len(u), n)}")
        if body_rule:
            a = (proven | by_access) & col
            print(f"   A PROVEN BODY, OR AN ACCESS-BY-ACCESS CHECK        {len(a):>8}  {pct(len(a), n)}")
        x = (carried & col) - (proven if body_rule else set())
        print(f"   beside the total: {CARRIED:<32} {len(x):>8}  {pct(len(x), n)}")
        x = (layout_only & col) - by_access - (proven if body_rule else set())
        print(f"   beside the total: {VAR:<32} {len(x):>8}  {pct(len(x), n)}")

    table("the parts' column (functions with no ownership record)", parts, True)
    table("the recorded column (functions with an ownership record)", recorded, False)

    acc_all = proven | by_access
    print(f"\n== both columns: {len(acc_all)} of {total} ({pct(len(acc_all), total)})")
    gates = J["windows"] | J["fresh blocks"] | J["loops"]
    print(f"   develop's three access checks together                {len(gates):>8}  {pct(len(gates), total)}")
    print(f"   with the proven bodies                                {len(gates | proven):>8}  {pct(len(gates | proven), total)}")
    print(f"   the path rule alone                                   {len(J['paths']):>8}  {pct(len(J['paths']), total)}")
    print(f"   the three checks and the path rule together           {len(gates | J['paths']):>8}  {pct(len(gates | J['paths']), total)}")
    print(f"   the field rule alone                                  {len(J['fields']):>8}  {pct(len(J['fields']), total)}")
    print(f"   the static-area rule alone                            {len(J['constant addresses']):>8}  {pct(len(J['constant addresses']), total)}")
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
    sets = dict(J)
    sets["proven body"] = proven
    for i, a in enumerate(names):
        for b in names[i + 1:]:
            m = len(sets[a] & sets[b])
            if m:
                print(f"      {a} and {b}: {m}")
    only = collections.Counter()
    for r in access_rules:
        others = set().union(*(J[o] for o in access_rules if o != r))
        only[r] = len(J[r] - others)
    print("   judged by one access-by-access check and no other: " + ", ".join(f"{r} {n}" for r, n in only.items()))

    # ── the same count with every body once ──
    # The corpus ships the same runtime bodies in most modules, so a count per load and store
    # counts a body as often as it ships. Here an access is (body, instruction): once.
    where = collections.defaultdict(list)
    for k in cls:
        where[(body[k], k[2])].append(k)
    nbodies = len({b for b, _ in where})
    seen = collections.defaultdict(set)
    for k in cls:
        seen[body[k]].add(k[0])
    most = max((len(v) for v in seen.values()), default=0)
    print(f"\n== every body once: {nbodies} distinct function bodies hold {len(where)} distinct loads and stores "
          f"(the {total} above are these as often as they ship; the most shipped body is in {most} module(s))")

    def once(title, col, with_proven):
        ok = (proven | by_access) if with_proven else by_access
        keys = [bk for bk, ks in where.items() if ks[0] in col]
        every = sum(1 for bk in keys if all(k in ok for k in where[bk]))
        some = sum(1 for bk in keys if any(k in ok for k in where[bk])) - every
        print(f"   {title:<28} {len(keys):>8} distinct; judged wherever the body ships {every:>8} ({pct(every, len(keys))}); "
              f"judged in some modules and not in others {some}")

    once("the parts' column", parts, True)
    once("the recorded column", recorded, False)
    once("both columns", set(cls), True)

    # ── program by program ──
    per_all, per_rec = collections.Counter(), collections.Counter()
    hit_all, hit_rec = collections.Counter(), collections.Counter()
    for k in cls:
        per_all[k[0]] += 1
        if k in recorded:
            per_rec[k[0]] += 1
    for k in acc_all:
        hit_all[k[0]] += 1
    for k in by_access & recorded:
        hit_rec[k[0]] += 1
    print("\n== program by program (the share of a program's loads and stores that is judged)")
    print("   both columns:        " + quantiles([100.0 * hit_all[l] / per_all[l] for l in labels if per_all[l]]))
    have = [l for l in labels if per_rec[l]]
    print(f"   the recorded column: " + quantiles([100.0 * hit_rec[l] / per_rec[l] for l in have])
          + f"   ({len(have)} program(s) have a recorded function with a load or store)")


if __name__ == "__main__":
    main()
