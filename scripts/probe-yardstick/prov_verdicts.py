#!/usr/bin/env python3
"""What the kernel answered to prov_goals.py's statements.

  prov_verdicts.py <dir>

Reads <dir>/index.tsv, and per module <dir>/PV_<number>.rc (the compiler's exit code) and
<dir>/PV_<number>.log (what it printed). A module counts when its file compiled to the end
(exit code 0): then `sums` and every `c_<k>` were accepted, and each printed

  (k, [bytes: no source], [bytes: parameters only], [bytes: allocations only],
      [bytes: a parameter or an allocation], [bytes: allocations of a known size only])

lists accesses the accepted `c_<k>` names. Writes <dir>/acc.tsv, one row per such access:

  PV_<number>  <label>  <position>  <instruction>  N | P | F | M | S | C | X  n | c | ?  l | -

(the sixth column is prov_goals.py's reading of the body: `n` when no call of anything but the
allocator can run before the access in a run of the body, `c` otherwise, `?` when it wrote none;
the seventh is `l` when the kernel listed the entry among those whose every source is a
constant of 48 or less)

  N  no source: the statement says the run never stands there
  P  what one of the function's locals held at entry (the first twelve bytes past it)
  F  what a call of the allocator left before the run came there (the first twelve bytes past it)
  M  one or the other (the first twelve bytes past it)
  S  what a call of the allocator with the constant `n` on top of its stack left in the
     execution, the access within twelve and `n` bytes past it (every source of the entry)
  C  a constant, the access ending at or below the heap's start (every source of the entry)
  X  such a constant or what a call of the allocator left (within what each allows)
  (M: a local as it was at entry AMONG the sources, whatever the others)

the shape yard_sum.py reads every rule's answers in. An access of the index the kernel listed in
no list is not written: nothing was said of it.
"""
import collections
import glob
import os
import re
import sys

OUT_OF_TIME = {"124", "137", "142"}
LIST = r"(\[[^\]]*\]|nil)"
# A row stands alone (`= (k, ...)`) or in the one list a closed statement prints
# (`[(k, ...); (k, ...)]`). The printer breaks lines where it likes (after a `(` too), so the
# text is matched with ALL its white space taken out; and the rows read are counted against the
# functions the statement was asked about, so a row this does not read is named, not lost.
ROW = re.compile(r"\((\d+)," + ",".join([LIST] * 7) + r"\)")
# an earlier form of the statements printed five lists (no constants): read when no row has seven
ROW5 = re.compile(r"\((\d+)," + ",".join([LIST] * 5) + r"\)")
SIZES = re.compile(r"=\((\d+)%nat,(\d+)%nat\)")
# `Print trees_read.`: (bodies the kernel reads a tree for, bodies the code section holds)
TREES = re.compile(r"trees_read=\((\d+)%nat,(\d+)%nat\)")
# (k, 48, bytes): the constants-only entries whose every constant is 48 or less
LOW = re.compile(r"\((\d+),48," + LIST + r"\)")


def nums(s):
    return [int(x) for x in re.findall(r"\d+", s)]


