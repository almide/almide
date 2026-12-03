#!/usr/bin/env python3
"""Sum what the kernel answered to call_goals.py's statements.

    call_verdicts.py <call dir>

Reads <call dir>/index.tsv (CW_<n>, label, PV_<n>), <call dir>/CW_<n>.log and .rc ("<exit> <seconds>").

A statement COUNTS when it compiled (the kernel computed the list, checked the equation and typed the
theorem applied to it), `Print Assumptions closed` answered "Closed under the global context", and the list
was read. Every number below is a sum over those statements of what the kernel printed. The tool adds; it
runs nothing and classifies nothing (it reads, of each function of the list, whether the module exports it:
the list of the exports is the kernel's own print).

CALL_SHARD=<i>/<n> in the environment: the statements whose number does not leave i when divided by n were
another job's; they are counted so and are in no sum (scripts/probe-kinds.sh asked this job's alone).

Exit 1: a statement that compiled stands on an assumption or printed no list; more functions of a module ran
than its first test let through (two numbers of one statement at odds); or statements were asked and none
answered.
"""
import collections
import os
import re
import sys

LIST = re.compile(r"=\(1046,\[(.*?)\],\((\d+),(\d+)\),\[([0-9;]*)\]\):")
ITEM = re.compile(r"\((\d+),\((\d+),(\d+),(\d+)\)\)")
# proofs/GuardPartCallCount.v's `call_counts_of`: of each function that ran, five numbers
COUNTS = re.compile(r"=\(1047,\[(.*?)\]\):")
COUNT = re.compile(r"\((\d+),\((\d+),(\d+),(\d+),(\d+),(\d+)\)\)")


