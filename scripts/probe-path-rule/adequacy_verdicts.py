#!/usr/bin/env python3
"""Read what the kernel printed for adequacy_goals.py's files, and put it beside the path
rule's own verdicts.

  adequacy_verdicts.py <adq dir> <ranges.tsv or -> <paths.tsv> [--timeout-code N]

<adq dir> holds index.tsv (label, function, instruction, first byte, access byte) and, per
module, <label>/F_<function>.adq (the `ADQ ...` lines the kernel's proof printed) and
<label>/F_<function>.rc (`<exit code> <seconds>`: 0 the file compiled, so every line it
printed stands on a proof its `Qed` checked again).

A path is

  same          the path read off the function's tree is the path the rule reads off the
                window's bytes (`same_reading`), the body is a tree (`tree_of`) and no two of
                its instructions start at one byte (`incb`): GuardPathAdequate.v's
                `adequate_same` is about every statement the rule proves of it
  unread        the tree gives no path here (a shape `walk` does not read)
  differs       the kernel could show neither: the two readings both exist and are not one
  not a tree    the function's body is not read as a tree
  not the module's bytes
                the kernel did not find the sections or this body in the module's own bytes
                (<label>/Mod.mod lacks `MOD sections` or `MOD <function> body`: GuardModule.v)
  out of time   the function's file did not finish
  out of memory the function's file was stopped for the memory it came to hold (exit code 96)
  no answer     the file did not compile, or printed nothing for this path

Writes one line per path to <paths.tsv> (label, function, instruction, verdict) and prints the
totals. With <ranges.tsv> (path_verdicts.py's), also: of the ranges the path rule proved, how
many lie on a path that is `same`.
"""
import collections
import os
import re
import sys

NOW = re.compile(r"now \(Some (\d+)")
LEN = re.compile(r"^L\d+\.(\d+)$")


