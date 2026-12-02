#!/usr/bin/env python3
"""Sum what the kernel answered to ref_goals.py's statements.

    ref_verdicts.py <ref dir>

Reads <ref dir>/index.tsv (RW_<n>, label, PV_<n>, the trees of the shape `own_ref` the module's statement of
the kinds counted, and of them the exported), <ref dir>/RW_<n>.log and .rc ("<exit> <seconds>").

A statement COUNTS when it compiled (the kernel computed the list, checked the equation and typed the
theorem applied to it), `Print Assumptions closed` answered "Closed under the global context", and the list
was read. Every number below is a sum over those statements of what the kernel printed. The tool adds; it
runs nothing and classifies nothing (it reads, of each function of the list, whether the module exports it:
the list of the exports is the kernel's own print).

Exit 1: a statement that compiled stands on an assumption or printed no list; more functions of a module ran
than its statement of the kinds counted of the shape (two statements at odds); or statements were asked and
none answered.
"""
import collections
import re
import sys

LIST = re.compile(r"=\(1045,\[(.*?)\],\[([0-9;]*)\]\):")
ITEM = re.compile(r"\((\d+),\((\d+),(\d+)\)\)")


def main():
    ref = sys.argv[1]
    tot = collections.Counter()
    bad, odd, slow = [], [], []
    try:
        rows = [line.rstrip("\n").split("\t") for line in open(f"{ref}/index.tsv", encoding="utf-8")]
    except OSError:
        rows = []
    for goal, label, _pv, counted, counted_ex in rows:
        tot["asked"] += 1
        tot["counted"] += int(counted)
        tot["counted exported"] += int(counted_ex)
        try:
            rc, secs = open(f"{ref}/{goal}.rc", encoding="utf-8").read().split()
        except (OSError, ValueError):
            tot["not answered"] += 1
            continue
        tot["seconds"] += int(secs)
        slow.append((int(secs), goal, rc))
        if rc != "0":
            tot["not answered"] += 1
            tot[f"exit {rc}"] += 1
            continue
        raw = open(f"{ref}/{goal}.log", encoding="utf-8", errors="replace").read()
        got = LIST.search(re.sub(r"\s+|%nat", "", raw))
        if "Axioms:" in raw or raw.count("Closed under the global context") != 1 or not got:
            bad.append((goal, label))
            continue
        items = ITEM.findall(got.group(1))
        if ITEM.sub("", got.group(1)).strip(";") != "":
            bad.append((goal, label))
            continue
        ex = {int(x) for x in got.group(2).split(";") if x}
        tot["answered"] += 1
        tot["of the answered: counted"] += int(counted)
        tot["of the answered: counted exported"] += int(counted_ex)
        tot["ran"] += len(items)
        tot["ran exported"] += sum(1 for f, _c, _a in items if int(f) in ex)
        tot["ran, a call met"] += sum(1 for _f, c, _a in items if int(c) > 0)
        tot["reference calls met"] += sum(int(c) for _f, c, _a in items)
        tot["allocator calls met"] += sum(int(a) for _f, _c, a in items)
        tot["modules every one ran"] += len(items) == int(counted)
        if len(items) > int(counted):
            odd.append((goal, label, len(items), int(counted)))
    print("== AN EXECUTION THAT MEETS THE ENTRY CONDITION, COMPUTED (proofs/GuardPartRefRun.v's `ref_runs` and "
          "`ref_runs_closed`, of proofs/GuardPartTrailRef.v's `own_ref_chain`; scripts/probe-yardstick/ref_goals.py, "
          "ref_verdicts.py)")
    print(f"   statements asked {tot['asked']} (one per module whose statement of the kinds counted a tree of the shape "
          f"`own_ref` that is not of the wider shape: {tot['counted']} such tree(s), {tot['counted exported']} "
          f"exported); COUNTED {tot['answered']} (compiled, the list read, `Print Assumptions closed`: Closed under "
          f"the global context); not answered {tot['not answered']}"
          + "".join(f"; {n_}: {c}" for n_, c in sorted(tot.items()) if n_.startswith("exit "))
          + f"; compiled but NOT COUNTED (an assumption printed, or no list) {len(bad)}; kernel seconds {tot['seconds']}")
    for goal, label in bad[:12]:
        print(f"      !! {goal} ({label})")
    print(f"   THE EXECUTION, of each function the module's statement of the fifth rule lists whose tree holds a call "
          f"of the routine that takes a reference: from the state the module starts in, THE MODULE'S OWN ALLOCATOR "
          f"is run for a block of 16 bytes (a step of the chain; its premises computed at that state), and the "
          f"function is entered WITH THE POINTER IT ANSWERED IN EVERY PARAMETER, every other local 0. The kernel "
          f"computed that the tree is of the shape with the list the fifth rule's analysis gives its calls, and that "
          f"the module's own execution of the function ENDS IN A STATE with the allocator's premises holding at each "
          f"of its calls of the allocator and the count word below the largest at each of its calls of the "
          f"reference routine, for {tot['ran']} function(s), {tot['ran exported']} of them exported -- of the "
          f"{tot['of the answered: counted']} ({tot['of the answered: counted exported']} exported) the answered "
          f"modules' statements of the kinds counted; modules where every one did {tot['modules every one ran']}; "
          f"MODULES WHERE MORE RAN THAN WERE COUNTED: {len(odd)}")
    for goal, label, a, b in odd[:12]:
        print(f"      !! {goal} ({label}): {a} ran, {b} counted")
    print(f"      Of each, with no premise left (the theorem applied to the list the kernel computed): the state it ends "
          f"in is one the chain comes to from the module's start, and the heap's invariant holds in it. The "
          f"executions came to {tot['reference calls met']} call(s) of the reference routine ({tot['ran, a call met']} "
          f"of the {tot['ran']} came to one or more: in those the routine ran on a live object of the list) and "
          f"{tot['allocator calls met']} call(s) of the allocator")
    print("      NOT SAID: that a caller hands the function such a pointer (the execution is one the statement builds: "
          "an allocation, then the call -- a parameter that is no pointer holds the pointer here too); anything of "
          "another execution of the function; that an engine runs it so (the execution is the model's); that a "
          "function that did not run so has no execution that meets the condition")
    slow.sort(reverse=True)
    print("   slowest: " + "; ".join(f"{g} {s} s (exit {rc})" for s, g, rc in slow[:5]))
    none = tot["asked"] > 0 and tot["answered"] == 0
    if none:
        print("   !! NO STATEMENT WAS ANSWERED: the sums above are of nothing")
    return 1 if bad or odd or none else 0


if __name__ == "__main__":
    sys.exit(main())
