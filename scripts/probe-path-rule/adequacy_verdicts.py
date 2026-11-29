#!/usr/bin/env python3
"""Read what the kernel printed for adequacy_goals.py's files, and put it beside the path
rule's own verdicts.

  adequacy_verdicts.py <adq dir> <ranges.tsv or -> <paths.tsv> [--timeout-code N]

<adq dir> holds index.tsv (label, function, instruction, first byte, access byte, the file the
path is asked in) and, per module, <label>/<file>.adq (the `ADQ ...` lines the kernel's proof
printed), <label>/<file>.rc (`<exit code> <seconds>`: 0 the file compiled, so every line it
printed stands on a proof its `Qed` checked again) and <label>/Mod.mod (the `MOD ...` lines).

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
  out of time   the path's file did not finish
  out of memory the path's file was stopped for the memory it came to hold (exit code 96)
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
BAD = ("not a tree", "not the module's bytes", "out of time", "out of memory", "no answer")


def main():
    adq, ranges_path, out_path = sys.argv[1:4]
    rest = sys.argv[4:]
    timeout_code = "124"
    if "--timeout-code" in rest:
        timeout_code = rest[rest.index("--timeout-code") + 1]
    asked = [tuple(l.rstrip("\n").split("\t")) for l in open(f"{adq}/index.tsv", encoding="utf-8") if l.strip()]
    # What the header, tag and static rules were asked (label, function, id, rule, instruction,
    # first byte, access byte, file), when adequacy_goals.py was given their cut files.
    asked_rules = []
    if os.path.exists(f"{adq}/rules.tsv"):
        asked_rules = [tuple(l.rstrip("\n").split("\t")) for l in open(f"{adq}/rules.tsv", encoding="utf-8") if l.strip()]
    files = collections.OrderedDict()
    for label, func, _at, _a, _p, name in asked:
        files.setdefault((label, name), func)
    for label, func, _rid, _rule, _instr, _a, _p, name in asked_rules:
        files.setdefault((label, name), func)
    # The kernel's reading of the module's own bytes (<label>/Mod.mod): its sections are what
    # M.v holds, and a function's body is what B_<function>.v holds. Without both, what was
    # judged is not shown to be the module's.
    mods = {}
    for label in {l for l, _ in files}:
        said = set()
        path = f"{adq}/{label}/Mod.mod"
        if os.path.exists(path):
            for line in open(path, encoding="utf-8"):
                t = line.split()
                if t[:1] == ["MOD"]:
                    said.add(tuple(t[1:]))
        mods[label] = said
    fstate, pstate, pnow, rstate, secs = {}, {}, {}, {}, []
    bstate = {}
    for (label, name), func in files.items():
        base = f"{adq}/{label}/{name}"
        if not os.path.exists(base + ".rc"):
            fstate[(label, name)] = "no answer"
            continue
        rc, sec = open(base + ".rc", encoding="utf-8").read().split()
        secs.append(int(sec))
        if rc == timeout_code:
            fstate[(label, name)] = "out of time"
            continue
        if rc == "96":
            fstate[(label, name)] = "out of memory"
            continue
        if rc != "0":
            fstate[(label, name)] = "no answer"
            continue
        read = apart = False
        if os.path.exists(base + ".adq"):
            for line in open(base + ".adq", encoding="utf-8"):
                t = line.split()
                if len(t) == 4 and t[0] == "RULE" and t[1] == func:
                    rstate[(label, func, t[2])] = t[3]
                elif len(t) == 4 and t[0] == "BASE" and t[1] == func:
                    bstate[(label, func, t[2])] = t[3]
                elif len(t) == 3 and t[0] == "ADQ" and t[1] == func:
                    read = read or t[2] == "read"
                    apart = apart or t[2] == "apart"
                elif len(t) == 4 and t[0] == "ADQ" and t[1] == func:
                    pstate[(label, func, t[2])] = t[3]
                elif len(t) >= 5 and t[0] == "ADQ" and t[1] == func and t[3] == "now":
                    m = NOW.search(line)
                    if m:
                        pnow[(label, func, t[2])] = m.group(1)
        if not (read and apart):
            fstate[(label, name)] = "not a tree"
        elif not (("sections",) in mods[label] and (func, "body") in mods[label]):
            fstate[(label, name)] = "not the module's bytes"
        else:
            fstate[(label, name)] = "ok"
    verdict, rows = {}, []
    for label, func, at, _a, _p, name in asked:
        fs = fstate[(label, name)]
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
    # A function is ok when every file of its paths is; else by the first of its files that is not.
    funcs = collections.OrderedDict()
    for (label, name), func in files.items():
        st = fstate[(label, name)]
        if funcs.setdefault((label, func), st) == "ok":
            funcs[(label, func)] = st
    order = ["same", "unread", "differs"] + list(BAD)
    fc = collections.Counter(funcs.values())
    pc = collections.Counter(v for *_k, v in rows)
    print(f"== adequacy: {len(mods)} module(s): the kernel reads its sections out of the module's own bytes in "
          f"{sum(1 for s in mods.values() if ('sections',) in s)}, and a function's body in "
          f"{sum(1 for s in mods.values() for t in s if t[1:] == ('body',))} function(s)")
    print(f"== adequacy: {len(funcs)} function(s) asked about in {len(mods)} module(s), in {len(files)} file(s): "
          + "; ".join(f"{k} {fc[k]}" for k in ("ok",) + BAD)
          + (f"; slowest file {max(secs)} s, {sum(secs)} s in all" if secs else ""))
    n = len(rows)
    print(f"== adequacy: {n} path(s): " + "; ".join(f"{k} {pc[k]}" for k in order)
          + (f" (same: {100.0 * pc['same'] / n:.1f}%)" if n else ""))
    # The three rules whose theorem GuardRulesAdequate.v ties to a run of the function: an
    # access is `same` when the kernel accepts it by the rule AND reads its window the same off
    # the tree AND (the header rule) computes that an allocation the certificate names is one
    # the path made -- what the theorem asks; `not-made` without the last; `accepted` with only
    # the first.
    rc = collections.defaultdict(collections.Counter)
    # The header rule's accesses with what its theorem asks, by what the address is: the
    # value a local holds that the function NEVER ASSIGNS (`never_set`, computed by the
    # kernel on the tree: by GuardFunction.v's `local_kept` the address is then the one the
    # function was entered with in that local -- an argument, for a parameter); the value of
    # a local the function assigns (a block it loaded, was returned, or allocated earlier --
    # or a position it moves through a payload: the rule does not tell these apart, and this
    # is NOT a statement about a block's header); or what an allocation of the path returned.
    hb = collections.Counter()
    # One line per access a rule was asked about (label, function, instruction, rule, verdict,
    # and for the header rule what the address is), beside <paths.tsv>: access_sum.py reads it.
    rule_rows = []
    for label, func, rid, rule, instr, _a, _p, name in asked_rules:
        fs = fstate[(label, name)]
        v = rstate.get((label, func, rid), "no answer") if fs == "ok" else fs
        v = v if v in ("same", "not-made", "accepted", "refused") or v in BAD else "no answer"
        rc[rule][v] += 1
        base = "-"
        if rule == "header" and v == "same":
            base = bstate.get((label, func, rid), "alloc")
            hb[base] += 1
        rule_rows.append((label, func, instr, rule, v, base))
    with open(os.path.join(os.path.dirname(out_path) or ".", "rule-verdicts.tsv"), "w", encoding="utf-8") as f:
        for r in rule_rows:
            f.write("\t".join(r) + "\n")
    for rule in ("header", "tag", "static"):
        c = rc[rule]
        total, ok = sum(c.values()), c["same"] + c["not-made"] + c["accepted"]
        if total:
            print(f"== the {rule} rule: {total} access(es) asked; the kernel accepts {ok}; of those, with what the "
                  f"rule's theorem about a run asks {c['same']}" + (f" ({100.0 * c['same'] / ok:.1f}%)" if ok else "")
                  + f"; accepted, the two readings not shown one {c['accepted']}"
                  + (f"; accepted and read the same, the allocation not shown made by the path {c['not-made']}"
                     if rule == "header" else "")
                  + f"; refused {c['refused']}; " + "; ".join(f"{k} {c[k]}" for k in BAD))
    if sum(hb.values()):
        tot = sum(hb.values())
        print(f"== the header rule's {tot} access(es) with what its theorem asks, by what the address is: "
              f"a local the function never assigns {hb['fixed']} ({100.0 * hb['fixed'] / tot:.1f}%); "
              f"what an allocation of the path returned {hb['alloc']}; "
              f"a local the function assigns {hb['assigned']} ({100.0 * hb['assigned'] / tot:.1f}%: not a statement "
              "about a block's header)")
    if ranges_path == "-":
        return
    by, kind, proved = collections.Counter(), collections.Counter(), 0
    acc_all, acc_same = set(), set()
    # One line per proved range on a path that is same (label, function, instruction, what the
    # statement is about), beside <paths.tsv>: access_sum.py reads it.
    range_rows = []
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
            about = "a block the path allocated"
        elif m and key in pnow and m.group(1) == pnow[key]:
            about = "a length word in the memory the access finds"
        elif m and key in pnow:
            about = "a length word in an earlier memory"
        else:
            about = "not told"
        kind[about] += 1
        range_rows.append(key + (about,))
    with open(os.path.join(os.path.dirname(out_path) or ".", "range-verdicts.tsv"), "w", encoding="utf-8") as f:
        for r in range_rows:
            f.write("\t".join(r) + "\n")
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