def main():
    adq, ranges_path, out_path = sys.argv[1:4]
    rest = sys.argv[4:]
    timeout_code = "124"
    if "--timeout-code" in rest:
        timeout_code = rest[rest.index("--timeout-code") + 1]
    asked = [tuple(l.rstrip("\n").split("\t")[:3]) for l in open(f"{adq}/index.tsv", encoding="utf-8") if l.strip()]
    funcs = collections.OrderedDict()
    for label, func, _at in asked:
        funcs.setdefault((label, func), None)
    fstate, pstate, pnow, secs = {}, {}, {}, []
    for label, func in funcs:
        base = f"{adq}/{label}/F_{func}"
        if not os.path.exists(base + ".rc"):
            fstate[(label, func)] = "no answer"
            continue
        rc, sec = open(base + ".rc", encoding="utf-8").read().split()
        secs.append(int(sec))
        if rc == timeout_code:
            fstate[(label, func)] = "out of time"
            continue
        if rc == "96":
            fstate[(label, func)] = "out of memory"
            continue
        if rc != "0":
            fstate[(label, func)] = "no answer"
            continue
        read = apart = False
        if os.path.exists(base + ".adq"):
            for line in open(base + ".adq", encoding="utf-8"):
                t = line.split()
                if len(t) == 3 and t[0] == "ADQ" and t[1] == func:
                    read = read or t[2] == "read"
                    apart = apart or t[2] == "apart"
                elif len(t) == 4 and t[0] == "ADQ" and t[1] == func:
                    pstate[(label, func, t[2])] = t[3]
                elif len(t) >= 5 and t[0] == "ADQ" and t[1] == func and t[3] == "now":
                    m = NOW.search(line)
                    if m:
                        pnow[(label, func, t[2])] = m.group(1)
        fstate[(label, func)] = "ok" if read and apart else "not a tree"
    # The kernel's reading of the module's own bytes (<label>/Mod.mod): its sections are what
    # M.v holds, and this function's body is what B_<function>.v holds. Without both, what was
    # judged is not shown to be the module's.
    mods = {}
    for label in {l for l, _ in funcs}:
        said = set()
        path = f"{adq}/{label}/Mod.mod"
        if os.path.exists(path):
            for line in open(path, encoding="utf-8"):
                t = line.split()
                if t[:1] == ["MOD"]:
                    said.add(tuple(t[1:]))
        mods[label] = said
    for (label, func), st in list(fstate.items()):
        if st == "ok" and not (("sections",) in mods[label] and (func, "body") in mods[label]):
            fstate[(label, func)] = "not the module's bytes"
    verdict, rows = {}, []
    for label, func, at in asked:
        fs = fstate[(label, func)]
        if fs == "ok":
            v = pstate.get((label, func, at), "no answer")
            if v not in ("same", "unread", "differs"):
                v = "no answer"
        else:
            v = fs
        verdict[(label, func, at)] = v
        rows.append((label, func, at, v))
    with open(out_path, "w", encoding="utf-8") as f:
        for r in rows:
            f.write("\t".join(r) + "\n")
    order = ["same", "unread", "differs", "not a tree", "not the module's bytes", "out of time", "out of memory", "no answer"]
    fc = collections.Counter(fstate.values())
    pc = collections.Counter(v for *_k, v in rows)
    print(f"== adequacy: {len(mods)} module(s): the kernel reads its sections out of the module's own bytes in "
          f"{sum(1 for s in mods.values() if ('sections',) in s)}, and a function's body in "
          f"{sum(1 for s in mods.values() for t in s if t[1:] == ('body',))} function(s)")
    print(f"== adequacy: {len(funcs)} function(s) with a path in {len({l for l, _ in funcs})} module(s): "
          + "; ".join(f"{k} {fc[k]}" for k in ("ok", "not a tree", "not the module's bytes", "out of time",
                                               "out of memory", "no answer"))
          + (f"; slowest file {max(secs)} s, {sum(secs)} s in all" if secs else ""))
    n = len(rows)
    print(f"== adequacy: {n} path(s): " + "; ".join(f"{k} {pc[k]}" for k in order)
          + (f" (same: {100.0 * pc['same'] / n:.1f}%)" if n else ""))
    if ranges_path == "-":
        return
    by, kind, proved = collections.Counter(), collections.Counter(), 0
    acc_all, acc_same = set(), set()
    for line in open(ranges_path, encoding="utf-8"):
        t = line.rstrip("\n").split("\t")
        if len(t) < 8 or t[6] != "proved":
            continue
        proved += 1
        key = (t[0], t[1], t[2])
        v = verdict.get(key, "no answer")
        by[v] += 1
        acc_all.add(key)
        if v != "same":
            continue
        acc_same.add(key)
        # What the statement that counted is about, by the number the kernel printed.
        m = LEN.match(t[7])
        if t[7].startswith("F"):
            kind["a block the path allocated"] += 1
        elif m and key in pnow and m.group(1) == pnow[key]:
            kind["a length word in the memory the access finds"] += 1
        elif m and key in pnow:
            kind["a length word in an earlier memory"] += 1
        else:
            kind["not told"] += 1
    print(f"== of the {proved} range(s) the path rule proved: " + "; ".join(f"{k} {by[k]}" for k in order)
          + (f" (same: {100.0 * by['same'] / proved:.1f}%)" if proved else ""))
    print(f"== of the {len(acc_all)} access(es) with a proved range: {len(acc_same)} on a path that is same"
          + (f" ({100.0 * len(acc_same) / len(acc_all):.1f}%)" if acc_all else ""))
    print(f"== the {by['same']} proved range(s) on a path that is same, by what the statement is about: "
          + "; ".join(f"{k} {kind[k]}" for k in ("a block the path allocated", "a length word in the memory the access finds",
                                                 "a length word in an earlier memory", "not told")))
    print("   (the theorem says of the first two what the access itself finds; a length word in an earlier memory is"
          " carried to the access by path_verdicts.py and the heap model, not by a theorem)")


if __name__ == "__main__":
    main()
