#!/usr/bin/env python3
"""Totals of the theorems about sets of functions closed under calls (proofs/GuardSet.v and
proofs/GuardComposeArgs.v).

  set_verdicts.py <adq dir> [<out.tsv>]

Reads <adq dir>/calls.tsv (adequacy_goals.py: every function read, what it calls, how many
writing instructions it has) and, per module, what closed_set.py proposed and what the kernel
answered of it: S.* (`set_keeps`: no member's theorem names a local) and SA.* (`set_keeps_a`:
a member may write the twelve bytes at an address it was handed). A module's set counts only
when its file compiled, printed its line (`SET` / `SETA`), and `Print Assumptions` answered
`Closed under the global context` with no axiom: then the statement is a theorem of the
kernel. The members and their writing instructions are then counted from the .tsv; that the
list it gives is the list the theorem names is checked against the count the kernel printed.

<out.tsv>, when given: which set (S | SA), label, function, T | A | N, writing instructions,
whether it calls a member -- the members of the sets that are theorems."""
import collections
import os
import sys


def one(work, funcs, name, line, title, rows):
    tot = collections.Counter()
    why = collections.Counter()
    prem_mods, prem_callers = collections.Counter(), collections.Counter()
    sizes, seconds = [], 0
    for label in sorted(funcs):
        d = f"{work}/{label}"
        fs = funcs[label]
        tot["modules"] += 1
        tot["functions read"] += len(fs)
        tot["functions with a writing instruction"] += sum(1 for k, nw in fs.values() if nw > 0)
        tot["writing instructions"] += sum(nw for _k, nw in fs.values())
        if os.path.exists(f"{d}/{name}.why"):
            for raw in open(f"{d}/{name}.why", encoding="utf-8"):
                k, v = raw.rstrip("\n").split("\t")
                why[k[4:]] += int(v)
        if not os.path.exists(f"{d}/{name}.tsv"):
            tot["modules with no answer about a set"] += 1
            continue
        members = [raw.rstrip("\n").split("\t") for raw in open(f"{d}/{name}.tsv", encoding="utf-8") if raw.strip()]
        if not members:
            tot["modules with no set proposed"] += 1
            continue
        tot["modules with a set proposed"] += 1
        try:
            rc = open(f"{d}/{name}.rc", encoding="utf-8").read().split()
            adq = open(f"{d}/{name}.adq", encoding="utf-8").read().splitlines()
        except OSError:
            tot["sets with no answer"] += 1
            continue
        seconds += int(rc[1]) if len(rc) > 1 else 0
        sets = [a.split() for a in adq if a.startswith(line + " ")]
        if rc[:1] != ["0"] or len(sets) != 1 or "Closed under the global context" not in adq \
                or any(a.startswith("Axioms:") for a in adq):
            tot[f"sets not a theorem (exit {rc[0] if rc else '?'})"] += 1
            continue
        if int(sets[0][1]) != len(members):
            sys.exit(f"{d}: the kernel counted {sets[0][1]} member(s), {name}.tsv lists {len(members)}")
        tot["modules whose set is a theorem"] += 1
        sizes.append(len(members))
        if os.path.exists(f"{d}/{name}.prem"):
            for raw in open(f"{d}/{name}.prem", encoding="utf-8"):
                _c, what, ncall = raw.rstrip("\n").split("\t")
                prem_mods[what] += 1
                prem_callers[what] += int(ncall)
        for g, kind, nw, calling in members:
            tot["members"] += 1
            tot["members with a writing instruction"] += 1 if int(nw) > 0 else 0
            tot[f"members with a writing instruction, {kind}"] += 1 if int(nw) > 0 else 0
            tot["writing instructions in members"] += int(nw)
            tot["members that call a member"] += int(calling)
            tot["members with a writing instruction that call a member"] += 1 if int(nw) > 0 and calling == "1" else 0
            rows.append((name, label, g, kind, nw, calling))
    print(f"== {title}:")
    for k in ("modules", "modules with a set proposed", "modules whose set is a theorem", "modules with no set proposed",
              "modules with no answer about a set", "sets with no answer"):
        print(f"   {tot[k]:7d}  {k}")
    for k in sorted(k for k in tot if k.startswith("sets not a theorem")):
        print(f"   {tot[k]:7d}  {k}")

    def share(a, b):
        return f"{tot[a]} of {tot[b]}" + (f" ({100.0 * tot[a] / tot[b]:.1f}%)" if tot[b] else "")
    print(f"   members of the sets that are theorems: {share('members', 'functions read')} function(s) read")
    print(f"   ... with a writing instruction: {share('members with a writing instruction', 'functions with a writing instruction')}"
          f" (no local named {tot['members with a writing instruction, T']}, locals named {tot['members with a writing instruction, A']})")
    print(f"   ... their writing instructions: {share('writing instructions in members', 'writing instructions')}")
    print(f"   ... that call a member: {tot['members that call a member']}; with a writing instruction and calling a member: "
          f"{tot['members with a writing instruction that call a member']}")
    if sizes:
        sizes.sort()
        print(f"   set sizes: smallest {sizes[0]}, median {sizes[len(sizes) // 2]}, largest {sizes[-1]}; "
              f"{seconds} s of kernel time for the set theorems")
    if prem_mods:
        print("   the parts the theorems take a premise about at each call (the kernel computed each is an import, or")
        print("   decodes to the proven free routine; the import's NAME is the reader's reading, not in the theorem):")
        for k, v in prem_mods.most_common():
            print(f"   {v:7d}  module(s), called by {prem_callers[k]} member(s): {k}")
    print("   what a function with a closed theorem and a writing instruction calls that kept it out of its module's set")
    print("   (closed_set.py's reading, a count per caller and callee):")
    for k, v in why.most_common():
        print(f"   {v:7d}  {k}")


