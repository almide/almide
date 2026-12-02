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
  header/acc.tsv, .rc    header_goals.py's (goal, label, position, instruction, base): an access
                         to one of a block's three header words, through the address a local
                         holds or an allocation returned (position only)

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
                         ACCESS

TWO KINDS of access-by-access check, shown apart and never added together without saying so:

  placed          a statement with arithmetic or a test in it: the range lies in a block's
                  payload (windows, fresh blocks, loops, paths) or below the heap (constant
                  addresses)
  position only   the access sits at a fixed place of a block that a named place holds: a
                  located field (fields), a header word (header words). That the place holds a
                  live block of that shape is the premise, and is not shown

Kept apart from both, and never in a column's total:

  paths, carried         a path statement the kernel accepted about a length word as an EARLIER
                         memory had it, counted for the access by path_verdicts.py (a script)
                         under the heap model; the kernel did not check that step
  fields, layout only    a variant field past the tag that lies in its case's layout, with no
                         accepted statement that its tag test stands before it

And, in their own table after the five tiers (every table before it is printed without them):

  constant addresses, through calls
                         an access at a constant address below the heap's start that only a path
                         passing a call of another function shows, asked of the function's tree
                         (proofs/GuardStaticTree.v) -- <dir>/statictree
  header words, a parameter's copy
                         a header word addressed by what a never-assigned PARAMETER held when the
                         run started, through a copy only such a path shows
                         (proofs/GuardHeaderTree.v) -- <dir>/headerstart
  header words, a block kept across calls
                         a header word addressed by what a call of the allocator returned
                         earlier in the run, kept in a local across a call of another function
                         (proofs/GuardHeaderFreshTree.v) -- <dir>/headerfresh
  paths, through calls   a load or a store whose range lies in a block the path allocated, the
                         path read off the function's tree through a call of another function
                         (proofs/GuardThrough.v) -- <dir>/through

