#!/usr/bin/env python3
"""Sum what the kernel answered to kind_goals.py's statements, and compare it with the two statements each
one requires.

    kind_verdicts.py <kind dir> <prov dir> [<part dir>]

Reads <kind dir>/index.tsv (KV_<n>, label, PV_<n>, PT_<m> | - | given), <kind dir>/KV_<n>.log and .rc
("<exit> <seconds>"), <prov dir>/PV_<n>.log and, with a <part dir>, <part dir>/PT_<m>.log.

Every number printed is a sum of what `own_kinds` (proofs/GuardPartOnce.v) answered, module by module. The
tool adds; it classifies nothing. It COMPARES, per module, numbers two statements both give:
  - the functions `fn_why` answers 9 for, and the functions that only read, with the fifth rule's statement
    (`own_why`, proofs/GuardPartOwnShape.v);
  - the trees of the code, the exported trees of the code and the stores of the code, with the routines'
    statement (`closed_with`, `leaves_with`), when there is one.
A module where two statements disagree is named and makes the exit code 1.
"""
import collections
import re
import sys

CLS = ("the shape's store (into a block the function allocated with a constant size, within it, twelve bytes or "
       "more past its address)",
       "the same, but LESS than twelve bytes past (a word of the block's head)",
       "listed, every source a parameter of the function",
       "listed, every source a call of the allocator, but one of no constant size, or the store past the size",
       "listed, every source a constant address",
       "listed, sources of more than one of those kinds",
       "listed without a source (the model's run never comes to it)",
       "NOT LISTED by the statement, in a function it lists",
       "in a function the statement does not list")


def nums(text, number, n):
    got = re.search(r"=\(%d,\[([^\]]*)\]\):" % number, text)
    if not got:
        return None
    v = [int(x.replace("%nat", "")) for x in got.group(1).split(";") if x]
    return v if len(v) == n else None


def read(path):
    try:
        return re.sub(r"\s+", "", open(path, encoding="utf-8", errors="replace").read())
    except OSError:
        return ""


