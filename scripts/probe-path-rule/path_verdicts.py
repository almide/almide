#!/usr/bin/env python3
"""Read the kernel's answers for paths, range by range.

  path_verdicts.py <goals dir> <ranges.tsv> [--timeout-code N]
  path_verdicts.py <goals dir> <ranges.tsv> --replay <name> <label>=<sha> <label>=<sha> <summary.tsv>

<goals dir> holds index.tsv (goal or `-` or `h`, label, function, instruction, kind,
signature, range, guess, events) from path_goals.py, nopath.tsv, and per goal `<goal>.rc`
(`<exit code> <seconds>`: 0 the statement's file compiled; the timeout code (124, or the one
given) it ran out of time; anything else it did not compile).

A statement against a block the path allocated (`F<k>`) stands on its own. A statement
against a length word (`L<local>.<v>`) is about the word as memory number v had it, so it
counts only when the word is CARRIED to the access: nothing but the allocator and stores and
bulk writes lies between (the cutter's events with a larger number), and every one of those
writes is itself a range that counts as proved (the largest set of ranges that supports
itself: when a write runs, every write before it lay in a block's payload, and the heap
model says a length word is not in any payload). A range is

  proved        one of its guesses is proved, and carried if it is about a length word.
                Its basis is `direct` when the statement is about the memory the access itself
                finds (a block the path allocated, or a length word with nothing the cutter
                lists after the memory it was read in), `carried` when this script carried it
                over an allocation or over writes proved to lie in payloads: that step is
                this script's and the heap model's, not the kernel's
  not carried   a guess is proved, but something between may have written the length word
  out of time   none is proved and one ran out of time
  no guess      the cutter named no block
  header        the access is a word in a block's first twelve bytes (not this rule's)
  not proved    otherwise

Writes one line per range to <ranges.tsv> (label, function, instruction, kind, signature,
range, verdict, the guess that counted or the guesses tried, seconds, basis) and prints totals
per label.

With --replay, the two labels must be `unpatched` and `defect`. The same access is found in
both modules by its function, kind, signature (the access and the eight instructions before
it) and range; a signature may occur several times (one per call site inlined). The rule
tells the modules apart when some signature occurs equally often in both, none of its ranges
ran out of time, and the kernel checked a proof for fewer of them in the defect module
(`proved` or `not carried`: what lies between is the cutter's reading, so a difference in
that alone is listed and not counted). When no signature does (a defect that changes the test
in front of an access changes the access's signature), the ranges are paired a second way:
a function whose ranges are of the same kinds in the same order in both modules has them
paired by that order, and the rule tells the modules apart when a range proved in the
unpatched module has a counterpart the kernel did not prove in the defect module. The verdict
line says which pairing it rests on.
"""
import collections
import re
import sys

LEN = re.compile(r"^L\d+\.(\d+)$")


