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
  - `own_reach`'s numbers (the last thing a statement asks) with `own_kinds`'s of the same statement: the trees
    of the code that hold a store, the exported ones, and that a tree of the wider shape is of the first
    level with nothing followed; and with themselves (a level that allows more holds no fewer; nothing
    followed holds no more than the set);
  - `own_args`'s first two numbers with `own_kinds`'s (the trees of the wider shape with the three bodies
    allowed, less those without).
A module where two statements disagree is named and makes the exit code 1; so does a run in which statements
were asked and none answered. A statement that answered
`own_kinds` and not `own_reach` is counted in the first sums and not in the second: that is printed.
"""
import collections
import re
import sys

LEVELS = ("stores of the shape only (into a block the function allocated with a constant size)",
          "THE SAME, WITHOUT THE RUNS THAT COME TO `unreachable` (left out at every level below too)",
          "those, and stores at constant addresses",
          "the shape's, and stores into what a parameter holds",
          "the shape's, at constant addresses and into what a parameter holds",
          "every store the statement lists with a source",
          "that, and a copy, a fill or a call of a function without a tree (an import)",
          "that, and a call through the table")

ARG = ("a block the function allocated", "a parameter of the function", "a constant", "sources of more than one "
       "of those kinds", "no source (the analysis never comes to the call)", "NOT KNOWN (read from memory, computed, a "
       "global, another function's answer)", "no fact at the call")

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
    rc_ = [0] * 30
    rk = [0] * 31                                         # `own_kinds`'s sums over the statements that answered `own_reach`
    ag = [0] * 32
    r2s = [0] * 103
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
        tot[{"given": "given", "-": "lone", "heap": "heap"}.get(how, "both")] += 1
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
        r = nums(ktext, 1042, 30)
        if r is None:
            tot["no reach"] += 1
        else:
            tot["reach"] += 1
            for i, x in enumerate(r):
                rc_[i] += x
            for i, x in enumerate(v):
                rk[i] += x
            lv = [(r[2 + 2 * i], r[3 + 2 * i]) for i in range(8)]
            if r[0] != v[16] or r[1] != v[21]:
                bad.append("reach: the trees that hold a store")
            # a tree of the wider shape (the routines' calls allowed) calls no function of the code but those
            if r[18] < v[26] or r[19] < v[28]:
                bad.append("reach: a tree of the wider shape that is not of the first level, nothing followed")
            if r[18] > lv[0][0] or r[19] > lv[0][1] or r[20] > lv[1][0] or r[21] > lv[1][1]:
                bad.append("reach: nothing followed holds more than the set")
            # more allowed, no fewer: 0 <= 1 <= 2 <= 4, 1 <= 3 <= 4 <= 5 <= 6 <= 7
            if any(lv[a_][j] > lv[b_][j] for a_, b_ in ((0, 1), (1, 2), (2, 4), (1, 3), (3, 4), (4, 5), (5, 6), (6, 7))
                   for j in (0, 1)):
                bad.append("reach: a level that allows more holds fewer")
            if r[28] > r[24] or r[29] > r[27]:
                bad.append("reach: kept out only by calls outside the code")
            tot["reach outside"] += sum(r[22:25])
            tot["reach outside exported"] += sum(r[25:28])
        r2 = nums(ktext, 1044, 103)
        if r2 is None:
            tot["no reach2"] += 1
        else:
            tot["reach2"] += 1
            for i, x in enumerate(r2):
                r2s[i] += x
            # the equalities: `ALL_is` (or `BOTH_is`) and `R2_is`, each closed under the global context
            if ktext.count("Closedundertheglobalcontext") >= 2 and "Axioms:" not in ktext:
                tot["equalities"] += 1
            else:
                bad.append("reach2: an equality of the columns is not closed")
            if r is not None:
                if any(r2[12 * i + 2] != r[2 + 2 * i] or r2[12 * i + 3] != r[3 + 2 * i] for i in range(8)):
                    bad.append("reach2: a level's set holds other trees with a store than the first column's")
                if r2[84 + 6] - r2[84 + 2] != r[28] or r2[84 + 7] - r2[84 + 3] != r[29]:
                    bad.append("reach2: the trees kept out only by calls outside the code")
                if r2[10] != r[18] or r2[11] != r[19] or r2[22] != r[20] or r2[23] != r[21]:
                    bad.append("reach2: nothing followed, the first two levels")
            # a set is within the one that does not ask about calls outside the code; nothing followed is within both
            if any(r2[12 * i + j] > r2[12 * i + 4 + j] or r2[12 * i + 8 + j] > r2[12 * i + j]
                   for i in range(8) for j in range(4)):
                bad.append("reach2: a set that should hold another does not")
            if r2[96] < v[19] or r2[97] < v[22]:
                bad.append("reach2: the wider shape without the runs that come to `unreachable` holds fewer than with")
            if sum(r2[98:103]) != v[8]:
                bad.append("reach2: the parameter stores are not the stores listed with parameters alone")
        g_ = nums(ktext, 1043, 32)
        if g_ is None:
            tot["no args"] += 1
        else:
            tot["args"] += 1
            for i, x in enumerate(g_):
                ag[i] += x
            if g_[0] != v[25] - v[19] or g_[1] != v[27] - v[22]:
                bad.append("args: the trees of the wider shape but for the three bodies")
            if g_[24] > g_[26] or g_[26] > g_[28] or g_[28] + g_[23] > g_[0]:
                bad.append("args: the trees by what every operand is")
            # a tree of the theorem's shape hands the reference routine parameters, and calls no other of the bodies
            if g_[30] > g_[28] or g_[31] > g_[29] or g_[31] > g_[30]:
                bad.append("args: the trees of the shape `own_ref`")
        if part and how not in ("given", "-", "heap"):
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
          f"with no statement of the routines, THE FIVE HEAP LISTS COMPUTED IN THE STATEMENT of the tool's "
          f"candidates -- the kernel's answers, as a statement of the routines computes them {tot['heap']}; "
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
    print(f"   HOW FAR A RULE THAT FOLLOWS CALLS INTO FUNCTIONS OF THE CODE COULD REACH (`own_reach`: the largest set of "
          f"trees of the code in which every call is of the allocator, of a function that only reads, of a routine "
          f"the chain has a step for, or of a tree of the set -- AN UPPER BOUND; nothing is asked of what a function "
          f"is handed, NO THEOREM IS ABOUT THESE but those of the wider shape): answered by {tot['reach']} of the "
          f"{tot['answered']} statement(s) ({tot['no reach']} answered the numbers above and not this). Of their "
          f"{rc_[0]} tree(s) of the code that hold a store, {rc_[1]} exported (the exported trees of the code of "
          f"those modules: {rk[20]}; of the wider shape {rk[19]}, exported {rk[22]}; with the routines' calls "
          f"allowed {rk[26]}, exported {rk[28]}) -- by what a tree of the set may hold:")
    for i, name in enumerate(LEVELS):
        a_, b_ = rc_[2 + 2 * i], rc_[3 + 2 * i]
        pct = (f" ({100.0 * b_ / rk[20]:.1f}% of the exported trees of the code -- the numerator: those that hold a "
               f"store)") if rk[20] else ""
        print(f"      {a_:>8}  exported {b_:>6}{pct}  {name}")
    print(f"      NOTHING FOLLOWED (a tree of the first two levels that calls no function of the code but the allocator, "
          f"the functions that only read and those routines): with the runs that come to `unreachable` "
          f"{rc_[18]} (exported {rc_[19]}); without them {rc_[20]} (exported {rc_[21]})")
    print(f"      OUTSIDE THE LAST (of the trees that hold a store outside such runs): {tot['reach outside']} (exported "
          f"{tot['reach outside exported']}). A store of its own that the statement does not list, or lists "
          f"without a source: {rc_[22]} (exported {rc_[25]}). No such store, but a `memory.grow`, a `global.set` of "
          f"the allocator's global or the allocator called another way: {rc_[23]} (exported {rc_[26]}). Neither -- A "
          f"CALL OF A FUNCTION OUTSIDE THE SET: {rc_[24]} (exported {rc_[27]}); of those, kept out only by calls of "
          f"functions that are not of the code (a routine's part called on its own, another function with the "
          f"allocator's body) {rc_[28]} (exported {rc_[29]})")
    if tot["reach2"]:
        print(f"   THE SAME REACH, COUNTED AGAIN (`own_reach2`): answered by {tot['reach2']} of the {tot['answered']} "
              f"statement(s) ({tot['no reach2']} did not). IN {tot['equalities']} OF THEM THE COLUMNS ARE EQUALITIES THE "
              f"KERNEL CHECKED (`ALL_is`, `R2_is`: the expression computed again and compared, closed under the global "
              f"context) -- not values it printed. At each level, three sets (trees; exported; of them holding a store; "
              f"exported): THE SET | THE SET WHEN A CALL OF A FUNCTION THAT IS NOT OF THE CODE IS NOT ASKED ABOUT | "
              f"NOTHING FOLLOWED")
        for i, name in enumerate(LEVELS):
            a_ = r2s[12 * i:12 * i + 12]
            print(f"      {a_[0]:>6} {a_[1]:>5} {a_[2]:>6} {a_[3]:>5} | {a_[4]:>6} {a_[5]:>5} {a_[6]:>6} {a_[7]:>5} | "
                  f"{a_[8]:>6} {a_[9]:>5} {a_[10]:>6} {a_[11]:>5}   {name}")
        top = r2s[84:96]
        den, den2 = k[20], k[21]
        if den and den2:
            print(f"      THE UPPER BOUND, of a rule that follows calls and has the fifth rule's lists ALONE for where an "
                  f"address came from (the second set at the last level; NO THEOREM IS ABOUT THESE): exported trees "
                  f"that hold a store {top[7]} -- {100.0 * top[7] / den:.1f}% of the {den} exported trees of the code, "
                  f"{100.0 * top[7] / den2:.1f}% of the {den2} of them that hold a store; every exported tree of that "
                  f"set, a store or none: {top[5]} ({100.0 * top[5] / den:.1f}% of the exported trees of the code). "
                  f"The set that follows functions of the code only: {top[3]} ({100.0 * top[3] / den:.1f}%; "
                  f"{100.0 * top[3] / den2:.1f}%), every exported tree of it {top[1]}. Beside the wider shape's "
                  f"{k[22]} ({100.0 * k[22] / den:.1f}%; {100.0 * k[22] / den2:.1f}%)")
        print(f"      THE WIDER SHAPE WITHOUT THE RUNS THAT COME TO `unreachable` (`wide_pc` of `unexit`; no theorem is "
              f"about the shape so read): {r2s[96]} (exported {r2s[97]}) -- beside {k[19]} (exported {k[22]}) with them")
        print(f"      THE STORES LISTED WITH PARAMETERS ALONE, by offset: 0: {r2s[98]}; 4: {r2s[99]}; 8: {r2s[100]}; "
              f"twelve or more: {r2s[101]}; another: {r2s[102]}")
    print(f"   WHAT THE ROUTINES ARE HANDED (`own_args`: the fifth rule's own analysis, with the summaries and the loop "
          f"bound of the module's statement, run at the calls; NOTHING IS PROVED of these numbers): answered by "
          f"{tot['args']} of the {tot['answered']} statement(s) ({tot['no args']} did not: their statement of the "
          f"fifth rule states no proposition, or the answer was not read). The trees of the code that hold a store "
          f"and are of the wider shape ONLY when the bodies that take a reference, give a block up or free may be "
          f"called too: {ag[0]} (exported {ag[1]}); the analysis does not go through {ag[23]} of them. The operand "
          f"on top at their calls of such a body:")
    for j, nm in enumerate(("TAKES A REFERENCE", "GIVES A BLOCK UP", "the free routine's")):
        row = ag[2 + 7 * j:9 + 7 * j]
        print(f"      a body that {nm if j < 2 else 'is ' + nm}: {sum(row)} call(s) -- "
              + "; ".join(f"{ARG[i]} {row[i]}" for i in range(7)))
    print(f"      the trees whose every such operand is a block the function allocated: {ag[24]} (exported {ag[25]}); "
          f"such a block or a constant: {ag[26]} (exported {ag[27]}); such a block, a constant or A PARAMETER: "
          f"{ag[28]} (exported {ag[29]})")
    print(f"      OF THE SHAPE A THEOREM IS ABOUT (proofs/GuardPartTrailRef.v's `own_ref`: the wider shape and calls of the "
          f"body that takes a reference, handed what a parameter held at entry -- the list of those operands read off "
          f"the analysis and checked by it, `targs_ok`): {ag[30]} (exported {ag[31]}). `own_ref_chain` speaks of "
          f"these UNDER A CONDITION ON THE STATE THEY ARE ENTERED IN (each such parameter the pointer of a live "
          f"object of the list); no caller is shown to meet it")
    print(f"   THE ALLOCATOR THE FIFTH RULE'S STATEMENT NAMES is the function the heap's start is said of (the module's "
          f"start is a heap in the invariant with that function as its allocator: `start_ok`, computed here of the "
          f"same bytes and the same index): {tot['start ok']} of the {tot['start asked']} module(s) that printed it")
    print(f"   THE EXPORT SECTIONS: entries that name a function {k[29]}; the functions they name, each once {k[30]} "
          f"(entries that name a function another entry of the module names: {k[29] - k[30]})")
    none = tot["asked"] > 0 and tot["answered"] == 0
    if none:
        print("   !! NO STATEMENT WAS ANSWERED: the sums above are of nothing")
    return 1 if odd or none else 0


if __name__ == "__main__":
    sys.exit(main())