def main():
    d = sys.argv[1]
    where = collections.defaultdict(dict)       # goal -> (position, byte) -> instruction
    label_of = {}
    for line in open(f"{d}/index.tsv", encoding="utf-8"):
        t = line.split()
        if len(t) == 5:
            where[t[0]][(int(t[2]), int(t[3]))] = int(t[4])
            label_of[t[0]] = t[1]
    # the script's reading of the bodies (prov_goals.py): can a call of anything but the
    # allocator run before the access
    calls = {}
    try:
        for line in open(f"{d}/calls.tsv", encoding="utf-8"):
            t = line.split()
            if len(t) == 4:
                calls[(t[0], int(t[1]), int(t[2]))] = t[3]
    except OSError:
        pass
    tot = collections.Counter()
    listed = sum(len(v) for v in where.values())
    goals = sorted(glob.glob(f"{d}/PV_*.v"))
    slow = []
    unread = []
    with open(f"{d}/acc.tsv", "w", encoding="utf-8") as acc:
        for p in goals:
            goal = os.path.basename(p)[:-2]
            try:
                t = open(f"{d}/{goal}.rc", encoding="utf-8").read().split()
                rc, secs = t[0], int(t[1]) if len(t) > 1 and t[1].isdigit() else 0
            except (OSError, IndexError):
                rc, secs = "98", 0
            slow.append((secs, goal, rc))
            if rc != "0":
                # 96: stopped for the memory it held; 95: not asked (a control of the shard failed);
                # 97: not reached; 98: no answer file (its shard was lost)
                tot["out of time" if rc in OUT_OF_TIME else "out of memory" if rc == "96"
                    else "no answer" if rc in ("95", "97", "98") else "not accepted"] += 1
                continue
            tot["accepted"] += 1
            try:
                text = "".join(open(f"{d}/{goal}.log", encoding="utf-8", errors="replace").read().split())
            except OSError:
                text = ""
            ms = SIZES.search(text)
            if ms:
                tot["functions with one result"] += int(ms.group(1))
                tot["summaries kept"] += int(ms.group(2))
            # `Check heap_ok.` prints the statement the file proved of the allocator's index and
            # of the heap's start (an earlier form stated the allocator alone: `alloc_ok`)
            if "stated:module_provwasm" in text:
                # ONE proposition (GuardProvClosed.v's `module_prov`): the lemma and the lists
                tot["allocator shown"] += 1
                tot["one proposition"] += 1
            elif "heap_ok:module_heapwasm" in text or "alloc_ok:is_allocatorwasm" in text:
                # An earlier form: the lemma beside the lists, not one proposition with them.
                # `module_prov_upto` is about `module_prov`: such a module's lists are not counted.
                tot["lemma beside, not counted"] += 1
                tot["no lemma"] += 1
                tot["rows asked"] += len({k for k, _byte in where[goal]})
                continue
            else:
                # The statement's lists read the allocator's index and the heap's start as given;
                # with no lemma tying them to the module, nothing of the lists is counted.
                tot["no lemma"] += 1
                tot["rows asked"] += len({k for k, _byte in where[goal]})
                continue
            mo = re.search(r"=\(7790,\[([^\]]*)\]\)", text)
            if mo:
                own = [int(x.replace("%nat", "")) for x in mo.group(1).split(";") if x]
                if len(own) == 6:
                    tot["own modules"] += 1
                    for name_, v in zip(("own listed", "own shape", "own store", "own call", "own exported",
                                         "own exported store"), own):
                        tot[name_] += v
                    tot["own modules with one"] += own[2] > 0
                    tot["own modules with an exported one"] += own[5] > 0
                else:
                    tot["own unread"] += 1
                mw = re.search(r"=\(7791,\[([^\]]*)\]\)", text)
                why = [int(x.replace("%nat", "")) for x in mw.group(1).split(";") if x] if mw else []
                if len(own) == 6 and len(why) == 36:
                    tot["why modules"] += 1
                    for k_, v in enumerate(why):
                        tot[f"why {k_}"] += v
                    # the two columns must tell the same of the shape: a statement where they do not is named
                    if (why[0] != own[2] or why[14] != own[5]
                            or why[28] != why[0] + why[11] + why[12] + why[13]
                            or why[29] != why[14] + why[25] + why[26] + why[27]):
                        tot["why at odds"] += 1
                elif len(own) == 6:
                    tot["why unread"] += 1
                mm = re.search(r"=\(7792,\[([^\]]*)\]\)", text)
                more = [int(x.replace("%nat", "")) for x in mm.group(1).split(";") if x] if mm else []
                if len(own) == 6 and len(more) == 11:
                    tot["more modules"] += 1
                    for k_ in (0, 1, 2, 3, 4, 5, 6, 10):
                        tot[f"more {k_}"] += more[k_]
                    for k_ in (7, 8, 9):
                        tot[f"more {k_}"] = max(tot[f"more {k_}"], more[k_])
                    # a function listed twice would be counted twice by the other columns
                    tot["more listed twice"] += more[0] != own[0]
                    # every function of the shape that holds a store has every list with a source, or is named
                    tot["more without a source"] += more[10] != own[2]
                elif len(own) == 6:
                    tot["more unread"] += 1
            else:
                tot["own unread"] += 1
            mt_ = TREES.search(text)
            if mt_:
                tot["trees"] += int(mt_.group(1))
                tot["bodies"] += int(mt_.group(2))
                tot["modules counted"] += 1
                if mt_.group(1) != mt_.group(2):
                    tot["modules with a body unread"] += 1
            asked_k = {k for k, _byte in where[goal]}
            read_k = set()
            low = {(int(mt.group(1)), byte) for mt in LOW.finditer(text) for byte in nums(mt.group(2))}
            for mt in (list(ROW.finditer(text)) or list(ROW5.finditer(text))):
                k = int(mt.group(1))
                read_k.add(k)
                for kind, s in zip("NPFMSCX", mt.groups()[1:]):
                    for byte in nums(s):
                        j = where[goal].get((k, byte))
                        if j is None:
                            tot["stray"] += 1
                            continue
                        acc.write(f"{goal}\t{label_of[goal]}\t{k}\t{j}\t{kind}\t{calls.get((goal, k, j), '?')}"
                                  f"\t{'l' if (k, byte) in low else '-'}\n")
                        tot[kind] += 1
                        if kind == "C" and (k, byte) in low:
                            tot["C low"] += 1
            tot["rows asked"] += len(asked_k)
            tot["rows read"] += len(read_k & asked_k)
            if asked_k - read_k:
                unread.append((goal, len(asked_k - read_k)))
    print(f"== where the address of a load or a store came from, over joins and through calls, and how far past it "
          f"the access reaches (proofs/GuardProv.v): {len(goals)} module statement(s)")
    print(f"   accepted {tot['accepted']}; not accepted {tot['not accepted']}; out of time {tot['out of time']}; "
          f"out of memory {tot['out of memory']}; no answer {tot['no answer']}")
    print(f"   in the accepted modules: {tot['functions with one result']} function(s) with one result, "
          f"{tot['summaries kept']} summary(ies) the kernel proposed and then checked")
    print(f"   the allocator's index shown to name the proven allocator's body and the heap's start to be its "
          f"frontier's (`module_heap`, a lemma of the same file): {tot['allocator shown']} of the {tot['accepted']} "
          f"accepted module(s); accepted with no such lemma, and so with NOTHING of their lists counted: {tot['no lemma']}")
    print(f"   (of those not counted, with the lemma BESIDE the lists and not one proposition with them: "
          f"{tot['lemma beside, not counted']})")
    print(f"   stated as ONE proposition with that lemma (`module_prov`), which `module_prov_upto` is about -- a run "
          f"that has COME TO a listed access, nothing asked of the call it may stand in or of later ones, and what "
          f"the allocator left was left BEFORE: {tot['one proposition']} of the {tot['accepted']} accepted module(s)")
    print(f"   bodies the kernel reads a tree for (`module_trees`), of the bodies the code sections hold: "
          f"{tot['trees']} of {tot['bodies']} in {tot['modules counted']} module(s) that printed it; modules with a "
          f"body it reads no tree for: {tot['modules with a body unread']} (a function with no tree is, to an "
          f"execution through the calls, a function not accounted for: a call of it is asked only to leave the "
          f"globals as they were)")
    print(f"   THE FUNCTIONS THAT STORE ONLY INTO WHAT THEY ALLOCATED (proofs/GuardPartOwnShape.v's `own_only`, computed "
          f"by the kernel of each module's bytes and of the lists its statement passed; in the {tot['one proposition']} "
          f"module(s) stated as one proposition, {tot['own modules']} printed it, {tot['own unread']} did not): functions "
          f"the lists are of {tot['own listed']}; of the shape {tot['own shape']}; of those, with a store "
          f"{tot['own store']}, with a call of the allocator {tot['own call']}, exported by their module "
          f"{tot['own exported']}, EXPORTED AND WITH A STORE {tot['own exported store']}; modules with one that has a "
          f"store {tot['own modules with one']}, with an exported one that has a store "
          f"{tot['own modules with an exported one']}")
    WHY = ("THE SHAPE", "a store the statement does not list", "a store listed with another source, or past the "
           "size asked", "a store into the head of a block allocated there", "a copy or a fill",
           "a `global.set` of the frontier's global", "a `memory.grow`", "a call through the table",
           "a call of a function without a tree (an import)",
           "a call of another function that does not only read (to a depth of eight calls)",
           "anything else the shape asks", "THE SHAPE BUT FOR calls of functions that only read",
           "THE SHAPE BUT FOR `global.set`s of globals other than the frontier's", "the shape but for both")
    print(f"   WHERE THE SHAPE FAILS (proofs/GuardPartOwnShape.v's `own_why`, computed on the same lists; of the "
          f"{tot['own modules']} module(s) that printed the counts above, {tot['why modules']} printed this, "
          f"{tot['why unread']} did not; statements where the two columns tell the shape differently: "
          f"{tot['why at odds']}): the listed functions that HOLD A STORE "
          f"{sum(tot[f'why {k_}'] for k_ in range(14))}, of them exported "
          f"{sum(tot[f'why {k_}'] for k_ in range(14, 28))}. By the FIRST thing that keeps each outside the shape, "
          "asked in this order (functions; exported ones): "
          + "; ".join(f"{WHY[k_]}: {tot[f'why {k_}']}; {tot[f'why {14 + k_}']}"
                      for k_ in (1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 0)))
    print(f"      of them, EVERY STORE INTO WHAT THE FUNCTION ALLOCATED (the first three questions pass): "
          f"{sum(tot[f'why {k_}'] for k_ in (0, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13))}; exported "
          f"{sum(tot[f'why {14 + k_}'] for k_ in (0, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13))}; and THE WIDER SHAPE "
          f"(`own_wide`, computed apart: the shape, or the shape but for calls of functions that only read and "
          f"`global.set`s of globals other than the frontier's): {tot['why 28']}; exported {tot['why 29']}")
    print(f"      and THROUGH CALLS OF FUNCTIONS OF THE WIDER SHAPE, one call deep (`comp_upto`: a function may also "
          f"call functions of that shape, and store into what a call of the allocator inside one of them left) -- "
          f"A COUNT NO THEOREM IS ABOUT: {tot['why 30']}; exported {tot['why 31']}")
    print(f"      THE DENOMINATORS, of the same modules: functions the kernel reads a tree for {tot['why 32']}; of them, "
          f"functions that ONLY READ, to a depth of eight calls (`reads_upto`: an execution of one leaves memory and the "
          f"globals as they were -- proofs/GuardPartLeaves.v's `tro_keeps`, through GuardPartTrailWide.v's "
          f"`reads_in_tro`) {tot['why 33']}; functions the modules export that have a tree {tot['why 34']}; of them, "
          f"that only read {tot['why 35']}, that hold a store {sum(tot[f'why {k_}'] for k_ in range(14, 28))} (above), "
          f"neither (no store of their own, and a write or a call that is not of a function that only reads) "
          f"{tot['why 34'] - tot['why 35'] - sum(tot[f'why {k_}'] for k_ in range(14, 28))} -- a function listed twice "
          f"is counted twice among those that hold a store, and a function that holds a store and is not listed is "
          f"among the last")
    print(f"      WHAT THE COUNTED FUNCTIONS ARE (`own_more`; {tot['more modules']} module(s) printed it, "
          f"{tot['more unread']} did not): the functions the lists are of, EACH ONCE: {tot['more 0']} (modules where "
          f"that is not the number the other columns count from, a function being listed twice: "
          f"{tot['more listed twice']}); THE STORES the trees of the listed functions hold {tot['more 1']}; of them, in "
          f"the functions of the shape {tot['more 2']}, in those of the wider shape {tot['more 3']}. Of the "
          f"{tot['own store']} function(s) of the shape that hold a store: a tree without a block, a loop or a branch "
          f"{tot['more 4']}; one call of the allocator {tot['more 5']}, two {tot['more 6']}, more "
          f"{tot['own store'] - tot['more 5'] - tot['more 6']}; the most stores in one {tot['more 7']}, the most "
          f"calls of the allocator in one {tot['more 8']}, the largest size asked {tot['more 9']} bytes (a size above "
          f"100000 prints as 100000); every list of the statement with a source {tot['more 10']} (modules where one "
          f"of them has a list without a source: {tot['more without a source']})")
    print("      what is proved of a function of the wider shape (proofs/GuardPartTrailWide.v's `own_wide_chain`): "
          "what `own_fun_chain` says of the shape, under the same premises (and the allocator's tree the one the "
          "heap's theorems are about: computed in the statements of the routines, not here)")
    print("      a count of shapes: the order of the questions is the tool's, and what a wider theorem would need of "
          "the functions under each is not measured by it")
    print(f"      what is proved of such a function (proofs/GuardPartTrail.v's `own_fun_chain`): the module's own "
          f"execution of it, entered at a state of the chain and ended in a state, under the allocator's premises at "
          f"each call, ends at a state of the chain. The theorem asks besides that the allocator's tree is the one the "
          f"heap's theorems are about (`alloc_shape`: computed in the statements of the routines, not here). The "
          f"lists are of the functions that hold a load or a store; a function without one is in no list")
    named = tot["N"] + tot["P"] + tot["F"] + tot["M"] + tot["S"] + tot["C"] + tot["X"]
    print(f"   loads and stores with a constant offset, as the script lists them: {listed}; "
          f"of those the accepted statements name {named}:")
    print(f"      {tot['P']:>8}  the first twelve bytes past what one of the function's locals held at entry")
    print(f"      {tot['F']:>8}  the first twelve bytes past what a call of the allocator left before the run came there")
    print(f"      {tot['M']:>8}  what one of the locals held at entry, or another of the sources (within what each allows)")
    print(f"      {tot['C']:>8}  a constant, the access ending at or below the heap's start "
          f"(of those, every constant 16 to 48, the access ending at or below 48: {tot['C low']}; a constant below "
          f"16, where the allocator's large list keeps its sentinel, or from 49 to 99, its free lists' table, is "
          f"never listed)")
    print(f"      {tot['X']:>8}  such a constant, or what a call of the allocator left (within what each allows)")
    print(f"      {tot['S']:>8}  within twelve and n bytes past what a call of the allocator with the constant n on "
          f"top of its stack left before the run came there")
    print(f"      {tot['N']:>8}  no source (the statement says the run never stands there)")
    print(f"   rows read from what the accepted statements printed: {tot['rows read']} of {tot['rows asked']} "
          f"function(s) asked about")
    if unread:
        print(f"   !! {sum(n for _, n in unread)} row(s) of {len(unread)} accepted module(s) NOT READ (their accesses are "
              f"counted nowhere: the reader's fault, not the kernel's): " + ", ".join(f"{g} {n}" for g, n in unread[:8]))
    if tot["stray"]:
        print(f"   !! {tot['stray']} access(es) the kernel listed at a byte the index does not have (not counted)")
    slow.sort(reverse=True)
    print("   slowest: " + "; ".join(f"{g} {s} s (exit {rc})" for s, g, rc in slow[:5]))
    bad = [(g, rc) for s, g, rc in slow if rc != "0"]
    for g, rc in sorted(bad)[:12]:
        print(f"   not counted: {g} ({label_of.get(g, '?')}), exit {rc}")


if __name__ == "__main__":
    main()