def main():
    work = sys.argv[1]
    out = sys.argv[2] if len(sys.argv) > 2 else None
    funcs = collections.defaultdict(dict)
    for raw in open(f"{work}/calls.tsv", encoding="utf-8"):
        t = raw.rstrip("\n").split("\t")
        if t[2] != "I":
            funcs[t[0]][int(t[1])] = (t[2], int(t[7]))
    rows = []
    one(work, funcs, "S", "SET",
        "sets of a module's functions closed under its calls, no member writing but what it allocated "
        "(proofs/GuardSet.v's `set_keeps`, one theorem a module)", rows)
    one(work, funcs, "SA", "SETA",
        "the same, a member may write the twelve bytes at an address it was handed "
        "(proofs/GuardComposeArgs.v's `set_keeps_a`, one theorem a module)", rows)
    one(work, funcs, "SP", "SETP",
        "the same, a member may besides call an import or the proven free routine, a premise at each such call "
        "(proofs/GuardParts.v's `set_keeps_parts`, one theorem a module)", rows)
    one(work, funcs, "SF", "SETF",
        "the same sets where a member calls the free routine, each such call a run of the routine's own tree off the "
        "large free list's path and no premise; the imports stay premises "
        "(proofs/GuardFreeSet.v's `set_keeps_f`, one theorem a module; a module none of whose members calls the routine "
        "has no set proposed here)", rows)
    one(work, funcs, "SR", "SETR",
        "the same, each call of the allocator too a run of the allocator's own tree that makes no call, grows no memory "
        "and enters no loop: no premise about either routine's code, the imports stay premises "
        "(proofs/GuardPartsRun.v's `set_keeps_p`, one theorem a module; `alloc_writes` is proved of each module's own "
        "allocator tree)", rows)
    if out:
        with open(out, "w", encoding="utf-8") as f:
            for r in rows:
                f.write("\t".join(r) + "\n")


if __name__ == "__main__":
    main()