Last, a DRAFTING list that nothing judged (<dir>/reach, reach_list.py): for the accepted header
words through a local the function assigns that no tier 1 to 3 holds, where the assignments that
reach the access lead.
"""
import collections
import glob
import os
import sys

OUT_OF_TIME = ("124", "97", "98")
VAR = "fields, layout only"
CARRIED = "paths, carried"
TREE_STATIC = "constant addresses, through calls"
TREE_HEADER = "header words, a parameter's copy"
TREE_FRESH = "header words, a block kept across calls"
TREE_PATH = "paths, through calls"
TREE_PROV = "loads and stores, by where the address came from"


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


def string_keyed(part_roles, part_fns):
    """Of the insert routine's and the put's functions the kernel answered `true` for, those whose listed
    comparison -- a function number, turned into a position by the function's own number and position -- is a
    position the kernel answered `true` for as the strings' order. Returns the (label, position) set and, per
    routine, how many functions had a comparison listed and how many of those are so."""
    strung, n_listed, n_str = set(), collections.Counter(), collections.Counter()
    for (r_, label, k), (f, listed) in part_roles.items():
        if r_ not in ("ins", "mset") or (label, k) not in part_fns[r_]:
            continue
        for part in listed.split(","):
            role, _sep, num = part.partition("=")
            if role != "cmp" or not num.isdigit():
                continue
            n_listed[r_] += 1
            if (label, int(num) - (f - k)) in part_fns["cmp"]:
                n_str[r_] += 1
                strung.add((label, k))
    return strung, n_listed, n_str


def kernel_strung(d, group):
    """{routine: {(label, position)}} from <dir>/part/bodies-insstr.tsv and bodies-msetstr.tsv (part_verdicts.py:
    the functions the kernel's own list answered `true` for), or None when the run did not ask those lists."""
    out = {}
    for routine, name in (("ins", "insstr"), ("mset", "msetstr")):
        path = f"{d}/part/bodies-{name}.tsv"
        if not os.path.exists(path):
            return None
        got = set()
        for line in open(path, encoding="utf-8"):
            t = line.rstrip("\n").split("\t")
            if len(t) >= 4 and t[3].isdigit() and t[0] in group:
                got.add((t[0], int(t[3])))
        out[routine] = got
    return out


def kernel_heaped(d, group):
    """{routine: {(label, position)}} from <dir>/part/bodies-<routine>heap.tsv (part_verdicts.py: the functions
    the kernel's heap lists answered `true` for), or None when the run did not ask those lists."""
    out = {}
    for routine in ("concat", "push8", "resv", "mnew", "mset"):
        path = f"{d}/part/bodies-{routine}heap.tsv"
        if not os.path.exists(path):
            return None
        got = set()
        for line in open(path, encoding="utf-8"):
            t = line.rstrip("\n").split("\t")
            if len(t) >= 4 and t[3].isdigit() and t[0] in group:
                got.add((t[0], int(t[3])))
        out[routine] = got
    return out


def main():
    d = sys.argv[1]
    only = sys.argv[sys.argv.index("--only") + 1] if "--only" in sys.argv else None
    other = sys.argv[sys.argv.index("--except") + 1] if "--except" in sys.argv else None

    def mine(label):
        """Is this module in the group being counted (labels with, or without, a prefix)?"""
        return (only is None or label.startswith(only)) and (other is None or not label.startswith(other))

    missing = []
    cls, kind, fidx, body = {}, {}, {}, {}    # (label, k, j) -> class / load|store / body ; (label, f) -> k
    assigns = {}                              # (label, k) -> the locals the function assigns
    labels = []
    for p in sorted(glob.glob(f"{d}/acc/*.tsv")):
        label = os.path.basename(p)[:-4]
        if not mine(label):
            continue
        labels.append(label)
        for line in open(p, encoding="utf-8"):
            t = line.split()
            if len(t) == 3 and t[0] == "ASSIGNS":
                assigns[(label, int(t[1]))] = set() if t[2] == "-" else {int(x) for x in t[2].split(",")}
                continue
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
        per[(label, fidx.get((label, f), -1), j)].append((verdict, basis, r[7] if len(r) > 7 else ""))
    own_block = set()      # paths: every statement that counted is about a block the path allocated
    for key, vs in per.items():
        verdicts = {v for v, _, _ in vs}
        if verdicts <= {"header", "no guess"}:
            continue                                   # not proposed
        if verdicts == {"proved"}:
            if all(b == "direct" for _, b, _ in vs):
                put("paths", key, "accepted")
                if all(g.startswith("F") for _, _, g in vs):
                    own_block.add(key)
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
    # A header word, by what its address is: what an allocation of the path returned (`F`),
    # or what a local holds -- one the function never assigns (it is what the function was
    # entered with), or one it assigns (a block it loaded or was returned, or a position it
    # moves: the rule does not tell these apart).
    header_base = {}
    for key, st, more in answers("header"):
        put("header words", key, st)
        if len(more) > 1 and more[1].isdigit():
            if more[0] == "F":
                b = "alloc"
            elif (key[0], key[1]) in assigns and int(more[1]) not in assigns[(key[0], key[1])]:
                b = "fixed"
            else:
                b = "assigned"
            rank = {"alloc": 0, "fixed": 1, "assigned": 2}
            if key not in header_base or rank[b] > rank[header_base[key]]:
                header_base[key] = b
    # Two rules asked of the function's TREE, a call on the path or not. They are in NO table
    # above the one that names them (`TREE_STATIC`, `TREE_HEADER` are not access rules there):
    # every count printed before it is what it was without them.
    for key, st, _ in answers("statictree"):
        put(TREE_STATIC, key, st)
    for key, st, more in answers("headerstart"):
        # the cutter's reading of the signature: only a PARAMETER's start value places anything
        if len(more) > 1 and more[1] == "P":
            put(TREE_HEADER, key, st)
    for key, st, _ in answers("headerfresh"):
        put(TREE_FRESH, key, st)
    for key, st, _ in answers("through"):
        put(TREE_PATH, key, st)
    # the fifth: one statement per module (prov_verdicts.py lists the accesses the accepted
    # statements name, with the kind of source)
    prov_kind, prov_calls, prov_low = {}, {}, set()
    for key, st, more in answers("prov"):
        put(TREE_PROV, key, st)
        if more:
            prov_kind[key] = more[0]
        if len(more) > 1:
            prov_calls[key] = more[1]
        if len(more) > 2 and more[2] == "l":
            prov_low.add(key)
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


    # TWO KINDS of access-by-access check, never added together without saying so:
    #   PLACED         a statement with arithmetic or a test in it: the range lies in a block's
    #                  payload (windows, fresh blocks, loops, paths) or below the heap (constant
    #                  addresses)
    #   POSITION ONLY  the access sits at a fixed place of a block that a named place holds: a
    #                  located field (fields), a header word (header words). That the place
    #                  holds a live block of that shape is the premise, and is not shown
    PLACED = ["windows", "fresh blocks", "loops", "constant addresses", "paths"]
    POSITION = ["fields", "header words"]
    access_rules = PLACED + POSITION
    J = {r: judged(r) for r in access_rules}
    placed = set().union(*(J[r] for r in PLACED))
    position = set().union(*(J[r] for r in POSITION))
    by_access = placed | position
    gates = J["windows"] | J["fresh blocks"] | J["loops"]
    carried = judged(CARRIED) - by_access
    parts = {k for k, c in cls.items() if not c.startswith("recorded")}
    recorded = set(cls) - parts

    print("\n== every check in one vocabulary (loads and stores; a check's `not proposed` is the rest of the corpus)")
    print(f"   {'check':<22} {'proposed':>9} {'accepted':>9} {'not accepted':>13} {'out of time':>12}")
    for r in access_rules + ["tag tests"]:
        c = collections.Counter(status[r].values())
        extra = f"   (+ {c['layout only']} accepted for the layout only)" if c["layout only"] else ""
        kind_ = "placed" if r in PLACED else "position only" if r in POSITION else "a test"
        print(f"   {r:<22} {len(status[r]):>9} {c['accepted']:>9} {c['not accepted']:>13} {c['out of time']:>12}   [{kind_}]{extra}")
    c = collections.Counter(status[CARRIED].values())
    print(f"   {CARRIED:<22} {len(status[CARRIED]):>9} {c['accepted']:>9}   (the kernel accepted the statement; a script "
          f"carried it to the access: kept out of every total below)")
    if bulk:
        print("   memory.copy and memory.fill are not loads or stores and are in no count here; the path rule's "
              "ranges for them: " + ", ".join(f"{k} {v}: {n}" for (k, v), n in sorted(bulk.items())))

    def table(title, col, body_rule):
        n = len(col)
        base = proven if body_rule else set()
        print(f"\n== {title}: {n} loads and stores ({pct(n, total)} of the corpus)")
        sub = collections.Counter(cls[k].split(":")[0] if not cls[k].startswith("proven:") else cls[k] for k in col)
        print("   by kind of function: " + ", ".join(f"{c} {m}" for c, m in sub.most_common()))

        def line(text, s):
            print(f"   {text:<62} {len(s & col):>8}  {pct(len(s & col), n)}")

        if body_rule:
            line("in a body the kernel decodes to a proven routine", proven)
        line("BEFORE: develop's three access checks (each access once)" + (" and the proven bodies" if body_rule else ""),
             gates | base)
        for r in PLACED:
            line("placed: " + r, J[r])
        line("PLACED, any of the five (each access once)" + (", or a proven body" if body_rule else ""), placed | base)
        for r in POSITION:
            line("position only: " + r, J[r])
        line("   (of the fields: a variant field under its tag test)", under)
        line("POSITION ONLY and not placed" + (" nor in a proven body" if body_rule else ""), position - placed - base)
        line("PLACED OR POSITION ONLY" + (", or a proven body" if body_rule else ""), by_access | base)
        line("beside every total: " + CARRIED, carried - base)
        line("beside every total: " + VAR, layout_only - by_access - base)

    table("the parts' column (functions with no ownership record)", parts, True)
    table("the recorded column (functions with an ownership record)", recorded, False)

    acc_placed = proven | placed
    acc_all = proven | by_access
    print(f"\n== both columns: {total} loads and stores")
    print(f"   BEFORE: develop's three access checks and the proven bodies   {len(gates | proven):>8}  {pct(len(gates | proven), total)}")
    print(f"   a proven body, or PLACED                                      {len(acc_placed):>8}  {pct(len(acc_placed), total)}")
    print(f"   a proven body, or PLACED, or POSITION ONLY                    {len(acc_all):>8}  {pct(len(acc_all), total)}")
    print(f"   develop's three access checks together                        {len(gates):>8}  {pct(len(gates), total)}")
    for r in access_rules:
        print(f"   {r + ' alone':<61} {len(J[r]):>8}  {pct(len(J[r]), total)}")
    whole = collections.Counter()
    for k in cls:
        whole[(k[0], k[1])] += 1
    for name, ok in (("a proven body or placed", acc_placed), ("a proven body, placed or position only", acc_all)):
        hit = collections.Counter()
        for k in ok:
            hit[(k[0], k[1])] += 1
        full = {f for f, n in whole.items() if hit[f] == n}
        in_full = sum(whole[f] for f in full)
        print(f"   functions whose EVERY load and store is judged ({name}): {len(full)} of {len(whole)} with one; "
              f"they hold {in_full} of the {total} ({pct(in_full, total)})")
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

    # ── five tiers, each load and store once, in the first tier it reaches ──
    # What KIND of statement stands behind an accepted access differs from check to check:
    #   1  the function's body is one the kernel decodes to a proven routine
    #   2  a rule whose statement about EVERY RUN of the function is a theorem
    #      (proofs/GuardPathAdequate.v, GuardRulesAdequate.v), with no premise about the heap:
    #      the range lies in a block the path itself allocated (paths), below the heap's start
    #      (constant addresses), or is a header word of what an allocation of the path returned
    #   3  such a rule, under a premise about the heap that is not shown: the range lies inside
    #      the length a block's header holds (paths; the local holds a live block whose length
    #      word is its size), it is a header word of what a local the function NEVER ASSIGNS
    #      holds (that local holds a block), or it stands under its tag test (tag tests)
    #   4  a statement on the window's machine or about the body's bytes only, with no theorem
    #      about a run: develop's three checks (windows, fresh blocks, loops), a located field,
    #      a header word through a local the function assigns, a path statement a script carried
    #   5  none
    # Tiers 2 and 3 count what the rule ACCEPTED. The theorem about a run asks one thing more of
    # an access (the kernel reads the same path off the function's tree: `same_reading`), which
    # this run does not ask; the adequacy probe asks it, access by access, over the same corpus.
    hb_alloc = {k for k in J["header words"] if header_base.get(k) == "alloc"}
    hb_fixed = {k for k in J["header words"] if header_base.get(k) == "fixed"}
    hb_other = J["header words"] - hb_alloc - hb_fixed
    t2 = (own_block & J["paths"]) | J["constant addresses"] | hb_alloc
    t3 = (J["paths"] - own_block) | hb_fixed | (judged("tag tests") & J["fields"])
    t4 = gates | J["fields"] | hb_other | carried
    tiers = [("1  a proven body", proven),
             ("2  a theorem about every run, no premise about the heap", t2),
             ("3  a theorem about every run, under a premise about the heap", t3),
             ("4  the window's machine or the body's bytes only", t4)]
    print("\n== five tiers (each load and store once, in the first tier it reaches)")
    print(f"   {'':<62} {'both':>8} {'':>7} {'parts':>8} {'':>7} {'recorded':>8}")
    seen_t = set()
    for name, s in tiers:
        s = s - seen_t
        seen_t |= s
        print(f"   {name:<62} {len(s):>8} {pct(len(s), total):>7} {len(s & parts):>8} {pct(len(s & parts), len(parts)):>7} "
              f"{len(s & recorded):>8} {pct(len(s & recorded), len(recorded)):>7}")
    rest = set(cls) - seen_t
    print(f"   {'5  none':<62} {len(rest):>8} {pct(len(rest), total):>7} {len(rest & parts):>8} {pct(len(rest & parts), len(parts)):>7} "
          f"{len(rest & recorded):>8} {pct(len(rest & recorded), len(recorded)):>7}")
    print(f"   tier 2 holds: paths about a block the path allocated {len((own_block & J['paths']) - proven)}, constant addresses "
          f"{len(J['constant addresses'] - proven)}, header words of what an allocation returned {len(hb_alloc - proven)} "
          "(an access may be in more than one)")
    print(f"   tier 3 holds: paths about a length word {len((J['paths'] - own_block) - proven - t2)}, header words of what a "
          f"never-assigned local holds {len(hb_fixed - proven - t2)}, fields under their tag test "
          f"{len((judged('tag tests') & J['fields']) - proven - t2)} (an access may be in more than one)")
    print(f"   header words through a local the function assigns (tier 4 at most): {len(hb_other)}")

    # ── whole functions, by the same tiers ──
    # A function whose EVERY load and store is in tiers 1 to 3 (a proven body, or a rule with a
    # theorem about every run, with or without the premise about the heap). Nothing is added to
    # what is counted above: the same accesses, grouped by the function they stand in. The four
    # proven routines are tier 1 and are shown apart, so that what the access-by-access rules
    # add to them can be read off.
    proven_fns = {(k[0], k[1]) for k in proven}
    col_of = {}
    for k in cls:
        col_of[(k[0], k[1])] = "parts" if k in parts else "recorded"

    def whole_functions(t123):
        hit123 = collections.Counter()
        for k in t123:
            hit123[(k[0], k[1])] += 1
        full123 = {f for f, n in whole.items() if hit123[f] == n}
        print("   whole functions: every load and store of the function in tiers 1 to 3")
        for col, size in (("parts", len(parts)), ("recorded", len(recorded))):
            fs = {f for f in full123 if col_of.get(f) == col}
            four = fs & proven_fns
            rest_f = fs - proven_fns
            n_all = sum(1 for f in whole if col_of.get(f) == col)
            print(f"      {col:<9} {len(fs):>6} of {n_all} function(s) with a load or a store; they hold "
                  f"{sum(whole[f] for f in fs)} of the column's {size} ({pct(sum(whole[f] for f in fs), size)}; "
                  f"of all {total}: {pct(sum(whole[f] for f in fs), total)}): a proven routine's body "
                  f"{len(four)} function(s) / {sum(whole[f] for f in four)} access(es), other functions "
                  f"{len(rest_f)} / {sum(whole[f] for f in rest_f)}")

    whole_functions(proven | t2 | t3)

    # ── the same tiers WITH the two rules asked of the function's tree ──
    # (a) an access at a constant address below the heap's start that only a path passing a call
    #     shows (proofs/GuardStaticTree.v, `static_tree_adequate`: every run of the tree) -- tier 2;
    # (b) a header word of what a never-assigned PARAMETER held when the run started, reached
    #     through a copy that only a path passing a call shows (proofs/GuardHeaderTree.v,
    #     `header_start_adequate`: every run of the tree) -- tier 3, under the premise the
    #     header rule's never-assigned local has: the parameter holds a block.
    # The table above is NOT changed by them; this one is the same count with them in.
    # (c) a header word of what a call of the allocator returned EARLIER IN THE RUN, kept in a
    #     local across a call of another function (proofs/GuardHeaderFreshTree.v,
    #     `header_fresh_tree_adequate`: every run of the tree) -- tier 2, as the header rule's
    #     "what an allocation of the path returned" is.
    # (d) a load or a store whose range lies in a block the path allocated, the path read off
    #     the tree THROUGH a call of another function (proofs/GuardThrough.v, `adequate_tree`:
    #     every run of the tree; the path rule's own statement, `WFresh`) -- tier 2, as a path
    #     about a block the path allocated is.
    if status[TREE_STATIC] or status[TREE_HEADER] or status[TREE_FRESH] or status[TREE_PATH] or status[TREE_PROV]:
        ts, th, tf, tp = judged(TREE_STATIC), judged(TREE_HEADER), judged(TREE_FRESH), judged(TREE_PATH)
        print("\n== the four rules asked of the function's tree (in no table above)")
        print("   NOT TIED TO THE MODULE IN THE STATEMENT: the tree is the one the kernel reads from the type, import and "
              "function sections and the body THE CUTTER PRINTED (as every statement of this run is about bytes the "
              "cutter printed); the heap's start and `the local is a parameter` are the cutter's reading too")
        print(f"   {'check':<40} {'proposed':>9} {'accepted':>9} {'not accepted':>13} {'out of time':>12}")
        for r in (TREE_STATIC, TREE_HEADER, TREE_FRESH, TREE_PATH):
            c = collections.Counter(status[r].values())
            print(f"   {r:<40} {len(status[r]):>9} {c['accepted']:>9} {c['not accepted']:>13} {c['out of time']:>12}")
        base123 = proven | t2 | t3
        print(f"   accepted and in no tier 1 to 3 above: constant addresses through calls {len(ts - base123)} "
              f"(parts {len((ts - base123) & parts)}, recorded {len((ts - base123) & recorded)}); a parameter's copy "
              f"{len(th - base123)} (parts {len((th - base123) & parts)}, recorded {len((th - base123) & recorded)}); "
              f"a block kept across calls {len(tf - base123)} (parts {len((tf - base123) & parts)}, "
              f"recorded {len((tf - base123) & recorded)})")
        print(f"   paths through calls, accepted and in no tier 1 to 3 above: {len(tp - base123)} "
              f"(parts {len((tp - base123) & parts)}, recorded {len((tp - base123) & recorded)})")
        moved = ((tf | tp) & t3) - proven - t2
        print(f"   accepted by (c) or (d), that tier 3 above held and tier 2 did not: {len(moved)} "
              f"(parts {len(moved & parts)}, recorded {len(moved & recorded)}; they move from tier 3 to tier 2 below)")
        t2b, t3b = t2 | ts | tf | tp, t3 | th
        print("   five tiers with them (each load and store once, in the first tier it reaches)")
        print(f"   {'':<62} {'both':>8} {'':>7} {'parts':>8} {'':>7} {'recorded':>8}")
        seen_b = set()
        for name, s in [("1  a proven body", proven),
                        ("2  a theorem about every run, no premise about the heap", t2b),
                        ("3  a theorem about every run, under a premise about the heap", t3b),
                        ("4  the window's machine or the body's bytes only", t4)]:
            s = s - seen_b
            seen_b |= s
            print(f"   {name:<62} {len(s):>8} {pct(len(s), total):>7} {len(s & parts):>8} {pct(len(s & parts), len(parts)):>7} "
                  f"{len(s & recorded):>8} {pct(len(s & recorded), len(recorded)):>7}")
        rest_b = set(cls) - seen_b
        print(f"   {'5  none':<62} {len(rest_b):>8} {pct(len(rest_b), total):>7} {len(rest_b & parts):>8} "
              f"{pct(len(rest_b & parts), len(parts)):>7} {len(rest_b & recorded):>8} {pct(len(rest_b & recorded), len(recorded)):>7}")
        # Tier 2's name is the fixed yardstick's. Two of the rules added to it here pass calls with
        # a block in hand: they say where the address came from and that it was allocated on the
        # way, NOT that a call on the way left the block allocated. Named, so that the row is not
        # read as "a block that is still the function's own".
        kept = (tf | tp) - proven - t2 - ts
        print(f"   OF TIER 2 IN THIS TABLE, {len(kept)} (parts {len(kept & parts)}, recorded {len(kept & recorded)}) are held only by "
              f"the two rules that pass a call with a block in hand (paths through calls; a block kept across calls): "
              f"what the calls on the way did to the block is not followed, so \"no premise about the heap\" is too "
              f"much of a name for them")
        whole_functions(proven | t2b | t3b)

        # ── a fifth rule, in NO table above this one ──
        # proofs/GuardProv.v, `prov_frame_exec`: a header word whose address is one of several
        # sources, followed over the joins of the function's tree and through the functions it
        # calls (their summaries checked on their own trees). Its theorem is about every
        # EXECUTION THROUGH THE CALLS (GuardCalleeExec.v's `exec_r`: an account of a call this
        # development defines), not about every run of one tree under any answers: so it gets a
        # row of its own, between tier 3 and tier 4, and the tables above are what they were.
        if status[TREE_PROV]:
            tv = judged(TREE_PROV)
            c = collections.Counter(status[TREE_PROV].values())
            by = collections.Counter(prov_kind.get(k, "?") for k in tv)
            print("\n== a fifth rule asked of the function's tree AND of the functions it calls (in no table above)")
            print("   its theorem (`module_prov_upto`) is about every run of the function that has COME TO the access: "
                  "the calls it met before are answered by executions that ended (`exec_r_upto`), and NOTHING is asked "
                  "of the call the run may stand in there or of any later one (it may trap or exit); the summaries and "
                  "the accesses are the kernel's own proposals, checked by it")
            print("   TIED TO THE MODULE IN THE STATEMENT: the trees are the ones the kernel reads from the module's own "
                  "bytes (`module_tree`, proofs/GuardProvClosed.v); how many parameters a function has is read from "
                  "the module's type section by the checked statement (`params_ok`); the allocator's index and the "
                  "heap's start are shown by a lemma of the same file where the count above says so (`module_heap`)")
            print("   SAID since the form up to a state: the allocator's call came BEFORE the access and had returned "
                  "(`alloc_before`); a run that later reaches a call which does not return is a run that has come to "
                  "each access before it")
            print("   NOT SAID by it: that the block the allocator returned is still allocated when the access runs "
                  "(neither what the calls did to it nor the function's own releases are followed); anything past "
                  "the first twelve bytes of what a parameter held; that a parameter held a block")
            print("   SO: rows E and E' are rows of their own and are added to no tier; a size is a constant below "
                  "2^31, and a constant address is never a word of the free lists' table (48 to 99) nor one of the "
                  "sixteen bytes from 0 (the sentinel of the allocator's list of large blocks)")
            print(f"   loads and stores named by an accepted module statement: {len(status[TREE_PROV])}; accepted {c['accepted']}; "
                  f"not accepted {c['not accepted']}; out of time {c['out of time']}")
            print(f"   by source: the first twelve bytes past a local as it was at entry {by['P']}; past what a call of "
                  f"the allocator left before the run came there {by['F']}; past one or the other {by['M']}; within twelve and n "
                  f"bytes past what a call of the allocator with the constant n on top of its stack left {by['S']}; "
                  f"a constant, the access ending at or below the heap's start {by['C']}; such a constant or what a "
                  f"call of the allocator left {by['X']}; no source (the run never stands there) {by['N']}")
            base_b = proven | t2b | t3b
            new_v = tv - base_b
            print(f"   accepted and in no tier 1 to 3 above (the four tree rules counted): {len(new_v)} "
                  f"(parts {len(new_v & parts)}, recorded {len(new_v & recorded)})")
            byn = collections.Counter((prov_kind.get(k, "?"), "recorded" if k in recorded else "parts") for k in new_v)
            print("   of those, by source and column: "
                  + "; ".join(f"{kd} {col} {n}" for (kd, col), n in sorted(byn.items())))
            print("   five tiers with it (each load and store once, in the first row it reaches)")
            print(f"   {'':<62} {'both':>8} {'':>7} {'parts':>8} {'':>7} {'recorded':>8}")
            seen_c = set()
            # the fifth rule's accesses in two rows: where every source is a block the execution
            # allocated or a constant below the heap's start (or the run never stands there), and
            # where a source is what a parameter held at entry (which says nothing of what the
            # caller passed)
            # (an entry with NO source says the run never stands there: it is in neither row)
            tv = {k for k in tv if prov_kind.get(k) != "N"}
            tv_alloc = {k for k in tv if prov_kind.get(k) in ("F", "S", "C", "X")}
            for name, s in [("1  a proven body", proven),
                            ("2  a theorem about every run, no premise about the heap", t2b),
                            ("3  a theorem about every run, under a premise about the heap", t3b),
                            ("E  a run come to the access: its own earlier block, or static", tv_alloc),
                            ("E' a run come to the access: what a parameter held, or such", tv - tv_alloc),
                            ("4  the window's machine or the body's bytes only", t4)]:
                s = s - seen_c
                seen_c |= s
                print(f"   {name:<62} {len(s):>8} {pct(len(s), total):>7} {len(s & parts):>8} {pct(len(s & parts), len(parts)):>7} "
                      f"{len(s & recorded):>8} {pct(len(s & recorded), len(recorded)):>7}")
            rest_c = set(cls) - seen_c
            print(f"   {'5  none':<62} {len(rest_c):>8} {pct(len(rest_c), total):>7} {len(rest_c & parts):>8} "
                  f"{pct(len(rest_c & parts), len(parts)):>7} {len(rest_c & recorded):>8} {pct(len(rest_c & recorded), len(recorded)):>7}")
            for title, both in (("rows 1 to 3 and E together", base_b | tv_alloc),
                                ("rows 1 to 3, E and E' together", base_b | tv)):
                print(f"   {title}: {len(both)} of {total} ({pct(len(both), total)}); parts "
                      f"{len(both & parts)} of {len(parts)} ({pct(len(both & parts), len(parts))}); recorded "
                      f"{len(both & recorded)} of {len(recorded)} ({pct(len(both & recorded), len(recorded))})")
                whole_functions(both)

            # ── rows E and E' taken apart (for the reader of the totals; the call column is the
            # script's reading of the bodies, prov_goals.py's `call_free`) ──
            print("   rows E and E' taken apart: by column; load or store; and whether a call of anything but the "
                  "allocator can run before the access in the function's run (`no call before`: none stands before "
                  "it and it is in no loop that holds one -- the script's reading of the body, no statement's)")
            for name, s in (("E", tv_alloc - base_b), ("E'", (tv - tv_alloc) - base_b)):
                for col, cs in (("parts", parts), ("recorded", recorded)):
                    sub = s & cs
                    cnt = collections.Counter((kind.get(k, "?"), prov_calls.get(k, "?")) for k in sub)
                    print(f"      {name:<2} {col:<9} {len(sub):>7}: "
                          f"load, no call before {cnt[('load', 'n')]}; load, a call may come before {cnt[('load', 'c')]}; "
                          f"store, no call before {cnt[('store', 'n')]}; store, a call may come before {cnt[('store', 'c')]}"
                          + (f"; not read {sum(n for (_k, c), n in cnt.items() if c == '?')}"
                             if any(c == "?" for (_k, c) in cnt) else ""))
            low_new = (prov_low & tv_alloc) - base_b
            print(f"      of row E, at a constant address of 16 to 48 (between the large list's sentinel and the free lists' table): {len(low_new)} "
                  f"(parts {len(low_new & parts)}, recorded {len(low_new & recorded)})")
            # ── the recorded column in three numbers, to be read TOGETHER ──
            # (i) the fixed yardstick's tiers 2 and 3; (ii) every row with a theorem on the
            # reference run (the four tree rules, rows E and E'); (iii) the part of (ii) that
            # leans on no premise about the heap: tier 2 without what only the two rules passing
            # a call with a block in hand hold, and of row E what is at a constant address or has
            # no call before it (the last by the script's reading of the body).
            fixed23 = ((t2 | t3) - proven) & recorded
            all_e = ((base_b | tv_alloc) - proven) & recorded
            all_ee = ((base_b | tv) - proven) & recorded
            free2 = (t2b - proven - kept) & recorded
            e_new = (tv_alloc - base_b) & recorded
            e_const = {k for k in e_new if prov_kind.get(k) == "C"}
            e_nocall = {k for k in e_new if prov_calls.get(k) == "n"}
            free = free2 | e_const | e_nocall
            nrec = len(recorded)
            print("   the recorded column in three numbers (none is to be quoted without the other two):")
            print(f"      (i)   the fixed yardstick, tiers 2 and 3: {len(fixed23)} of {nrec} ({pct(len(fixed23), nrec)})")
            print(f"      (ii)  with the four tree rules and rows E and E': {len(all_ee)} ({pct(len(all_ee), nrec)}); "
                  f"without row E': {len(all_e)} ({pct(len(all_e), nrec)})")
            print(f"      (iii) of (ii), leaning on NO premise about the heap: {len(free)} ({pct(len(free), nrec)}) = tier 2 "
                  f"without the {len(kept & recorded)} held only by the two rules that pass a call with a block in hand "
                  f"{len(free2)}; of row E, at a constant address {len(e_const)}; of row E, no call before it "
                  f"{len(e_nocall)} (in both: {len(e_const & e_nocall)}). The other {len(all_ee) - len(free)} "
                  f"({pct(len(all_ee) - len(free), nrec)}) stand under one of: the block is still allocated; it has "
                  f"twelve and n bytes; the parameter held a block")
            fns_e = {(k[0], k[1]) for k in (tv - base_b)}
            fns_call = {(k[0], k[1]) for k in (tv - base_b) if prov_calls.get(k) == "c"}
            print(f"      functions holding a row-E or row-E' access: {len(fns_e)}; of those, with one a call may come "
                  f"before: {len(fns_call)} (every call may fail to return -- the allocator's too, out of memory; the "
                  f"theorem is about a run that has come to the access, so those accesses are spoken of)")

            # ── the release family (proofs/StructuralDrop.v), in NO table above ──
            # Functions the kernel read as bodies of ONE family of trees: the five statements of
            # the proven `$dec_flat`, with the block's children handed on in front of the free.
            # The module's statement shows, in the same file, that the module's own `dec` and
            # `free` are the proven ones. Counted the way tier 1 counts a proven routine: every
            # load and store of the function. A row of its own (1'), and the rows above are what
            # they were.
            fam_fns, lay_fns, rec_fns = set(), set(), set()
            # (bodies-layout.tsv: of the family's bodies, those whose tail the kernel read as a
            # LAYOUT with callees of the right type -- proofs/StructuralDropLayout.v)
            # (bodies-recorded.tsv: of those, the ones whose layout is the emitter's own record)
            for name, into in (("bodies.tsv", fam_fns), ("bodies-layout.tsv", lay_fns), ("bodies-recorded.tsv", rec_fns)):
                if os.path.exists(f"{d}/drop/{name}"):
                    group = set(labels)
                    for line in open(f"{d}/drop/{name}", encoding="utf-8"):
                        t = line.rstrip("\n").split("\t")
                        if len(t) >= 5 and t[4].isdigit() and t[1] in group:
                            into.add((t[1], int(t[4])))
            lay_fns &= fam_fns
            rec_fns &= lay_fns
            # ── two routines whose BODY is proved on the reference run (proofs/GuardPartPrint.v,
            # proofs/GuardPartCopy.v), in NO table above ──
            # The tree the kernel reads from the module for the function IS the tree the routine's
            # theorem is about (`prints_all`, `copies_all`: compared instruction by instruction), and
            # the theorem is about GuardWasmRef.v's run of that tree. Rows of their own (1p, 1c).
            part_fns = {"print": set(), "copy": set(), "concat": set(), "streq": set(), "itoa": set(),
                        "rot": set(), "say": set(), "bal": set(), "ins": set(),
                        "push8": set(), "mset": set(), "resv": set(), "cmp": set(), "hput": set(), "hget": set(), "chars": set(), "shash": set(), "mnew": set()}
            part_roles = {}     # (routine, label, position) -> (function, the callees part_goals.py listed)
            for routine in part_fns:      # (not `kind`: that is the table of load|store, read below)
                if os.path.exists(f"{d}/part/bodies-{routine}.tsv"):
                    group = set(labels)
                    for line in open(f"{d}/part/bodies-{routine}.tsv", encoding="utf-8"):
                        t = line.rstrip("\n").split("\t")
                        if len(t) >= 4 and t[3].isdigit() and t[0] in group:
                            part_fns[routine].add((t[0], int(t[3])))
                            if len(t) >= 5 and "=" in t[4] and t[1].isdigit():
                                part_roles[(routine, t[0], int(t[3]))] = (int(t[1]), t[4])
            if fam_fns or any(part_fns.values()):
                printed = {k for k in cls if (k[0], k[1]) in part_fns["print"]} - proven
                copied = {k for k in cls if (k[0], k[1]) in part_fns["copy"]} - proven - printed
                joined = {k for k in cls if (k[0], k[1]) in part_fns["concat"]} - proven - printed - copied
                compared = {k for k in cls if (k[0], k[1]) in part_fns["streq"]} - proven - printed - copied - joined
                written = {k for k in cls if (k[0], k[1]) in part_fns["itoa"]} - proven - printed - copied - joined - compared
                five = proven | printed | copied | joined | compared | written
                turned = {k for k in cls if (k[0], k[1]) in part_fns["rot"]} - five
                said = {k for k in cls if (k[0], k[1]) in part_fns["say"]} - five - turned
                balanced = {k for k in cls if (k[0], k[1]) in part_fns["bal"]} - five - turned - said
                inserted = {k for k in cls if (k[0], k[1]) in part_fns["ins"]} - five - turned - said - balanced
                pushed = {k for k in cls if (k[0], k[1]) in part_fns["push8"]} - five - turned - said - balanced - inserted
                keyed = ({k for k in cls if (k[0], k[1]) in part_fns["mset"]} - five - turned - said - balanced - inserted
                         - pushed)
                roomed = ({k for k in cls if (k[0], k[1]) in part_fns["resv"]} - five - turned - said - balanced - inserted
                          - pushed - keyed)
                ordered = ({k for k in cls if (k[0], k[1]) in part_fns["cmp"]} - five - turned - said - balanced - inserted
                           - pushed - keyed - roomed)
                placed = ({k for k in cls if (k[0], k[1]) in part_fns["hput"]} - five - turned - said - balanced - inserted
                          - pushed - keyed - roomed - ordered)
                found = ({k for k in cls if (k[0], k[1]) in part_fns["hget"]} - five - turned - said - balanced - inserted
                         - pushed - keyed - roomed - ordered - placed)
                counted = ({k for k in cls if (k[0], k[1]) in part_fns["chars"]} - five - turned - said - balanced - inserted
                           - pushed - keyed - roomed - ordered - placed - found)
                hashed = ({k for k in cls if (k[0], k[1]) in part_fns["shash"]} - five - turned - said - balanced - inserted
                          - pushed - keyed - roomed - ordered - placed - found - counted)
                made = ({k for k in cls if (k[0], k[1]) in part_fns["mnew"]} - five - turned - said - balanced - inserted
                        - pushed - keyed - roomed - ordered - placed - found - counted - hashed)
                later = (turned | said | balanced | inserted | pushed | keyed | roomed | ordered | placed | found | counted
                         | hashed | made)
                agreed = {k for k in cls if (k[0], k[1]) in rec_fns} - five - later
                laid = {k for k in cls if (k[0], k[1]) in lay_fns} - five - later - agreed
                family = {k for k in cls if (k[0], k[1]) in fam_fns} - five - later - agreed - laid
                print("\n== bodies of runtime routines beyond the four of row 1 (in no table above)")
                print("   1p, 1c, 1j, 1q, 1d  proofs/GuardPartPrint.v, GuardPartCopy.v, GuardPartConcat.v, GuardPartStrEq.v, "
                      "GuardPartItoa.v: the tree the kernel reads from the module "
                      "is the routine's, instruction by instruction, and the theorem is about the reference run of that "
                      "tree. print: at every call the routine hands the host a slice inside the string it was called "
                      "with, then a newline (under answers of the host that never count more than they were handed). "
                      "copy: a run that ends leaves the destination's bytes the source's and every other byte as it was "
                      "(two ranges that do not overlap, the source's not ending at the top of the address space). "
                      "join: a run that ends leaves, past the twelfth byte of what the function it called returned, "
                      "the first string's bytes and then the second's as memory held them after that call, every "
                      "other byte as that call left it, and returns what the call returned (ranges in the address "
                      "space, the result's overlapping neither source's). "
                      "equal: a run that ends ends in a return, with memory as it was and the one value 1 when the "
                      "two lengths and every byte are the same, 0 when not (the two strings in the address space). "
                      "decimal: a run that ends leaves one value len, 1 to 20, and every byte outside the len bytes "
                      "that end at address 48 as it was; and, under the one hypothesis that the remainder "
                      "instruction -- which the reference run gives no meaning to -- is the signed remainder, those "
                      "bytes are the number's text: its digits, no 0 in front, a `-` in front below 0. NOT "
                      "SAID: that a run ends; what the host does; what the function the join calls is or returns")
                print("   1t, 1s  proofs/GuardPartRot.v, GuardPartSay.v, on the reference run (1t a statement of what the routine leaves, "
                      "1s of what it hands on). "
                      "rotation (the two that turn a node of the keyed table's tree with one of its children; no branch, "
                      "no call): a run from an empty stack ends in a state -- with more fuel than it has instructions it "
                      "does end -- leaving the child's slot on the stack and four words written, every other byte as it "
                      "was; and when the node and the child are two slots and the three subtrees hanging off them are "
                      "neither, the child's field holds the node, the node's field what the child's held, the other two "
                      "child fields are as they were, and both height fields are one more than the taller of their "
                      "children's, as those stand at the end. say (the routine a string is printed through): at its one "
                      "call stand the address twelve past its argument and the word at the argument's +4, memory as it "
                      "was entered with; with more than six of fuel it ends in the state that call left. NOT SAID: "
                      "that the slots are a tree's or the argument a string. The function `say` calls IS, by the module's "
                      "bytes, the print routine of row 1p (`says_print_sound`: the kernel compares its tree too); that "
                      "routine's theorem is of its run from an empty stack, and the two runs are not joined here")
                print("   1b, 1i  proofs/GuardPartBal.v, GuardPartIns.v (through GuardPartEval.v: a tree without a loop is run "
                      "without fuel, and that run is the reference run's whenever the fuel did not run out). balance: it "
                      "writes the node's height; leaning by more than one to a side it calls, when that side's child leans "
                      "the other way, the one rotation on (table, child) and stores the answer in the node's field, then "
                      "returns the other rotation's answer on (table, node); else it returns the node -- for each case "
                      "the state at the end and EXACTLY the calls made, with the values, memory and count of calls at "
                      "each; its two callees are, by the module's bytes, the two rotations of row 1t -- and in an execution "
                      "that FOLLOWS those two calls (GuardPartBalExec.v, `bal_turns`) the memory at the end is the "
                      "rotations' own, no call's answer left in it. insert, one level of it: a node of 0 "
                      "takes the next slot (count, entry, no children, height 1) and returns it; else one call of the "
                      "comparison, one of ITSELF on the left or right child by its sign, the answer stored in that "
                      "field, and the balancing routine's answer on (table, node) returned; its last callee is, by the "
                      "module's bytes, the routine of row 1b. Both end in a state with more fuel than they have "
                      "instructions. And THE WHOLE INSERTION (GuardPartInsWhole.v, `ins_keeps`), in an execution that "
                      "follows its calls however deep -- itself by induction, the balancing routine and its rotations by "
                      "their own runs, the comparison a function of the module that holds no store, no copy and no call: "
                      "of the bytes of the slots' entry words it writes ONE slot's, the slot the count names once it is "
                      "one more, with the entry it was called with; every other such byte is as it was. No premise on the "
                      "table. And UNDER A PREMISE on the table (GuardPartInsFrame.v, `ins_frame`: the child words of slots "
                      "0 to its count hold numbers no greater than the count, and slots 0 to the count and one lie in the "
                      "address space): no byte is written but the count word and those slots, the count is one more, the "
                      "premise holds again, and what it returns is no greater than the new count. NOT SAID: that the tree "
                      "is balanced or ordered after, or the new slot reachable; which child word holds what beyond one "
                      "level, and the heights; that slot 0 is left as it was; that those slots lie in the block the table "
                      "was asked for (said of row 1m with the room in the premise); that an insertion ends")
                print("   1a, 1m, 1v  proofs/GuardPartPush8.v, GuardPartMSet.v, GuardPartResv.v, the same way (no loop; the state "
                      "at the end and EXACTLY the calls made, with the values, memory and count of calls at each; a run with "
                      "more fuel than instructions does not stop for want of it). add: with eight bytes of room it stores the "
                      "value past the last element and makes the length eight more; without, it asks for twice the capacity "
                      "(at least 32), has the elements copied, stores the value and length in the new block, gives the old "
                      "one up and returns the new. key: a full table is copied to a block of twice the room and given up; "
                      "then the entry's key is read and the insert routine called on (table, root, ...), its answer stored "
                      "as the root. room: enough room returns the list; else as add's growth, but a block at or above the "
                      "floor whose count is more than one is not given up: the exit is called with 1 and the run traps. "
                      "By the module's bytes the routine that copies is row 1c's, the insert routine row 1i's. For add and "
                      "room, in an execution that FOLLOWS the call of the copying routine (GuardPartGrow.v, `push8_grown`, "
                      "`resv_grown`; GuardPartCopyRuns.v: that routine has a run from any stack and every run is it), "
                      "when the block the allocator answered lies with the room asked in the address space and apart "
                      "from the old elements: the memory handed on holds in that block, from +12, the old block's "
                      "elements as the allocator's call left them, (add) after them the value's eight bytes, and at +4 "
                      "the length, every other byte as the allocator's call left it. For key, its call of the insert "
                      "routine followed (`mset_keeps`): of the bytes of the entry words of the table it goes on with -- "
                      "the one it was called with when there was room; else the block the allocator answered, in the "
                      "memory the call that gives the old one up left -- it writes one slot's, with the entry. Under row 1i's "
                      "premise with the root word in it (`mset_frame`) the premise is kept and the table returned; and "
                      "with the table's ROOM in it -- the count no more than the room, the room one or more "
                      "(GuardPartTabRoom.v, `mset_room`) -- on the path with room no byte outside the table's block is "
                      "written, and on the path that grows the new table holds twice the room, every word of it but the "
                      "room the old table's before the insertion, and after the call that gives the old table up no byte "
                      "outside the new block, of the size asked for, is written; the premise holds again on both. NOT SAID: "
                      "that the allocator answers such a block; what it left of the old block; what the other calls do. For rows "
                      "1b, 1i and 1m the kernel compares the module's tree with the proved one UP TO the bytes the "
                      "instructions start at (GuardPartRepos.v: a call index of two bytes moves the later instructions; "
                      "the reference run uses those bytes only to label the trace, `run_repos`)")
                print("   1o      proofs/GuardPartCmp.v (through GuardPartFuel.v: more fuel changes nothing a run did not stop for, so "
                      "there is ONE run; a loop is followed forwards, round by round). order: from an empty stack the "
                      "routine HAS a run that ends in a state, with one value -- by the first index below the shorter "
                      "length at which the two byte sequences differ, -1 or 1; else 0 for equal lengths, else -1 or 1 by "
                      "the lengths -- and memory, globals and the count of calls as they were; and every run that did not "
                      "stop for want of fuel is that run. No premise. NOT SAID: that the arguments are strings")
                print("   1u      proofs/GuardPartChars.v (the same way as 1o). count: from an empty stack the routine HAS a run "
                      "that ends in a state, with one value -- the number of indices below the string's length word whose "
                      "byte is not one whose top two bits are 1 0 (a continuation byte of UTF-8) -- and memory, globals and "
                      "the count of calls as they were; and every run that did not stop for want of fuel is that run. No "
                      "premise. NOT SAID: that the argument is a string, or that its bytes are UTF-8")
                print("   1w      proofs/GuardPartSHash.v (the same way as 1o). hash of a string's bytes: from an empty stack the "
                      "routine HAS a run that ends in a state, with one value -- a 64-bit number that starts as the length "
                      "word, folds in the string's bytes eight at a time (while more than eight remain, then the last "
                      "eight, shifted), and is mixed once more, 32 bits of it returned -- and memory, globals and the count "
                      "of calls as they were; and every run that did not stop for want of fuel is that run. No premise. "
                      "The 64-bit exclusive or and shift right have NO MEANING in the reference run: the value is written "
                      "with them as whatever functions they are; with the meaning engines give the two (proofs/"
                      "GuardPartSHashReal.v, `sh_val_real`, `module_shash_real`: GuardWasmRefDiff.v's, which is put against "
                      "engines) each round is `(h xor w) * 2654435761` in 64 bits and the last word is the string's last "
                      "bytes not yet taken. NOT SAID: that the argument is a string, that the words read lie inside it")
                print("   1n      proofs/GuardPartMNew.v (no loop: run without fuel, as 1a). the empty tree of a keyed table: "
                      "every run from an empty stack that ends in a state ends with the block the allocator answered "
                      "returned, forty bytes from twelve past it made zero (the words before the nodes -- root and count "
                      "among them -- and slot 0), the mark of a tree and the room written, every other byte as the "
                      "allocator left it; exactly one call, of the allocator, with the size; with more fuel than "
                      "instructions it does not stop for want of fuel. And when those forty bytes lie in the address "
                      "space, that table meets the premise rows 1i and 1m stand under, with the count 0 (`new_tab_ok`); "
                      "called with a room of one or more, its block in the address space, it meets the premise WITH THE "
                      "ROOM, no byte outside the block asked for written (GuardPartTabRoom.v, `new_tab_room`). "
                      "NOT SAID: what the allocator does or answers; that the room it is called with is one or more -- "
                      "it does not refuse 0, and a table of room 0 has its first put write past the block asked for; "
                      "the compiler's two callers hand 16 or more, which is its source and no statement here")
                print("   1h, 1g  proofs/GuardPartHash.v (the same way as 1o: a loop followed forwards). The hash table's walk over "
                      "its places (pairs of a key word and a value word), from the place the key starts at, one on under the "
                      "mask each round, to the FIRST place that holds the key or 0. put: the routine HAS a run ending in its "
                      "return -- the value stored at that place and 0 returned when it holds the key; the key and the value "
                      "stored, the count one more, and 1 returned when it holds 0. look-up: 0 when the global's table is 0 or "
                      "that place holds 0, else the place's value word; memory as it was. Every run that did not stop for "
                      "want of fuel is that run. PREMISE: the walk comes to such a place (a full table without the key is "
                      "walked for ever). Where the walk starts uses an operation the reference run gives no meaning to; the "
                      "theorems hold whatever it is. NOT SAID: that the table is never full; that it is a table")
                print("   1r      proofs/StructuralDropLayout.v, a release routine of the family below WITH ITS LAYOUT: the kernel "
                      "reads from the body the list of what the last reference hands on (a field's word to a routine; "
                      "fields under a test of the tag; the elements' words in a loop; a side entry's clearing), every "
                      "routine in it takes one value and leaves none by the module's own sections, and "
                      "`release_unique_layout` says the last reference writes the count 0, hands exactly those words "
                      "on in that order and frees -- no other write, no other call. NOT SAID: that the layout is the "
                      "one the block's TYPE has (no record of the emitter's is compared); what the routines called do")
                print("   1R      as 1r, and the layout the kernel reads from the body IS the one the emitter recorded for "
                      "that function (the anchor file's `droplayouts` line, `recorded_all`): the instructions written "
                      "from the emitter's list are not trusted for the last reference. NOT SAID: that the list is right "
                      "for the block's TYPE")
                print("   1'      proofs/StructuralDrop.v, a release routine READ BACK BY SHAPE (not a proven body: which word is "
                      "handed to which routine is not compared with anything, and the last reference's case has no "
                      "specification): below the floor nothing; a count of 0 traps; a shared block has its count lowered "
                      "and nothing else; the last reference writes the count 0, runs a tail that writes nothing and "
                      "frees through the module's proven free")
                for name, fns, held in (("1p the print routine", part_fns["print"], printed),
                                        ("1c the copy routine", part_fns["copy"], copied),
                                        ("1j the join routine", part_fns["concat"], joined),
                                        ("1q the equality routine", part_fns["streq"], compared),
                                        ("1d the decimal routine", part_fns["itoa"], written),
                                        ("1t a rotation of the keyed table's tree", part_fns["rot"], turned),
                                        ("1s the routine a string is printed through", part_fns["say"], said),
                                        ("1b the balancing routine of the tree", part_fns["bal"], balanced),
                                        ("1i the routine that puts a key in the tree", part_fns["ins"], inserted),
                                        ("1a the routine that adds an eight-byte value", part_fns["push8"], pushed),
                                        ("1m the routine that puts a key in a keyed table", part_fns["mset"], keyed),
                                        ("1v the routine that makes room in a list", part_fns["resv"], roomed),
                                        ("1o the routine that orders two strings", part_fns["cmp"], ordered),
                                        ("1h the routine that puts a pair in the hash table's places", part_fns["hput"], placed),
                                        ("1g the routine that looks a key up in the hash table's places", part_fns["hget"], found),
                                        ("1u the routine that counts a string's characters", part_fns["chars"], counted),
                                        ("1w the routine that hashes a string's bytes", part_fns["shash"], hashed),
                                        ("1n the routine that makes an empty tree for a keyed table", part_fns["mnew"], made),
                                        ("1R a release routine, its layout the emitter's record", rec_fns, agreed),
                                        ("1r a release routine with its layout", lay_fns - rec_fns, laid),
                                        ("1' a release routine read back by shape", fam_fns - lay_fns, family)):
                    was = collections.Counter()
                    for k in held:
                        was["tier 2" if k in t2b else "tier 3" if k in t3b else "E" if k in tv_alloc else "E'" if k in tv
                            else "tier 4" if k in t4 else "tier 5"] += 1
                    print(f"   {name}: {len(fns)} function(s) (parts {sum(1 for f in fns if col_of.get(f) == 'parts')}, "
                          f"recorded {sum(1 for f in fns if col_of.get(f) == 'recorded')}), holding {len(held)} loads and "
                          f"stores; where those stood in the table above: "
                          + "; ".join(f"{nm} {was[nm]}" for nm in ("tier 2", "tier 3", "E", "E'", "tier 4", "tier 5")))
                # The callees of rows 1a, 1v, 1m and 1n, against row 1: is the function called in the allocator's
                # place one the kernel decoded to the proven allocator, the one in the release's place to a
                # proven release? Two numbers compared by this script; no statement of the kernel's names them.
                try:
                    named = {(key[0], key[1]): c.split(":", 1)[1] for key, c in cls.items()
                             if c.startswith("proven:") and key[0] in proven_ok}
                    print("   the functions rows 1a, 1v, 1m and 1n call in the allocator's and the release's place, against "
                          "row 1 (is the number that of a function the kernel decoded to its proven tree -- alloc, dec, "
                          "free, inc? a script's comparison of two numbers; the routines' theorems take those calls to "
                          "answer anything)")
                    for routine, row in (("push8", "1a"), ("resv", "1v"), ("mset", "1m"), ("mnew", "1n")):
                        tally = collections.Counter()
                        n_fns = 0
                        for (r_, label, k), (f, listed) in part_roles.items():
                            if r_ != routine or (label, k) not in part_fns[routine]:
                                continue
                            n_fns += 1
                            for part in listed.split(","):
                                role, _sep, num = part.partition("=")
                                if not num.isdigit() or role == "cmp":
                                    continue
                                name = named.get((label, int(num) - (f - k)))
                                tally[role + (": row 1's " + name if name else ": none of row 1's")] += 1
                        print(f"   {row}: {n_fns} function(s) with their callees listed"
                              + "".join(f"; {what} {n}" for what, n in sorted(tally.items())))
                except Exception as e:      # a look: never a reason to lose the tables below
                    print(f"   (the comparison of callees with row 1's routines did not run: {e!r})")
                print("   the tiers with them (each load and store once, in the first row it reaches)")
                print(f"   {'':<62} {'both':>8} {'':>7} {'parts':>8} {'':>7} {'recorded':>8}")
                seen_f = set()
                for name, s in [("1  a proven body", proven),
                                ("1p the print routine's body, on the reference run", printed),
                                ("1c the copy routine's body, on the reference run", copied),
                                ("1j the join routine's body, on the reference run", joined),
                                ("1q the equality routine's body, on the reference run", compared),
                                ("1d the decimal routine's body, on the reference run", written),
                                ("1t a rotation's body, on the reference run", turned),
                                ("1s the body a string is printed through, on the reference run", said),
                                ("1b the balancing routine's body, on the reference run", balanced),
                                ("1i the insert routine's body, on the reference run", inserted),
                                ("1a the eight-byte add's body, on the reference run", pushed),
                                ("1m the keyed table's put, its body on the reference run", keyed),
                                ("1v the list's make-room, its body on the reference run", roomed),
                                ("1o the strings' order, its body on the reference run", ordered),
                                ("1h the hash table's put over its places, on the reference run", placed),
                                ("1g the hash table's look-up, on the reference run", found),
                                ("1u the count of a string's characters, on the reference run", counted),
                                ("1w the hash of a string's bytes, on the reference run", hashed),
                                ("1n the empty tree of a keyed table, its body on the reference run", made),
                                ("1R a release routine, its layout the emitter's record", agreed),
                                ("1r a release routine with its layout", laid),
                                ("1' a release routine read back by shape", family),
                                ("2  a theorem about every run, no premise about the heap", t2b),
                                ("3  a theorem about every run, under a premise about the heap", t3b),
                                ("E  a run come to the access: its own earlier block, or static", tv_alloc),
                                ("E' a run come to the access: what a parameter held, or such", tv - tv_alloc),
                                ("4  the window's machine or the body's bytes only", t4)]:
                    s = s - seen_f
                    seen_f |= s
                    print(f"   {name:<62} {len(s):>8} {pct(len(s), total):>7} {len(s & parts):>8} {pct(len(s & parts), len(parts)):>7} "
                          f"{len(s & recorded):>8} {pct(len(s & recorded), len(recorded)):>7}")
                rest_f = set(cls) - seen_f
                print(f"   {'5  none':<62} {len(rest_f):>8} {pct(len(rest_f), total):>7} {len(rest_f & parts):>8} "
                      f"{pct(len(rest_f & parts), len(parts)):>7} {len(rest_f & recorded):>8} {pct(len(rest_f & recorded), len(recorded)):>7}")
                bodies = proven | printed | copied | joined | compared | written
                print(f"   rows 1, 1p, 1c, 1j, 1q and 1d added (bodies with a theorem about their own run: the four of row 1 in the "
                      f"spine's small languages, the others on the reference run -- two kinds of statement, added): "
                      f"{len(bodies)} of {total} ({pct(len(bodies), total)}); parts {len(bodies & parts)} of {len(parts)} "
                      f"({pct(len(bodies & parts), len(parts))})")
                three = bodies | turned | said | balanced
                print(f"   with rows 1t, 1s and 1b added (on the reference run: what a rotation leaves; what the routine a string "
                      f"is printed through hands on; what the balancing routine leaves with its two rotations followed into "
                      f"their own runs): {len(three)} of {total} ({pct(len(three), total)}); parts {len(three & parts)} of "
                      f"{len(parts)} ({pct(len(three & parts), len(parts))})")
                six = three | ordered | counted | pushed | roomed
                print(f"   with rows 1o, 1u, 1a and 1v added too (1o, 1u: the routine has one run and what it returns, no "
                      f"premise; 1a, 1v: what is handed on with the copying routine followed into its own run, under a "
                      f"premise on the allocator's answer): {len(six)} of {total} ({pct(len(six), total)}), "
                      f"{len(six) - len(three)} more; parts {len(six & parts)} of {len(parts)} "
                      f"({pct(len(six & parts), len(parts))})")
                eight = six | placed | found
                print(f"   with rows 1h and 1g added too (the hash table's walk over its places, a loop followed forwards: the "
                      f"routine has one run and what it leaves, under the premise that the walk comes to a place holding the key "
                      f"or 0): {len(eight)} of {total} ({pct(len(eight), total)}), {len(eight) - len(six)} more; parts "
                      f"{len(eight & parts)} of {len(parts)} ({pct(len(eight & parts), len(parts))})")
                nine = eight | hashed
                print(f"   with row 1w added too (the hash of a string's bytes: the routine has one run and what it returns, no "
                      f"premise -- the value written with two operations the reference run gives no meaning, whatever they "
                      f"are): {len(nine)} of {total} ({pct(len(nine), total)}), {len(nine) - len(eight)} more; parts "
                      f"{len(nine & parts)} of {len(parts)} ({pct(len(nine & parts), len(parts))})")
                nine_n = nine | made
                print(f"   with row 1n added too (the empty tree of a keyed table: the state it ends in, the allocator answering "
                      f"anything): {len(nine_n)} of {total} ({pct(len(nine_n), total)}), {len(nine_n) - len(nine)} more; parts "
                      f"{len(nine_n & parts)} of {len(parts)} ({pct(len(nine_n & parts), len(parts))})")
                print("   -- the lines above are of routines whose theorem says the WHOLE state the routine ends in (what it "
                      "wrote, all of it, and what it returns -- row 1w's value written with two operations the reference run "
                      "gives no meaning) from the state it was entered in and the premises named. The "
                      "next two rows, taken whole, are NOT of that kind and are NOT in the sums above (of their functions, those "
                      "whose comparison is the strings' order ARE of that kind: the lines after them add those alone):")
                own = (inserted | keyed) - nine_n
                print(f"   rows 1i and 1m, a row of their own (the whole insertion, its calls followed however deep. With NO "
                      f"premise, of the bytes four to seven past a multiple of sixteen from the table -- the slots' entry "
                      f"words among them: one slot's entry word is written, with the entry, every other such byte as it was "
                      f"(GuardPartInsWhole.v). UNDER A PREMISE on the table -- the child words of slots 0 to its count, and "
                      f"for 1m its root word, hold numbers no greater than the count, and slots 0 to the count and one lie "
                      f"in the address space: no byte is written but the count word, for 1m the root word, and those "
                      f"slots; the count is one more; the premise holds again; what the insertion returns is no greater "
                      f"than the new count (GuardPartInsFrame.v; row 1n's table meets the premise). With the table's room in "
                      f"the premise, of row 1m, every write lies in the block the table was asked the allocator for, on "
                      f"the path with room and on the path that grows (GuardPartTabRoom.v). A frame and an "
                      f"invariant: WHICH child word holds what, the heights, that the tree is balanced or ordered, are not "
                      f"said): {len(own)} of {total} ({pct(len(own), total)}); parts "
                      f"{len(own & parts)} of {len(parts)} ({pct(len(own & parts), len(parts))})")
                # Of rows 1i and 1m, the functions whose comparison is the strings' order: the number the
                # candidate calls in the comparison's place is that of a function the kernel answered `true` for
                # in `cmps_all`. Both are the kernel's answers; this script puts the two numbers together.
                try:
                    strung, n_listed, n_str = string_keyed(part_roles, part_fns)
                    # The kernel's own list of the same (proofs/GuardPartInsStr.v), when this run asked it: the
                    # count below is then the kernel's, and the script's joining is printed beside it.
                    kern = kernel_strung(d, set(labels))
                    if kern is not None:
                        joined_ = set(strung)
                        strung = {key for r_ in ("ins", "mset") for key in kern[r_] if key in part_fns[r_]}
                        n_str = collections.Counter({r_: len(kern[r_] & part_fns[r_]) for r_ in ("ins", "mset")})
                        n_listed = collections.Counter({r_: len(part_fns[r_]) for r_ in ("ins", "mset")})
                        print(f"   THE KERNEL'S OWN LIST of an insert routine (a put) whose comparison is the strings' "
                              f"order (proofs/GuardPartInsStr.v, `inss_string`, `msets_string`: one row of it gives both "
                              f"premises of the theorems) is what the next lines count; the script's joining of the two "
                              f"lists by function number names {len(joined_)} function(s), the kernel's list "
                              f"{len(strung)}, the same ones: {'yes' if joined_ == strung else 'NO'}")
                    own_s = {key for key in own if (key[0], key[1]) in strung}
                    nine_s = nine_n | own_s
                    print(f"   of rows 1i and 1m, the functions whose comparison is the strings' order (the function called "
                          f"in the comparison's place is one the kernel answered `true` for in `cmps_all`"
                          + ("; the kernel's own list, above" if kern is not None else
                             "; two answers of the kernel's put together by this script")
                          + f"): 1i {n_str['ins']} of {n_listed['ins']} function(s), "
                          f"1m {n_str['mset']} of {n_listed['mset']}. Of THOSE the theorem says the WHOLE state the routine "
                          f"ends in (GuardPartInsState.v, `ins_state_at`, `mset_state`: the memory and the slot returned are "
                          f"`ins_fun` of the state entered -- for 1m of the table and memory it goes on with, which for a "
                          f"full table are the allocator's answer and what the call that gives the old table up left -- in "
                          f"EVERY execution that follows its calls, so two such end the same; GuardPartInsRuns.v, "
                          f"GuardPartPutRuns.v: such an execution is there when the tree has no cycle, for 1m when there "
                          f"is room): {len(own_s)} of {total} ({pct(len(own_s), total)}); parts {len(own_s & parts)} of "
                          f"{len(parts)} ({pct(len(own_s & parts), len(parts))})")
                    print(f"   the lines that say the whole state, with those added: {len(nine_s)} of {total} "
                          f"({pct(len(nine_s), total)}), {len(nine_s) - len(nine_n)} more; parts {len(nine_s & parts)} of "
                          f"{len(parts)} ({pct(len(nine_s & parts), len(parts))})")
                    no_s = nine_s - said
                    print(f"   (those lines without row 1s: {len(no_s)} of {total} ({pct(len(no_s), total)}))")
                    no_3 = nine_s - said - hashed - made
                    ins_s = {key for key in own_s if key in inserted}
                    print(f"   (without rows 1s, 1w and 1n: {len(no_3)} of {total} ({pct(len(no_3), total)}); and without "
                          f"row 1m's functions too: {len(no_3 - keyed)} ({pct(len(no_3 - keyed), total)}); of the "
                          f"{len(own_s)} added, row 1i alone: {len(ins_s)})")
                    heaped = kernel_heaped(d, set(labels))
                    if heaped is not None:
                        print("   THE ROUTINES THAT CALL THE ALLOCATOR (rows 1j, 1a, 1v, 1n, 1m): the functions whose "
                              "allocator has the allocator's body and -- where the routine gives a block up -- whose release "
                              "has the free routine's (the put) or the body of the routine that takes one from a block's "
                              "count, its last callee the free routine's (the list routines), by the kernel's own lists "
                              "(proofs/GuardPartConcatHeap.v, GuardPartGrowHeap.v, GuardPartMNewHeap.v, GuardPartPutHeap.v, "
                              "GuardPartDec.v: of such a function those "
                              "calls are runs of their own trees, not premises about memory, and the theorem is about the "
                              "memory ENTERED and the memory it ENDS with): "
                              + "; ".join(f"{row} {len(heaped[r_] & part_fns[r_])} of {len(part_fns[r_])} function(s)"
                                          for row, r_ in (("1j", "concat"), ("1a", "push8"), ("1v", "resv"),
                                                          ("1n", "mnew"), ("1m", "mset")))
                              + f"; of row 1m's, with the strings' order as comparison: "
                              f"{len(heaped['mset'] & part_fns['mset'] & strung)}")
                except Exception as e:      # a look: never a reason to lose the tables below
                    print(f"   (the comparison of rows 1i and 1m with row 1o did not run: {e!r})")
                ten = nine_n | inserted | keyed
                print(f"   (the sum above with rows 1i and 1m: {len(ten)} of {total} ({pct(len(ten), total)}); parts "
                      f"{len(ten & parts)} of {len(parts)} ({pct(len(ten & parts), len(parts))}) -- two kinds of statement added)")
                with_r = bodies | agreed | laid
                print(f"   rows 1, 1p, 1c, 1j, 1q and 1d (NOT the lines above) with rows 1R and 1r added (a third kind: the family's theorem in the spine's kind of small language, the "
                      f"last reference specified by a layout read from the body itself): {len(with_r)} of {total} "
                      f"({pct(len(with_r), total)}); parts {len(with_r & parts)} of {len(parts)} ({pct(len(with_r & parts), len(parts))})")
                both11 = with_r | family
                print(f"   and with row 1' added too (a shape read back, not a proven body): {len(both11)} of {total} "
                      f"({pct(len(both11), total)}); parts {len(both11 & parts)} of {len(parts)} ({pct(len(both11 & parts), len(parts))})")
                every = both11 | later | t2b | t3b | tv_alloc
                print(f"   rows 1, 1p, 1c, 1j, 1q, 1d, 1t, 1s, 1b, 1i, 1a, 1m, 1v, 1o, 1h, 1g, 1u, 1w, 1n, 1R, 1r, 1', 2, 3 and E added: {len(every)} of {total} ({pct(len(every), total)}); parts "
                      f"{len(every & parts)} of {len(parts)} ({pct(len(every & parts), len(parts))}); recorded "
                      f"{len(every & recorded)} of {len(recorded)} ({pct(len(every & recorded), len(recorded))})")
                whole_functions(every)

    # ── a drafting list: JUDGED BY NOTHING ──
    # reach_list.py follows, per header word through a local the function assigns, the
    # assignments that reach the access back to where the value came from. It is a script's
    # reading and stands behind no count above; it is printed for the accesses the tiers 1 to 3
    # (the tree rules counted) do NOT hold, to say what a rule about them would have to know.
    reach_src, reach_all, reach_calls = {}, {}, {}
    in_group = set(labels)
    for p in sorted(glob.glob(f"{d}/reach/*.tsv")):
        label = os.path.basename(p)[:-4]
        if label not in in_group:
            continue
        for line in open(p, encoding="utf-8"):
            t = line.split()
            if len(t) == 5 and t[0] == "REACH" and t[1].isdigit() and t[2].isdigit():
                reach_src[(label, int(t[1]), int(t[2]))] = t[4]
            elif len(t) == 5 and t[0] == "REACHALL" and t[1].isdigit() and t[2].isdigit():
                reach_all[(label, int(t[1]), int(t[2]))] = (t[3], t[4])
            elif len(t) == 7 and t[0] == "PROV" and t[1].isdigit() and t[2].isdigit():
                reach_calls[(label, int(t[1]), int(t[2]))] = (t[3], t[4], t[5])
    if reach_calls:
        held = (proven | t2 | t3 | judged(TREE_STATIC) | judged(TREE_HEADER) | judged(TREE_FRESH) | judged(TREE_PATH)
                | judged(TREE_PROV))
        print("\n== NOT JUDGED BY ANYTHING, a drafting list (prov_list.py): the loads and stores of the first twelve bytes "
              "past their address that no row above holds (the fifth rule counted), by where the address leads: with a "
              "call left a call => with a call's result followed into the callee")
        for col, cset in (("parts", parts), ("recorded", recorded)):
            keys = [k for k in cset if k not in held and reach_calls.get(k, ("-",))[0] == "header"]
            c = collections.Counter((reach_calls[k][1], reach_calls[k][2]) for k in keys)
            print(f"   {col}: {len(keys)} such access(es), of the column's {len(cset)}")
            rows_ = c.most_common()
            for (direct, through), n in rows_[:16]:
                print(f"      {n:>7} {pct(n, len(cset)):>6} of the column   {direct} => {through}")
            if len(rows_) > 16:
                print(f"      ... {len(rows_) - 16} more kind(s), {sum(n for _, n in rows_[16:])} access(es)")
    if reach_src:
        held = (proven | t2 | t3 | judged(TREE_STATIC) | judged(TREE_HEADER) | judged(TREE_FRESH) | judged(TREE_PATH)
                | judged(TREE_PROV))
        print("\n== NOT JUDGED BY ANYTHING, a drafting list: accepted header words through a local the function assigns "
              "that no tier 1 to 3 and no rule asked of the tree holds (the fifth counted), by where the assignments "
              "that reach the access lead")
        for col, cset in (("parts", parts), ("recorded", recorded)):
            keys = [k for k in reach_src if k in cset and k in hb_other and k not in held]
            c = collections.Counter(reach_src[k] for k in keys)
            print(f"   {col}: {len(keys)} such access(es), of the column's {len(cset)}")
            rows_ = c.most_common()
            for src, n in rows_[:14]:
                print(f"      {n:>7} {pct(n, len(cset)):>6} of the column   {src}")
            if len(rows_) > 14:
                print(f"      ... {len(rows_) - 14} more kind(s), {sum(n for _, n in rows_[14:])} access(es)")
    if reach_all:
        held = (proven | t2 | t3 | judged(TREE_STATIC) | judged(TREE_HEADER) | judged(TREE_FRESH) | judged(TREE_PATH)
                | judged(TREE_PROV))
        print("\n== NOT JUDGED BY ANYTHING, a drafting list: EVERY load and store that no tier 1 to 3 holds (the tree rules "
              "counted, the fifth too), by where its address leads once a constant added is taken off (`header`: the access lies in the "
              "first twelve bytes past that; `payload`: further)")
        for col, cset in (("parts", parts), ("recorded", recorded)):
            keys = [k for k in cset if k not in held]
            c = collections.Counter(reach_all.get(k, ("-", "not listed")) for k in keys)
            print(f"   {col}: {len(keys)} such access(es), of the column's {len(cset)}")
            rows_ = c.most_common()
            for (where, src), n in rows_[:18]:
                print(f"      {n:>7} {pct(n, len(cset)):>6} of the column   {where:<8} {src}")
            if len(rows_) > 18:
                print(f"      ... {len(rows_) - 18} more kind(s), {sum(n for _, n in rows_[18:])} access(es)")

    # ── a drafting list: which bodies hold the loads and stores no row holds ──
    # The functions are grouped by SHAPE: the same loads and stores at the same instructions, in
    # the same column (two bodies that differ only in the functions they call and the globals
    # they name have one shape; so may two unrelated small bodies: the grouping is this
    # script's, and no count above reads it). Per shape: how many functions ship it, how many
    # of their loads and stores the rows above hold (tiers 1 to 3, the tree rules, the fifth),
    # and where the address of the others leads (reach_list.py's reading; `not listed` when the
    # run this is summed from did not make that list).
    if cls:
        held = (proven | t2 | t3 | judged(TREE_STATIC) | judged(TREE_HEADER) | judged(TREE_FRESH) | judged(TREE_PATH)
                | judged(TREE_PROV))
        of_fn = collections.defaultdict(list)
        for k in cls:
            of_fn[(k[0], k[1])].append(k)
        shapes = collections.defaultdict(list)
        for f, ks in of_fn.items():
            shapes[(col_of.get(f), tuple(sorted((k[2], kind[k]) for k in ks)))].append(f)
        rows_ = []
        for (col, sig), fs in shapes.items():
            ks = [k for f in fs for k in of_fn[f]]
            un = [k for k in ks if k not in held]
            if un:
                rows_.append((len(un), col, len(sig), fs, len(ks), un))
        rows_.sort(key=lambda r: (-r[0], r[3][0]))
        left = sum(r[0] for r in rows_)
        print(f"\n== NOT JUDGED BY ANYTHING, a drafting list: the {len(rows_)} shape(s) of function (the same loads and "
              f"stores at the same instructions) with a load or a store no row above holds; they hold all {left} such, "
              "the most first")
        print("   not held  cumulative  column    functions  accesses each  held   an example (module/function)  "
              "where the address of the ones not held leads")
        cum = 0
        for un_n, col, each, fs, all_n, un in rows_[:40]:
            cum += un_n
            c = collections.Counter(reach_all.get(k, ("-", "not listed")) for k in un)
            lead = "; ".join(f"{w} {s} {n}" for (w, s), n in c.most_common(3))
            # the example: a function of the shape with the most accesses not held, and which
            left_in = collections.Counter((k[0], k[1]) for k in un)
            ex = min(fs, key=lambda f: (-left_in[f], f))
            js = [str(k[2]) for k in sorted(of_fn[ex]) if k not in held]
            at_ = ",".join(js[:12]) + (f",...(+{len(js) - 12})" if len(js) > 12 else "")
            print(f"   {un_n:>8}  {pct(cum, left):>9}  {col:<9} {len(fs):>9}  {each:>13}  {all_n - un_n:>5}   "
                  f"{ex[0]}/{ex[1]} at {at_}   {lead}")
        if len(rows_) > 40:
            print(f"   ... {len(rows_) - 40} more shape(s), {sum(r[0] for r in rows_[40:])} access(es)")
        for n in (10, 20, 50, 100):
            if len(rows_) >= n:
                print(f"   the first {n} shape(s) hold {pct(sum(r[0] for r in rows_[:n]), left)} of the loads and stores not held")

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

    def once(title, col, ok):
        keys = [bk for bk, ks in where.items() if ks[0] in col]
        every = sum(1 for bk in keys if all(k in ok for k in where[bk]))
        some = sum(1 for bk in keys if any(k in ok for k in where[bk])) - every
        print(f"   {title:<52} {len(keys):>8} distinct; judged wherever the body ships {every:>8} ({pct(every, len(keys))}); "
              f"judged in some modules and not in others {some}")

    once("the parts' column, a proven body or placed", parts, acc_placed)
    once("the parts' column, with position only", parts, acc_all)
    once("the recorded column, placed", recorded, placed)
    once("the recorded column, with position only", recorded, by_access)
    once("both columns, a proven body or placed", set(cls), acc_placed)
    once("both columns, with position only", set(cls), acc_all)

    # ── program by program ──
    per_all, per_rec = collections.Counter(), collections.Counter()
    for k in cls:
        per_all[k[0]] += 1
        if k in recorded:
            per_rec[k[0]] += 1
    have = [l for l in labels if per_rec[l]]

    def spread(title, ok, per, over):
        hit = collections.Counter()
        for k in ok:
            hit[k[0]] += 1
        print(f"   {title:<52} " + quantiles([100.0 * hit[l] / per[l] for l in over if per[l]]))

    print("\n== program by program (the share of a program's loads and stores that is judged)")
    spread("both columns, a proven body or placed", acc_placed, per_all, labels)
    spread("both columns, with position only", acc_all, per_all, labels)
    spread("the recorded column, placed", placed & recorded, per_rec, have)
    spread("the recorded column, with position only", by_access & recorded, per_rec, have)
    print(f"   ({len(have)} of the {len(labels)} program(s) have a recorded function with a load or store)")

    # ── THE STORES, by the rule that accepts them (in no table above; no number above is changed) ──
    # Every store of the corpus is put in ONE row (who holds it) and ONE column (the first rule of the list below
    # that accepted a statement about it). The columns are named by WHERE the rule places the store, which is what
    # a step of the chain of proofs/GuardPartHeapWorld.v would have to be for that store. That naming is this
    # script's reading: no theorem says a store of a column IS such a step.
    HOW = ["in a block the allocator answered in this execution, within its size (the fifth rule's S)",
           "a header word of a block the allocator left (the fifth rule's F; a fresh block's header)",
           "a header word of a block a local holds (the fifth rule's P or M; header words; a parameter's copy)",
           "a constant address under the heap (constant addresses, through calls too; the fifth rule's C)",
           "a block's payload, by a window, a fresh block, a loop or a path",
           "a located field (position only)",
           "the fifth rule, another kind of source (X, N)",
           "NO RULE"]
    SHAPE = ["a block of the list after `CFAlloc`: its contents `CFIn`/`CFSet`, its count word `CFCount`; its capacity word: no step",
             "the same block: count word `CFCount`, length word `CFSet`; its capacity word: no step",
             "a block of the list if the local holds one: `CFCount`, `CFSet`; its capacity word: no step",
             "`CFOff`, when the address is no free list's head (48..99) and not the word at 12",
             "`CFIn` / `CFSet` of the block, if it is of the list",
             "`CFIn` of the block, if it is of the list",
             "not read as a step",
             "not read as a step"]
    stores = sorted(k for k, v in kind.items() if v == "store")
    pf = locals().get("part_fns") or {}
    routine = set().union(*pf.values()) if pf else set()
    fam = locals().get("fam_fns") or set()
    sp = judged(TREE_PROV)
    tf_, th_, ts_, tp_ = judged(TREE_FRESH), judged(TREE_HEADER), judged(TREE_STATIC), judged(TREE_PATH)

    def who(k):
        c = cls[k]
        if c.startswith("proven:"):
            return "a routine of the spine (its body proven)"
        if (k[0], k[1]) in routine:
            return "a routine with a theorem of its body"
        if c == "release" or (k[0], k[1]) in fam:
            return "a release function"
        return f"code ({c})"

    def how(k):
        pk = prov_kind.get(k, "?") if k in sp else None
        if pk == "S":
            return 0
        if pk == "F" or k in tf_ or (k in J["header words"] and header_base.get(k) == "alloc"):
            return 1
        if pk in ("P", "M") or k in th_ or k in J["header words"]:
            return 2
        if pk == "C" or k in J["constant addresses"] or k in ts_:
            return 3
        if k in J["windows"] or k in J["fresh blocks"] or k in J["loops"] or k in J["paths"] or k in tp_:
            return 4
        if k in J["fields"]:
            return 5
        if pk is not None:
            return 6
        return 7

    tab = collections.Counter((who(k), how(k)) for k in stores)
    whos = sorted({w for w, _h in tab}, key=lambda w: (not w.startswith("code"), w))
    print(f"\n== THE STORES, by the first rule that accepts a statement about them (in no table above): "
          f"{len(stores)} store(s)")
    for i, (h, sh) in enumerate(zip(HOW, SHAPE)):
        print(f"   column {i}: {h} -- as a step of the chain: {sh}")
    print(f"   {'':<44} " + " ".join(f"{i:>7}" for i in range(len(HOW))) + f" {'all':>8}")
    for w in whos:
        row = [tab[(w, i)] for i in range(len(HOW))]
        print(f"   {w:<44} " + " ".join(f"{v:>7}" for v in row) + f" {sum(row):>8}")
    code = [sum(tab[(w, i)] for w in whos if w.startswith("code")) for i in range(len(HOW))]
    print(f"   {'code, together':<44} " + " ".join(f"{v:>7}" for v in code) + f" {sum(code):>8}")
    if sum(code):
        print(f"   of the {sum(code)} store(s) of code: placed by a rule that names a block or a constant (columns 0 to 5) "
              f"{sum(code[:6])} ({pct(sum(code[:6]), sum(code))}); by no rule {code[7]} ({pct(code[7], sum(code))}). "
              f"A store placed is NOT thereby a step of the chain: the block must be of the list, and a capacity word "
              f"is no step. This table bounds from above what the chain's code steps could reach.")


if __name__ == "__main__":
    main()