def main():
    call = sys.argv[1]
    tot = collections.Counter()
    bad, odd, slow, some, named_fns = [], [], [], [], []
    try:
        rows = [line.rstrip("\n").split("\t") for line in open(f"{call}/index.tsv", encoding="utf-8")]
    except OSError:
        rows = []
    part = os.environ.get("CALL_SHARD", "")
    this, parts = (int(x) for x in part.split("/")) if part else (0, 1)
    only = os.environ.get("CALL_LABELS", "")
    for goal, label, _pv in rows:
        if int(goal.split("_")[1]) % parts != this:
            tot["another job's"] += 1
            continue
        if only and not re.search(only, label):
            tot["not chosen"] += 1
            continue
        tot["asked"] += 1
        try:
            rc, secs = open(f"{call}/{goal}.rc", encoding="utf-8").read().split()
        except (OSError, ValueError):
            tot["not answered"] += 1
            continue
        tot["seconds"] += int(secs)
        slow.append((int(secs), goal, rc))
        if rc != "0":
            tot["not answered"] += 1
            tot[f"exit {rc}"] += 1
            continue
        raw = open(f"{call}/{goal}.log", encoding="utf-8", errors="replace").read()
        got = LIST.search(re.sub(r"\s+|%nat", "", raw))
        if "Axioms:" in raw or raw.count("Closed under the global context") != 1 or not got:
            bad.append((goal, label))
            continue
        items = ITEM.findall(got.group(1))
        if ITEM.sub("", got.group(1)).strip(";") != "":
            bad.append((goal, label))
            continue
        ex = {int(x) for x in got.group(4).split(";") if x}
        let, let_ex = int(got.group(2)), int(got.group(3))
        tot["answered"] += 1
        tot["let through"] += let
        tot["let through exported"] += let_ex
        tot["modules one let through"] += let > 0
        tot["ran"] += len(items)
        tot["ran exported"] += sum(1 for f, _c, _i, _a in items if int(f) in ex)
        tot["ran, a call met"] += sum(1 for _f, c, _i, _a in items if int(c) > 0)
        tot["ran exported, a call met"] += sum(1 for f, c, _i, _a in items if int(c) > 0 and int(f) in ex)
        tot["calls met"] += sum(int(c) for _f, c, _i, _a in items)
        tot["reference calls met"] += sum(int(i) for _f, _c, i, _a in items)
        tot["allocator calls met"] += sum(int(a) for _f, _c, _i, a in items)
        tot["modules one ran"] += len(items) > 0
        cnt = COUNTS.search(re.sub(r"\s+|%nat", "", raw))
        if cnt:
            rows5 = COUNT.findall(cnt.group(1))
            tot["counted"] += len(rows5)
            for f, c, named, pars, low, inner in rows5:
                tot["count calls"] += int(c)
                tot["count calls named"] += int(named)
                tot["count fns named"] += int(named) > 0
                tot["count pars"] += int(pars)
                tot["count pars low"] += int(low)
                tot["count inner incs"] += int(inner)
                tot["count fns inner incs"] += int(inner) > 0
                if int(named) > 0:
                    named_fns.append((goal, label, f, c, named, pars, low, inner))
        if items:
            some.append((len(items), goal, label))
        if len(items) > let:
            odd.append((goal, label, len(items), let))
    print("== A CALLER'S EXECUTION THROUGH ITS CALLEES, COMPUTED (proofs/GuardPartCallRun.v's `call_runs` and "
          "`call_runs_closed`, of proofs/GuardPartTrailCall.v's `own_call_chain`; scripts/probe-yardstick/call_goals.py, "
          "call_verdicts.py)")
    if only:
        print(f"   ONLY THE MODULES WHOSE NAME MATCHES /{only}/ WERE ASKED: {tot['not chosen']} statement(s) were not, and "
              f"are in no sum below")
    if parts > 1:
        others = tot["another job's"]
        print(f"   THIS IS JOB {this} OF {parts}: {others} statement(s) were another job's and are in no sum below")
    print(f"   statements asked {tot['asked']} (one per module whose statement of the fifth rule states a proposition); "
          f"COUNTED {tot['answered']} (compiled, the list read, `Print Assumptions closed`: Closed under the global "
          f"context); not answered {tot['not answered']}"
          + "".join(f"; {n_}: {c}" for n_, c in sorted(tot.items()) if n_.startswith("exit "))
          + f"; compiled but NOT COUNTED (an assumption printed, or no list) {len(bad)}; kernel seconds {tot['seconds']}")
    for goal, label in bad[:12]:
        print(f"      !! {goal} ({label})")
    print(f"   THE FIRST TEST (of the tree alone; nothing rests on it): listed functions whose tree asks no "
          f"`memory.grow`, writes only into blocks of a constant size (or sets a global other than the frontier's) "
          f"and holds a call of a function that is none of the allocator, a function that only reads, a reference "
          f"routine: {tot['let through']} ({tot['let through exported']} exported), in "
          f"{tot['modules one let through']} module(s)")
    print(f"   THE EXECUTION, of each of those: from the state the module starts in, THE MODULE'S OWN ALLOCATOR is run "
          f"for a block of 16 bytes (a step of the chain; its premises computed at that state), and the function is "
          f"entered WITH THE POINTER IT ANSWERED IN EVERY PARAMETER, every other local 0. The kernel computed that the "
          f"tree is of the shape `own_call` -- every function it calls beyond the allocator, the functions that only "
          f"read and the reference routines is of the shape `own_ref`, and the fifth rule's analysis gives every "
          f"operand such a function's entry condition names a parameter of the caller or a constant --, that every "
          f"constant so named lies under every reference routine's floor, and that the module's own execution of the "
          f"function ENDS IN A STATE with the allocator's premises and the count word's holding at each call IN THE "
          f"CALLER'S TREE AND IN EACH CALLED FUNCTION'S OWN EXECUTION, for {tot['ran']} function(s), "
          f"{tot['ran exported']} of them exported, in {tot['modules one ran']} module(s); MODULES WHERE MORE RAN THAN "
          f"THE FIRST TEST LET THROUGH: {len(odd)}")
    for goal, label, a, b in odd[:12]:
        print(f"      !! {goal} ({label}): {a} ran, {b} let through")
    print(f"      Of each, with no premise left (the theorem applied to the list the kernel computed): the state it ends "
          f"in is one the chain comes to from the module's start, and the heap's invariant holds in it. NO PREMISE "
          f"WAS ASKED OF THE STATE A CALLED FUNCTION IS ENTERED IN: the theorem derives it at the call. "
          f"{tot['ran, a call met']} of the {tot['ran']} execution(s) ({tot['ran exported, a call met']} of the "
          f"exported) CAME TO ONE OR MORE CALLS of such a function ({tot['calls met']} call(s) in all); the callers' "
          f"own trees came to {tot['reference calls met']} call(s) of a reference routine and "
          f"{tot['allocator calls met']} call(s) of the allocator")
    print("      NOT SAID: that a caller of the module hands the function such a pointer (the execution is one the "
          "statement builds: an allocation, then the call -- a parameter that is no pointer holds the pointer here "
          "too); anything of another execution of the function; that an engine runs it so (the execution is the "
          "model's); anything of a called function that itself calls a function of the shape (two levels, not more); "
          "that a function that did not run so has no such execution")
    if tot["counted"] or tot["ran"]:
        print(f"      WHAT THOSE EXECUTIONS CAME TO (proofs/GuardPartCallCount.v's `call_counts_of`: NUMBERS, nothing is "
              f"proved of them), of {tot['counted']} of the {tot['ran']} function(s): calls of a function of the list "
              f"{tot['count calls']}; OF THOSE, CALLS WHOSE CALLED FUNCTION'S ENTRY CONDITION NAMES ONE PARAMETER OR MORE "
              f"{tot['count calls named']} (functions with one such call or more: {tot['count fns named']}) -- at the "
              f"others the condition names nothing and the derivation at the call derives nothing; the parameters so "
              f"named, over those calls: {tot['count pars']}, of them handed a pointer UNDER EVERY FLOOR "
              f"{tot['count pars low']} (the others: by the theorem's conclusion the pointers of live objects of the "
              f"caller's list); calls of a reference routine INSIDE the called functions' own executions "
              f"{tot['count inner incs']} (functions with one or more: {tot['count fns inner incs']})")
        for goal, label, f, c, named, pars, low, inner in named_fns[:40]:
            print(f"         {goal} ({label}) function {f}: calls {c}, with a named parameter {named}, parameters {pars} "
                  f"(under the floors {low}), reference calls inside {inner}")
    some.sort(reverse=True)
    print("   modules with such a function (the most first): " + "; ".join(f"{g} ({lab}) {k}" for k, g, lab in some[:60]))
    slow.sort(reverse=True)
    print("   slowest: " + "; ".join(f"{g} {s} s (exit {rc})" for s, g, rc in slow[:5]))
    none = tot["asked"] > 0 and tot["answered"] == 0
    if none:
        print("   !! NO STATEMENT WAS ANSWERED: the sums above are of nothing")
    return 1 if bad or odd or none else 0


if __name__ == "__main__":
    sys.exit(main())
