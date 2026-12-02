#!/usr/bin/env python3
"""Sum what the kernel answered to run_goals.py's statements.

    run_verdicts.py <run dir> <prov dir>

Reads <run dir>/index.tsv (RV_<n>, label, PV_<n>), <run dir>/RV_<n>.log and .rc ("<exit> <seconds>"), and
<prov dir>/PV_<n>.log (the fifth rule's own column, to put the number beside what it counted).

A statement COUNTS when it compiled (the kernel computed the list, checked the equation and typed the
theorem applied to it), `Print Assumptions closed` answered "Closed under the global context", and the
list was read. Every number below is a sum over those statements of what the kernel printed. The tool
adds; it runs nothing and classifies nothing.

Exit 1: a statement that compiled stands on an assumption or printed no list; or more functions of a
module ran than its statement of the fifth rule counted of the shape (two statements at odds); or statements
were asked and none answered.
"""
import collections
import re
import sys

LIST = re.compile(r"=\(1040,\[(.*?)\],(\d+)(?:%nat)?\):")
ITEM = re.compile(r"\((\d+),\((\d+)(?:%nat)?,(\d+)(?:%nat)?,(true|false)\)\)")


def ints(s):
    return [int(x.replace("%nat", "")) for x in s.split(";") if x]




def main():
    run, prov = sys.argv[1], sys.argv[2]
    tot = collections.Counter()
    bad, odd, slow = [], [], []
    for line in open(f"{run}/index.tsv", encoding="utf-8"):
        goal, label, pv = line.rstrip("\n").split("\t")
        tot["asked"] += 1
        try:
            rc, secs = open(f"{run}/{goal}.rc", encoding="utf-8").read().split()
        except (OSError, ValueError):
            tot["not answered"] += 1
            continue
        tot["seconds"] += int(secs)
        slow.append((int(secs), goal, rc))
        if rc != "0":
            tot["not answered"] += 1
            tot[f"exit {rc}"] += 1
            continue
        raw = open(f"{run}/{goal}.log", encoding="utf-8", errors="replace").read()
        got = LIST.search(re.sub(r"\s+", "", raw))
        if "Axioms:" in raw or raw.count("Closed under the global context") != 2 or not got:
            bad.append((goal, label))
            continue
        items = ITEM.findall(got.group(1))
        # every entry of the list is read, or the statement is not counted
        if ITEM.sub("", got.group(1)).strip(";") != "":
            bad.append((goal, label))
            continue
        fs = [int(a) for a, _c, _w, _b in items]
        calls = [int(c) for _a, c, _w, _b in items]
        stores = [int(w) for _a, _c, w, _b in items]
        fits = [b == "true" for _a, _c, _w, b in items]
        tot["within"] += sum(fits)
        tot["stores of the trees within"] += sum(w for w, b in zip(stores, fits) if b)
        nexp = int(got.group(2))
        tot["answered"] += 1
        tot["exported"] += nexp
        tot["ran"] += len(fs)
        with_store = [i for i in range(len(fs)) if stores[i] > 0]
        tot["ran with a store"] += len(with_store)
        tot["within, with a store"] += sum(1 for i in with_store if fits[i])
        tot["ran, a call met"] += sum(1 for c in calls if c > 0)
        tot["ran with a store, a call met"] += sum(1 for i in with_store if calls[i] > 0)
        tot["calls met"] += sum(calls)
        tot["modules with one"] += bool(with_store)
        text = re.sub(r"\s+", "", open(f"{prov}/{pv}.log", encoding="utf-8", errors="replace").read())
        w = re.search(r"=\(7791,\[([^\]]*)\]\)", text)
        why = ints(w.group(1)) if w else []
        if len(why) == 36:
            tot["compared"] += 1
            tot["counted of the shape"] += why[29]
            tot["modules every one ran"] += len(with_store) == why[29]
            if len(with_store) > why[29]:
                odd.append((goal, label, len(with_store), why[29]))
    print("== AN EXECUTION OF EACH EXPORTED FUNCTION OF THE WIDER SHAPE, COMPUTED FROM THE MODULE'S START "
          "(proofs/GuardPartOwnRun.v's `own_runs` and `own_runs_closed`; scripts/probe-yardstick/run_goals.py, "
          "run_verdicts.py)")
    print(f"   statements asked {tot['asked']} (one per module whose statement of the fifth rule counted an exported "
          f"function of the wider shape that holds a store); COUNTED {tot['answered']} (compiled, the list read, "
          f"`Print Assumptions closed` and `Print Assumptions within`: Closed under the global context); not answered "
          f"{tot['not answered']}"
          + "".join(f"; {n_}: {c}" for n_, c in sorted(tot.items()) if n_.startswith("exit "))
          + f"; compiled but NOT COUNTED (an assumption printed, or no list) {len(bad)}; kernel seconds {tot['seconds']}")
    for goal, label in bad[:12]:
        print(f"      !! {goal} ({label})")
    print(f"   THE FUNCTIONS: the counted modules export {tot['exported']} function(s) (each once). The kernel computed "
          f"that the module's own execution of the function -- from the memory the module's data segments leave, "
          f"the globals its global section starts, the pages its memory section starts with, EVERY LOCAL 0 -- ENDS "
          f"IN A STATE with the allocator's premises holding at each of its calls of the allocator, the function "
          f"listed and of the wider shape, for {tot['ran']} of them; {tot['ran with a store']} of those HOLD A STORE. "
          f"Of each, with no premise left (the theorem applied to the list the kernel computed): the state it ends "
          f"in is one the chain comes to from the module's start, and the heap's invariant holds in it")
    print(f"      beside it, the fifth rule's own column of the {tot['compared']} module(s) compared: exported "
          f"functions of the wider shape that hold a store {tot['counted of the shape']} -- so "
          f"{tot['ran with a store']} of {tot['counted of the shape']} ran so; modules where every one did "
          f"{tot['modules every one ran']}, where one did {tot['modules with one']}; MODULES WHERE MORE RAN THAN "
          f"WERE COUNTED OF THE SHAPE: {len(odd)}")
    for goal, label, a, b in odd[:12]:
        print(f"      !! {goal} ({label}): {a} ran, {b} counted")
    print(f"      the executions came to {tot['calls met']} call(s) of the allocator in all; {tot['ran, a call met']} "
          f"of the {tot['ran']} came to one or more ({tot['ran with a store, a call met']} of the "
          f"{tot['ran with a store']} that hold a store)")
    print(f"      WHERE THE EXECUTION WRITES (proofs/GuardPartWithinRun.v's `own_runs_within`): the kernel computed that the "
          f"frontier the execution ENDS with is within the pages the module's memory section starts with, for "
          f"{tot['within']} of the {tot['ran']} ({tot['within, with a store']} of the {tot['ran with a store']} that "
          f"hold a store). Of each of those, with no premise left: EVERY STORE OF THE FUNCTION'S OWN TREE, in that "
          f"execution, writes its bytes from twelve past the heap's start to the end of those pages (the trees of "
          f"those functions hold {tot['stores of the trees within']} store(s); how many of them the execution came "
          f"to is not counted). Not said: anything of a load; of the stores inside the allocator's own run (what "
          f"its run leaves changed is known, not where each store went); of an engine's memory")
    print("      NOT SAID: that an engine runs the function so (the execution is the model's, whose memory is every "
          "address; the tests of scripts/probe-mod-follow.sh are what put the model against the engines); anything "
          "of another execution of the function (other arguments, another state than the module's start); that a "
          "function that did not run so has no execution that ends (with every argument 0 it trapped, ran out of "
          "the bounds, or a call of the allocator asked for more memory than the module starts with)")
    slow.sort(reverse=True)
    print("   slowest: " + "; ".join(f"{g} {s} s (exit {rc})" for s, g, rc in slow[:5]))
    none = tot["asked"] > 0 and tot["answered"] == 0
    if none:
        print("   !! NO STATEMENT WAS ANSWERED: the sums above are of nothing")
    return 1 if bad or odd or none else 0


if __name__ == "__main__":
    sys.exit(main())