def main():
    kind, prov = sys.argv[1], sys.argv[2]
    part = sys.argv[3] if len(sys.argv) > 3 else None
    tot = collections.Counter()
    k = [0] * 31
    cl = [0] * 5
    odd = []
    secs = 0
    for line in open(f"{kind}/index.tsv", encoding="utf-8"):
        goal, label, pv, how = line.rstrip("\n").split("\t")
        tot["asked"] += 1
        try:
            rc, s = open(f"{kind}/{goal}.rc", encoding="utf-8").read().split()
        except (OSError, ValueError):
            tot["not answered"] += 1
            continue
        secs += int(s)
        ktext = read(f"{kind}/{goal}.log")
        v = nums(ktext, 1039, 31)
        if rc != "0" or v is None:
            tot["not answered"] += 1
            tot[f"exit {rc}"] += 1
            continue
        tot["answered"] += 1
        tot[{"given": "given", "-": "lone"}.get(how, "both")] += 1
        so = re.search(r"=\(1041,(true|false)\)", ktext)
        tot["start asked"] += so is not None
        tot["start ok"] += so is not None and so.group(1) == "true"
        for i, x in enumerate(v):
            k[i] += x
        why = nums(read(f"{prov}/{pv}.log"), 7791, 36)
        bad = []
        if why is None:
            tot["no fifth-rule column"] += 1
        else:
            tot["compared prov"] += 1
            if sum(v[0:3]) != why[9] or sum(v[3:6]) != why[23]:
                bad.append("fn_why 9")
            if v[23] != why[33]:
                bad.append("readers")
        if v[23] != v[24]:
            bad.append("the two readers' lists")
        if part and how not in ("given", "-"):
            pt = read(f"{part}/{how}.log")
            closed, leaves = nums(pt, 1037, 5), nums(pt, 1036, 17)
            if closed is None or leaves is None:
                tot["no routine column"] += 1
            else:
                tot["compared part"] += 1
                for i, x in enumerate(closed):
                    cl[i] += x
                if v[15] != closed[0]:
                    bad.append("trees of the code")
                if v[20] != closed[3]:
                    bad.append("exported trees of the code")
                if sum(v[6:15]) != leaves[1]:
                    bad.append("stores of the code")
        if bad:
            odd.append((goal, label, bad))
    print("== THE FIFTH RULE'S LISTS AGAINST THE KINDS OF WHAT IS CALLED (proofs/GuardPartOnce.v's `own_kinds`, computed "
          "by the kernel of the lists its statement of the fifth rule holds and of the answers its statement of the "
          "routines holds; scripts/probe-yardstick/kind_goals.py, kind_verdicts.py)")
    print(f"   statements asked {tot['asked']}; answered {tot['answered']} (of a module with both statements "
          f"{tot['both']}; with no statement of the routines, asked with no routine of the five {tot['lone']}; "
          f"A PREVIEW with the tool's candidates for the five routines, not a kernel's answers {tot['given']}); not "
          f"answered {tot['not answered']}"
          + "".join(f"; {n_}: {c}" for n_, c in sorted(tot.items()) if n_.startswith("exit "))
          + f"; kernel seconds {secs}")
    print(f"   compared with the fifth rule's own column in {tot['compared prov']} module(s) "
          f"({tot['no fifth-rule column']} printed none), with the routines' own columns in "
          f"{tot['compared part']} ({tot['no routine column']} printed none); MODULES WHERE TWO "
          f"STATEMENTS DISAGREE: {len(odd)}")
    for goal, label, bad in odd[:12]:
        print(f"      !! {goal} ({label}): " + ", ".join(bad))
    print(f"   THE STORES OF THE CODE (the trees that are no routine's: the reading of the leaves' column), EACH STORE "
          f"ONCE, by what the fifth rule's statement says of its address: {sum(k[6:15])} store(s) in {k[15]} tree(s)")
    for i, name in enumerate(CLS):
        print(f"      {k[6 + i]:>8}  {name}")
    print(f"   THE TREES OF THE CODE: {k[15]}; of them, holding a store {k[16]} (listed by the statement {k[17]}); of "
          f"those, of the shape `own_only` {k[18]}, of the wider shape `own_wide` {k[19]} (the functions "
          f"proofs/GuardPartTrailWide.v's `own_wide_chain` is about)")
    if tot["compared part"]:
        print(f"      beside it, of the {tot['compared part']} module(s) compared: trees of the code "
              f"{cl[0]}; of them WITHOUT A STORE and every leaf of a kind the chain has a step for, to a depth of "
              f"eight calls {cl[1]} (`closed_with`: an upper bound, the steps of the routines have premises nothing "
              f"here reads); exported trees of the code {cl[3]}, of them so {cl[4]}")
    print(f"   THE EXPORTED TREES OF THE CODE (each once): {k[20]}; holding a store {k[21]}; of those, of the wider "
          f"shape {k[22]}")
    print(f"   THE LISTED FUNCTIONS THAT HOLD A STORE AND CALL ANOTHER FUNCTION THAT DOES NOT ONLY READ (`fn_why` 9; the "
          f"routines' own trees among them): {sum(k[0:3])}, exported {sum(k[3:6])}. By what those other functions "
          f"are (functions; exported ones): every one a body of the routine that gives a block up, of the one that "
          f"takes a reference, or of the free routine: {k[0]}; {k[3]}. Every one such a body or one of the five "
          f"routines, one of the five among them: {k[1]}; {k[4]}. ANOTHER FUNCTION OF THE CODE AMONG THEM: {k[2]}; "
          f"{k[5]}")
    print(f"   AN UPPER BOUND of what a theorem that follows calls of those routines could speak of (nothing is asked "
          f"of what the routines are handed; NO THEOREM IS ABOUT THESE): trees of the code that hold a store and "
          f"are of the wider shape when calls of the three bodies are allowed too {k[25]} (exported {k[27]}); with "
          f"the five routines too {k[26]} (exported {k[28]}) -- beside {k[19]} (exported {k[22]}) without")
    print(f"   functions that only read, to a depth of eight calls: {k[23]} by `reads_upto`, {k[24]} by `tro`")
    print(f"   THE ALLOCATOR THE FIFTH RULE'S STATEMENT NAMES is the function the heap's start is said of (the module's "
          f"start is a heap in the invariant with that function as its allocator: `start_ok`, computed here of the "
          f"same bytes and the same index): {tot['start ok']} of the {tot['start asked']} module(s) that printed it")
    print(f"   THE EXPORT SECTIONS: entries that name a function {k[29]}; the functions they name, each once {k[30]} "
          f"(entries that name a function another entry of the module names: {k[29] - k[30]})")
    return 1 if odd else 0


if __name__ == "__main__":
    sys.exit(main())