def main():
    goals, out_path = sys.argv[1], sys.argv[2]
    rest = sys.argv[3:]
    timeout_code = "124"
    if "--timeout-code" in rest:
        timeout_code = rest[rest.index("--timeout-code") + 1]
    answer = {}

    def ask(goal):
        if goal not in answer:
            rc, secs = open(f"{goals}/{goal}.rc", encoding="utf-8").read().split()
            answer[goal] = ("proved" if rc == "0" else "out of time" if rc == timeout_code else "not proved", int(secs))
        return answer[goal]

    ranges, events = collections.OrderedDict(), {}
    for line in open(f"{goals}/index.tsv", encoding="utf-8"):
        goal, label, func, at, kind, sig, side, guess, evs = line.rstrip("\n").split("\t")
        key = (label, func, at, kind, sig, side)
        ranges.setdefault(key, []).append((goal, guess))
        events[key] = [] if evs == "-" else [(int(e.split(":")[0]), e.split(":")[1][0], e.split(":")[1][1:])
                                             for e in evs.split()]
    # what each proved guess needs: None when it stands on its own, else the writes between
    got = {}
    direct = set()      # (key, guess): the statement is about the memory the access itself finds
    for key, tries in ranges.items():
        if tries[0][0] in ("-", "h"):
            continue
        got[key] = []
        for goal, guess in tries:
            v, secs = ask(goal)
            need = None
            m = LEN.match(guess)
            if v == "proved" and m:
                later = [e for e in events[key] if e[0] > int(m.group(1))]
                need = "x" if any(tag == "x" for _, tag, _ in later) else {i for _, tag, i in later if tag == "w"}
                if not later:
                    direct.add((key, guess))
            elif v == "proved":
                direct.add((key, guess))
            got[key].append((guess, v, secs, need))
    written = collections.defaultdict(list)     # (label, function, instruction) -> its written ranges
    for key in ranges:
        if key[5] == "written":
            written[key[:3]].append(key)
    # The largest set that supports itself: when a write runs, every write before it lay in a
    # payload, so the length word its own statement read is still there (induction on time).
    cand = {(key, guess): need for key, gs in got.items() for guess, v, _, need in gs
            if v == "proved" and need != "x"}
    changed = True
    while changed:
        changed = False
        ok = {key for key, _ in cand}
        for (key, guess), need in list(cand.items()):
            if need is None:
                continue
            for i in need:
                ws = written[(key[0], key[1], i)]
                if not ws or not all(w in ok for w in ws):
                    del cand[(key, guess)]
                    changed = True
                    break
    solid = {}
    for key, gs in got.items():
        # a guess that needs no carrying is taken before one that does
        for want_direct in (True, False):
            for guess, _, _, _ in gs:
                if (key, guess) in cand and ((key, guess) in direct) == want_direct:
                    solid.setdefault(key, guess)
                    break
    out, totals = [], collections.defaultdict(collections.Counter)
    by_sig = collections.defaultdict(lambda: collections.defaultdict(list))
    for key, tries in ranges.items():
        label, func, at, kind, sig, side = key
        secs = 0
        basis = "-"
        if tries == [("-", "-")]:
            v, how = "no guess", "-"
        elif tries == [("h", "-")]:
            v, how = "header", "-"
        else:
            gs = got[key]
            secs = sum(x[2] for x in gs)
            if key in solid:
                v, how = "proved", solid[key]
                basis = "direct" if (key, solid[key]) in direct else "carried"
                totals[label][basis] += 1
            elif any(x[1] == "proved" for x in gs):
                v, how = "not carried", " ".join(x[0] for x in gs if x[1] == "proved")
            elif any(x[1] == "out of time" for x in gs):
                v, how = "out of time", " ".join(x[0] for x in gs)
            else:
                v, how = "not proved", " ".join(x[0] for x in gs)
        totals[label][v] += 1
        by_sig[label][(func, kind, sig, side)].append((at, v, how))
        out.append((label, func, at, kind, sig, side, v, how, str(secs), basis))
    with open(out_path, "w", encoding="utf-8") as f:
        for r in out:
            f.write("\t".join(r) + "\n")
    nopath = collections.Counter(line.split("\t")[0] for line in open(f"{goals}/nopath.tsv", encoding="utf-8"))
    VERDICTS = ("proved", "not carried", "not proved", "no guess", "header", "out of time")
    for label in list(totals) or sorted(nopath):
        t = totals[label]
        n = sum(t[v] for v in VERDICTS)
        print(f"{label}: {n} range(s): {t['proved']} proved ({t['direct']} about the memory the access finds, "
              f"{t['carried']} carried to it), {t['not carried']} proved but not carried, "
              f"{t['not proved']} not proved, {t['no guess']} with no guess, {t['header']} header word(s), "
              f"{t['out of time']} out of time; {nopath[label]} access(es) with no path")
    if "--replay" not in rest:
        return
    i = rest.index("--replay")
    replay = rest[i + 1]
    shas = dict(a.split("=", 1) for a in rest[i + 2:i + 4])
    summary_path = rest[i + 4]
    with open(summary_path, "a", encoding="utf-8") as f:
        for label in shas:
            t = totals[label]
            f.write(f"{replay}\t{label}\t{shas[label]}\t{sum(t[v] for v in VERDICTS)}\t{t['proved']}\t{t['not carried']}\t"
                    f"{t['not proved']}\t{t['no guess']}\t{t['header']}\t{t['out of time']}\t{nopath[label]}\n")
    base, bug = by_sig["unpatched"], by_sig["defect"]
    kernel = ("proved", "not carried")      # the kernel checked a proof of the statement
    lost, timed, uneven, carry = [], 0, 0, []
    for key in sorted(set(base) | set(bug)):
        b, d = base.get(key, []), bug.get(key, [])
        if len(b) != len(d):
            uneven += 1
            continue
        if any(v == "out of time" for _, v, _ in b + d):
            timed += 1
            continue
        nb, nd = sum(v in kernel for _, v, _ in b), sum(v in kernel for _, v, _ in d)
        if nd < nb:
            # the occurrences of one signature stand in the same order in both modules: the
            # ones lost are those whose counterpart by that order the kernel proved
            lost.append((key, len(b), nb, nd,
                         [(at, v, how, vb in kernel) for (_, vb, _), (at, v, how) in zip(b, d) if v not in kernel]))
        elif sum(v == "proved" for _, v, _ in d) < sum(v == "proved" for _, v, _ in b):
            carry.append(key)
    lost_goals, other_goals = [], []
    for key, n, nb, nd, bad in lost:
        func, kind, sig, side = key
        print(f"  function {func}, {kind} {sig}, bytes {side}: {n} occurrence(s); proved {nb} in the unpatched "
              f"module, {nd} in the defect module")
        for at, v, how, was in bad:
            goals_tried = [g for g, _ in ranges[("defect", func, at, kind, sig, side)]]
            if was:
                lost_goals += [g for g in goals_tried if g not in lost_goals]
            else:
                other_goals += [g for g in goals_tried if g not in other_goals]
            print(f"    defect module, instruction {at}: {v} ({how}; statement(s) {' '.join(goals_tried)}); its "
                  f"counterpart in the unpatched module is {'PROVED' if was else 'not proved either'}")
    # the statements of the defect module the kernel did not accept, for whoever wants to show
    # one of them FALSE (a state that passes the path's tests and leaves the range outside):
    # first the ones whose counterpart the kernel proved
    with open(out_path + ".lost", "w", encoding="utf-8") as f:
        for g in lost_goals + [g for g in other_goals if g not in lost_goals]:
            f.write(g + "\n")
    with open(out_path + ".lost-paired", "w", encoding="utf-8") as f:
        for g in lost_goals:
            f.write(g + "\n")
    for func, kind, sig, side in carry:
        print(f"  function {func}, {kind} {sig}, bytes {side}: as many statements proved in both modules, fewer "
              f"carried in the defect module (the cutter's reading of what lies between; not counted)")
    # A defect that changes the test in front of an access changes that access's signature
    # (it hashes the eight instructions before it), and then no signature pairs it. The second
    # pairing: a function whose ranges are of the same kinds in the same order in both modules
    # has them paired by that order.
    seq = {"unpatched": collections.defaultdict(list), "defect": collections.defaultdict(list)}
    for (label, func, at, kind, sig, side), _ in ranges.items():
        if label in seq:
            seq[label][func].append((int(at), kind, side, sig))
    by_key = {(r[0], r[1], r[2], r[3], r[5]): (r[6], r[7]) for r in out}     # label, func, at, kind, side
    order_lost, order_goals = [], []
    for func in sorted(set(seq["unpatched"]) & set(seq["defect"]), key=int):
        b, d = sorted(seq["unpatched"][func]), sorted(seq["defect"][func])
        if [(k, s) for _, k, s, _ in b] != [(k, s) for _, k, s, _ in d]:
            continue
        for (ab, kind, side, sb), (ad, _, _, sd) in zip(b, d):
            vb, _ = by_key[("unpatched", func, str(ab), kind, side)]
            vd, how = by_key[("defect", func, str(ad), kind, side)]
            if vb in kernel and vd not in kernel and vd != "out of time":
                order_lost.append((func, kind, side, ab, ad, vd, how, sb == sd))
                order_goals += [g for g, _ in ranges[("defect", func, str(ad), kind, sd, side)]
                                if g not in order_goals and g not in ("-", "h")]
    note = f"{uneven} signature(s) occur unequally often and {timed} have a range out of time (neither counted)"
    if order_lost and not lost:
        with open(out_path + ".lost", "w", encoding="utf-8") as f:
            for g in order_goals:
                f.write(g + "\n")
    if lost:
        print(f"VERDICT {replay}: the path rule tells them apart: {sum(x[2] - x[3] for x in lost)} range(s) of "
              f"{len(lost)} signature(s) proved in the unpatched module are not proved in the defect module; {note}")
    elif order_lost:
        for func, kind, side, ab, ad, vd, how, same in order_lost:
            print(f"  function {func}, {kind}, bytes {side}: instruction {ab} of the unpatched module is proved; its "
                  f"counterpart by order, instruction {ad} of the defect module, is {vd} ({how})")
        print(f"VERDICT {replay}: the path rule tells them apart, pairing by order: {len(order_lost)} range(s) proved in "
              f"the unpatched module have a counterpart (the same place in the same function's ranges, of the same "
              f"kinds in the same order) that is not proved in the defect module; {note}")
    else:
        tb, td = totals["unpatched"], totals["defect"]
        print(f"VERDICT {replay}: the path rule does not tell them apart (ranges proved: unpatched {tb['proved']} "
              f"of {sum(tb[v] for v in VERDICTS)}, defect {td['proved']} of {sum(td[v] for v in VERDICTS)}); {note}")


if __name__ == "__main__":
    main()
