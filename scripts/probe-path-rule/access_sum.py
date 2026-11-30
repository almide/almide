#!/usr/bin/env python3
"""Every load and store of the corpus once, and whether a theorem about every run of its function
was checked by the kernel FOR THAT ACCESS in this same run (a reader that only counts).

  access_sum.py <adq dir> <range-verdicts.tsv> <rule-verdicts.tsv> <whole.tsv>

<adq dir>/accesses.tsv is adequacy_goals.py's listing of every load and store (label, function,
instruction, load|store, recorded|other|untold: whether the witness has an ownership record for
the function); the two verdict files are adequacy_verdicts.py's (a proved range on a path the
kernel read the same off the function's tree; an access a rule accepts, read the same off the
tree); <whole.tsv> is whole_verdicts.py's (label, function, writes, verdict).

An access is counted in the FIRST of these it reaches:

  no premise about the heap
      paths, a block the path allocated      the path rule's range lies in the payload of a block
                                             an allocation on the path returned
                                             (GuardPathAdequate.v's `adequate_same`)
      constant addresses                     the address is a constant below the heap's start
      header words, an allocation's          one of the three header words of what an allocation
                                             on the path returned (GuardRulesAdequate.v)
  under a premise about the heap
      paths, a length word                   the range lies under a length word the access itself
                                             finds in memory: that the word is the block's length
                                             is the premise
      header words, a local never assigned   a header word at the address the function was entered
                                             with in a local it never assigns: that the address is
                                             a live block's is the premise
      fields under their tag test            a variant's field read under the test of its tag

NOT counted, and printed apart: a header word through a local the function assigns (the rule
accepts a position; it is not a statement about a block's header), a range under a length word
of an EARLIER memory (carried to the access by a script), an access the kernel was asked about
and did not answer in time, and every access nothing was asked of. The proven routines' bodies
are not set apart here: their proofs are about another footing (the parts' own model), and an
access inside one counts only if a statement above was checked for it.

For the stores, besides: how many sit in a function with a closed theorem about the whole
function (`theorem` / `theorem-args` in <whole.tsv>).
"""
import collections
import os
import sys

FREE = ("paths, a block the path allocated", "constant addresses", "header words, an allocation's")
PREM = ("paths, a length word", "header words, a local never assigned", "fields under their tag test")
APART = ("header words through a local the function assigns", "paths, a length word of an earlier memory",
         "asked, not answered in time", "asked, not accepted or not read the same")


def rows(path):
    if not os.path.exists(path):
        print(f"   missing: {path}")
        return []
    return [l.rstrip("\n").split("\t") for l in open(path, encoding="utf-8") if l.strip()]


def pct(a, b):
    return f"{100.0 * a / b:.1f}%" if b else "-"


def main():
    adq, ranges_path, rules_path, whole_path = sys.argv[1:5]
    acc = {}
    unread = 0
    for t in rows(f"{adq}/accesses.tsv"):
        if len(t) != 5:
            continue
        if t[3] == "unread":
            unread += 1
            continue
        acc[(t[0], t[1], t[2])] = (t[3], t[4])
    if not acc:
        print("== every load and store once: no listing (accesses.tsv)")
        return
    has = collections.defaultdict(set)
    for t in rows(ranges_path):
        if len(t) != 4:
            continue
        key = (t[0], t[1], t[2])
        if t[3] == "a block the path allocated":
            has[key].add(FREE[0])
        elif t[3] == "a length word in the memory the access finds":
            has[key].add(PREM[0])
        elif t[3] == "a length word in an earlier memory":
            has[key].add(APART[1])
    for t in rows(rules_path):
        if len(t) != 6:
            continue
        key, rule, v, base = (t[0], t[1], t[2]), t[3], t[4], t[5]
        if v == "same":
            if rule == "static":
                has[key].add(FREE[1])
            elif rule == "tag":
                has[key].add(PREM[2])
            elif rule == "header":
                has[key].add(FREE[2] if base == "alloc" else PREM[1] if base == "fixed" else APART[0])
        elif v in ("out of time", "out of memory", "no answer"):
            has[key].add(APART[2])
        else:
            has[key].add(APART[3])
    closed = set()
    for t in rows(whole_path):
        if len(t) >= 4 and t[3] in ("theorem", "theorem-args"):
            closed.add((t[0], t[1]))
    outside = sum(1 for k in has if k not in acc)
    cols = ("recorded", "other", "untold")
    n = collections.Counter()
    tier = collections.defaultdict(collections.Counter)
    holds = collections.defaultdict(collections.Counter)
    apart = collections.Counter()
    stores = collections.defaultdict(collections.Counter)
    for key, (what, col) in acc.items():
        n[col] += 1
        h = has.get(key, ())
        if any(x in h for x in FREE):
            t = "free"
        elif any(x in h for x in PREM):
            t = "premise"
        else:
            t = "none"
            for x in APART:
                if x in h:
                    apart[x] += 1
                    break
        tier[t][col] += 1
        for x in h:
            if x in FREE or x in PREM:
                holds[x][col] += 1
        if what == "store":
            stores["all"][col] += 1
            if (key[0], key[1]) in closed:
                stores["closed"][col] += 1
                if t != "none":
                    stores["both"][col] += 1
            if t != "none":
                stores["access"][col] += 1
    total = sum(n.values())
    mods = len({k[0] for k in acc})

    def line(name, c):
        s = sum(c.values())
        return (f"   {name:<62}{s:>8} {pct(s, total):>7}   {c['recorded']:>8} {pct(c['recorded'], n['recorded']):>7}"
                f"   {c['other']:>8} {pct(c['other'], n['other']):>7}")

    print(f"== every load and store once: {total} in {mods} module(s)"
          + (f" ({n['untold']} in a module with no anchor file)" if n["untold"] else "")
          + (f"; {unread} function(s) not read" if unread else ""))
    print(f"   {'':<62}{'all':>8} {'':>7}   {'recorded':>8} {'':>7}   {'other':>8}")
    print(line("all", n))
    both = collections.Counter()
    for c in cols:
        both[c] = tier["free"][c] + tier["premise"][c]
    print(line("a theorem about every run, checked for that access", both))
    print(line("   no premise about the heap", tier["free"]))
    for x in FREE:
        print(line("      " + x, holds[x]))
    print(line("   under a premise about the heap, and none of those", tier["premise"]))
    for x in PREM:
        print(line("      " + x, holds[x]))
    print(line("none", tier["none"]))
    print("   (an access may be in more than one of the indented kinds; `recorded`: its function has an ownership")
    print("    record; `other`: the runtime's routines and every other function. A percentage is of its own column.)")
    print("   of the accesses with none: " + "; ".join(f"{x} {apart[x]}" for x in APART)
          + f"; nothing asked {sum(tier['none'].values()) - sum(apart.values())}")
    if outside:
        print(f"   statements about an instruction that is no load or store of the listing: {outside}")
    s = stores
    sa = sum(s["all"].values())
    print(f"== the stores among them: {sa}; in a function with a closed theorem about the whole function "
          f"{sum(s['closed'].values())} ({pct(sum(s['closed'].values()), sa)}); with a theorem checked for the store itself "
          f"{sum(s['access'].values())} ({pct(sum(s['access'].values()), sa)}); with both {sum(s['both'].values())}")
    print(f"   in a function with an ownership record: {s['all']['recorded']} store(s); closed theorem "
          f"{s['closed']['recorded']} ({pct(s['closed']['recorded'], s['all']['recorded'])}); the store itself "
          f"{s['access']['recorded']} ({pct(s['access']['recorded'], s['all']['recorded'])})")


if __name__ == "__main__":
    main()
