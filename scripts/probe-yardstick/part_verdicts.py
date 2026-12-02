#!/usr/bin/env python3
"""What the kernel answered to part_goals.py's statements.

  part_verdicts.py <dir>

Reads <dir>/index.tsv (PT_<number>, label, print|copy|concat|streq|itoa|rot|say|bal|ins|push8|mset|resv|cmp|hput|hget|chars|shash|mnew, function, position, loads
and stores in it), and per module <dir>/PT_<number>.rc (the compiler's exit code) and
<dir>/PT_<number>.log (what it printed: twenty-one lists of candidates, each under a number of its own -- 1001 print,
1002 copy, 1003 concat, 1004 streq, 1005 itoa, 1006 rot, 1007 say, 1008 bal, 1009 ins, 1010 push8, 1011 mset,
1012 resv, 1013 cmp, 1014 hput, 1015 hget, 1016 chars, 1018 shash, 1019 mnew -- of rows `(function, ..., true|false)`). A function counts
when its module's file compiled to the end and its routine's list has it with `true`: then, by
that list's `_sound` theorem (proofs/GuardPartPrint.v, GuardPartCopy.v, GuardPartConcat.v,
GuardPartStrEq.v, GuardPartItoa.v, GuardPartRot.v, GuardPartSay.v, GuardPartBal.v, GuardPartIns.v, GuardPartPush8.v, GuardPartMSet.v, GuardPartResv.v, GuardPartCmp.v, GuardPartHash.v, GuardPartChars.v, GuardPartSHash.v, GuardPartMNew.v), the tree the kernel reads from the module for that function IS the tree the
routine's theorem is proved about.

Writes <dir>/bodies-print.tsv, bodies-copy.tsv, bodies-concat.tsv, bodies-streq.tsv,
bodies-itoa.tsv, bodies-rot.tsv, bodies-say.tsv, bodies-bal.tsv, bodies-ins.tsv, bodies-push8.tsv, bodies-mset.tsv, bodies-resv.tsv, bodies-cmp.tsv, bodies-hput.tsv, bodies-hget.tsv, bodies-chars.tsv, bodies-shash.tsv and bodies-mnew.tsv:
  <label>  <function>  <loads and stores>  <position>  <the callees part_goals.py listed, or ->
per such function (the shape yard_sum.py reads a row of bodies in).

With the one-byte changes (<dir>/PT_<number>_M<j>.*, part_goals.py --mutants): prints, per
routine and change, how many candidates were asked again and how many were still answered
`true`, and ends with exit code 1 if any was.
"""
import collections
import glob
import os
import re
import sys

ROW = re.compile(r"\((\d+),(?:\d+,)*(true|false)\)")      # the function first, the answer last
LABEL = {"print": 1001, "copy": 1002, "concat": 1003, "streq": 1004, "itoa": 1005, "rot": 1006, "say": 1007, "bal": 1008, "ins": 1009,
         "push8": 1010, "mset": 1011, "resv": 1012, "cmp": 1013, "hput": 1014, "hget": 1015, "chars": 1016,
         "cmpread": 1017, "shash": 1018, "mnew": 1019}
# what the module starts with, changed (part_goals.py's `start_controls`): file suffix -> (name, what was changed)
START_CHANGES = {"43": ("segment", "the first data segment's offset made 96"),
                 "44": ("frontier99", "the frontier global's initial value made 99"),
                 "45": ("frontier100", "that initial value made 100 (under a segment's end)"),
                 "46": ("passive", "the first data segment made a passive one"),
                 "47": ("startfn", "a start section put in"),
                 "51": ("onepage", "the memory's first pages made 1 (the frontier starts past them)"),
                 "52": ("memimport", "a memory import put in (memory 0 is the host's)")}
# the routine that takes a reference and the floor, changed (part_goals.py's `floor_controls`): file suffix ->
# (name, the list whose rows must turn `false`, the list whose rows must stay `true`, what was changed)
FLOOR_CHANGES = {"48": ("incadd", "inc", "floor", "the reference-taking routine's `i32.add` made `i32.sub`"),
                 "49": ("floorset", "floor", "inc", "a `global.set` of some body made a set of the floor's global")}
# the calls counted by what is called (GuardPartOnce.v's `calls_by`): the nine kinds, and the changes under which
# the count of one kind must fall (file suffix -> (the kind's place, name, what was changed))
CALL_KINDS = ["a function with the allocator's body", "with the body of the routine that gives a block up",
              "with that of the routine that takes a reference", "one of the five routines over the allocator",
              "a function that only reads, its calls too", "a function without a tree", "any other function",
              "a function with the free routine's body", "through the table"]
STEPPED = (0, 1, 2, 3, 4, 7)       # the kinds proofs/GuardPartHeapWorld.v's chain has a step for
TRANSFER = (6, 8)                  # a call of code of the module: its body's stores and calls are counted at their place
CALL_CHANGES = {"40": (0, "alloc", "the allocator's body changed by one byte"),
                "41": (1, "release", "the releasing routines' bodies changed by one byte"),
                "48": (2, "reference", "the reference-taking routine's `i32.add` made `i32.sub`"),
                "50": (7, "free", "the free routine's body changed by one byte")}
SOLO = ["bal", "ins", "push8", "mset", "resv"]      # changed alone, in files `_M5`.. of their own (part_goals.py)
OUT_OF_TIME = {"124", "137", "142"}
KINDS = {"print": ["chunk", "length-offset", "branch", "callee", "newline-offset"],
         "copy": ["threshold", "eight", "load-offset", "branch", "step"],
         "concat": ["length-offset", "header", "threshold", "branch", "second-length"],
         "streq": ["length-offset", "answer", "header", "branch", "last-answer"],
         "itoa": ["start", "step", "ten", "branch", "sign-step"],
         "rot": ["child-field", "cross-store", "back-store", "slot-shift", "height-step"],
         "say": ["header", "length-offset", "callee", "argument", "second-argument"],
         "bal": ["height-store", "left-test", "first-callee", "child-store", "right-test"],
         "ins": ["count-offset", "leaf-height", "key-header", "left-callee", "bal-callee"],
         "push8": ["room", "value-offset", "least", "header", "length-step"],
         "mset": ["count-offset", "before-nodes", "room-store", "key-header", "root-offset"],
         "resv": ["wanted", "four-times", "header", "length-store", "shared-test"],
         "cmp": ["length-offset", "header", "branch", "answer", "equal-answer"],
         "hput": ["mask-offset", "pair-shift", "key-offset", "value-store", "count-store"],
         "hget": ["mask-offset", "pair-shift", "key-offset", "value-offset", "step"],
         "chars": ["length-offset", "byte-offset", "top-bits", "continuation", "step"],
         "shash": ["length-offset", "word-offset", "constant", "step", "mixing-shift"],
         "mnew": ["before-nodes", "header", "zeroed", "mark-offset", "room-offset"]}
WHAT = {"print": "the routine that prints a line (proofs/GuardPartPrint.v, `print_hands`)",
        "copy": "the routine that copies bytes (proofs/GuardPartCopy.v, `copy_ends`)",
        "concat": "the routine that joins two strings (proofs/GuardPartConcat.v, `concat_ends`)",
        "streq": "the routine that says whether two strings are equal (proofs/GuardPartStrEq.v, `streq_ends`)",
        "itoa": "the routine that writes a number in decimal (proofs/GuardPartItoa.v, `itoa_ends`, `itoa_digits`)",
        "rot": "the two rotations of the keyed table's tree (proofs/GuardPartRot.v, `rot_ends`, `rot_halts`, `rot_frame`, `rot_words`)",
        "say": "the routine a string is printed through (proofs/GuardPartSay.v, `say_hands`, `say_halts`; AND the function it calls is, by the module's bytes, the print routine of GuardPartPrint.v: `says_print_sound`)",
        "bal": "the routine that balances a node of the keyed table's tree (proofs/GuardPartBal.v, `bal_ends`, `bal_halts`; its two callees the two rotations; the tree is compared UP TO the bytes its instructions start at -- the same tree of instructions, wherever they start: a call index of two bytes moves the later ones, and the run uses those bytes only to label the trace: proofs/GuardPartRepos.v, `run_repos`; AND from any state the module's trees HAVE an execution of it that follows the two rotations into their own runs and ends as the theorem says: proofs/GuardPartBalRuns.v, `bals_all_run`)",
        "ins": "the routine that puts a key in the keyed table's tree (proofs/GuardPartIns.v, `ins_ends`, `ins_halts`; its last callee the balancing routine; and, its comparison a function of the module that holds no store, copy or call, the whole insertion: proofs/GuardPartInsWhole.v, `inss_whole_keeps`, and, under a premise on the table's child words, where it writes: proofs/GuardPartInsFrame.v, `inss_whole_frame`; when the comparison is the strings' order, the whole state it ends in: proofs/GuardPartInsState.v, `inss_string_state`, and that such an execution is there when the table's child words lead round in no cycle: proofs/GuardPartInsRuns.v, `inss_string_runs`; the tree is compared UP TO the bytes its instructions start at -- a call index of two bytes moves the later ones, and the run uses those bytes only to label the trace: proofs/GuardPartRepos.v, `run_repos`)",
        "push8": "the routine that adds an eight-byte value to a list (proofs/GuardPartPush8.v, `push8_ends`, `push8_halts`; the routine it has copy the elements the copying routine, and that call followed into the copying routine's own run: proofs/GuardPartGrow.v, `push8s_all_grown`)",
        "mset": "the routine that puts an entry's key in a keyed table (proofs/GuardPartMSet.v, `mset_ends`, `mset_halts`; its last callee the insert routine, that call followed: proofs/GuardPartInsWhole.v, `msets_whole_keeps`, and, under a premise on the table that the routine keeps, where it writes: proofs/GuardPartInsFrame.v, `msets_whole_frame`; with the table's room in the premise, every write in the block asked for: proofs/GuardPartTabRoom.v, `msets_whole_room`; when the comparison is the strings' order, the state it ends in: proofs/GuardPartInsState.v, `msets_string_state`, and that such an execution is there when there is room and no cycle: proofs/GuardPartPutRuns.v, `msets_string_room_runs`; the tree is compared UP TO the bytes its instructions start at -- a call index of two bytes moves the later ones, and the run uses those bytes only to label the trace: proofs/GuardPartRepos.v, `run_repos`)",
        "resv": "the routine that makes room in a list (proofs/GuardPartResv.v, `resv_ends`, `resv_halts`; the routine it has copy the elements the copying routine, and that call followed into the copying routine's own run: proofs/GuardPartGrow.v, `resvs_all_grown`)",
        "cmp": "the routine that orders two strings (proofs/GuardPartCmp.v, `cmp_runs`, `cmp_ends`: followed forwards, loop and all)",
        "hput": "the routine that puts a key and a value in the hash table's places (proofs/GuardPartHash.v, `hput_runs`, `hput_ends`: followed forwards; under the premise that the walk comes to a place holding the key or 0)",
        "hget": "the routine that looks a key up in the hash table's places (proofs/GuardPartHash.v, `hget_runs`, `hget_ends`: the same way, the same premise)",
        "chars": "the routine that counts a string's characters (proofs/GuardPartChars.v, `chars_runs`, `chars_ends`: followed forwards, loop and all; no premise)",
        "shash": "the routine that hashes a string's bytes (proofs/GuardPartSHash.v, `shash_runs`, `shash_ends`: followed forwards, loop and all; no premise; written with the two operations the reference run gives no meaning, whatever they are; with the engines' meaning of them: proofs/GuardPartSHashReal.v, `sh_val_real`)",
        "mnew": "the routine that makes an empty tree for a keyed table (proofs/GuardPartMNew.v, `mnew_ends`, `mnew_halts`: the state it ends in -- forty bytes of the block the allocator answered made zero, the mark and the room written, the block returned -- and the one call made; the allocator answers anything; and that table meets the premise the insertion's frame is under: `new_tab_ok`; the tree is compared UP TO the bytes its instructions start at)"}


# Two lists asked of the insert routine's and the put's own candidates (proofs/GuardPartInsStr.v): `true`
# when the routine's list answers `true` AND the comparison's list answers `true` for that candidate's
# comparison. A function `true` in one is written to bodies-insstr.tsv / bodies-msetstr.tsv.
# And five, of the candidates of the routines that call the allocator (proofs/GuardPartPutHeap.v,
# GuardPartGrowHeap.v, GuardPartMNewHeap.v, GuardPartConcatHeap.v): `true` when the routine's list answers `true`
# AND the candidate's allocator has the allocator's body (its release, where it has one, the free routine's):
# bodies-msetheap.tsv, bodies-push8heap.tsv, ...
BOTH = {"insstr": 1020, "msetstr": 1021, "msetheap": 1022, "push8heap": 1023, "resvheap": 1024, "mnewheap": 1025,
        "concatheap": 1026}
OF = {"ins": ("insstr",), "mset": ("msetstr", "msetheap"), "push8": ("push8heap",), "resv": ("resvheap",),
      "mnew": ("mnewheap",), "concat": ("concatheap",)}
HEAP_OF = {"concat": "concatheap", "push8": "push8heap", "resv": "resvheap", "mnew": "mnewheap", "mset": "msetheap"}
USES_FREE = {"push8", "resv", "mset"}


def answers(d, goal):
    """(exit code, {(kind, function): bool}) of one statement file."""
    try:
        rc = open(f"{d}/{goal}.rc", encoding="utf-8").read().split()[0]
    except (OSError, IndexError):
        rc = "98"
    if rc != "0":
        return rc, {}
    try:
        text = "".join(open(f"{d}/{goal}.log", encoding="utf-8", errors="replace").read().split())
    except OSError:
        text = ""
    out = {}
    for kind, number in list(LABEL.items()) + list(BOTH.items()) + [("roomask", 1027), ("start", 1029)]:
        # `= (<number>, [<rows>]) : <type>` with the blanks taken out; a row holds no `]`
        got = re.search(r"=\(%d,\[(.*?)\]\):" % number, text)
        if got:
            out.update({(kind, int(m.group(1))): m.group(2) == "true" for m in ROW.finditer(got.group(1))})
    # GuardPartRoomAsk.v's count, per candidate for the routine that makes an empty keyed table: the functions
    # that call it with the room `the count, or 16`, with `half of the hash index's capacity`, and otherwise
    got = re.search(r"=\(1028,\[(.*?)\]\):", text)
    if got:
        for m in re.finditer(r"\((\d+),\((\d+)(?:%nat)?,(\d+)(?:%nat)?,(\d+)(?:%nat)?\)\)", got.group(1)):
            out[("roomcount", int(m.group(1)))] = (int(m.group(2)), int(m.group(3)), int(m.group(4)))
    # GuardPartOnce.v's two counts: the bodies the code section holds, the trees the kernel reads of them
    got = re.search(r"=\(1030,\((\d+)(?:%nat)?,(\d+)(?:%nat)?\)\):", text)
    if got:
        out[("bodies", 0)] = (int(got.group(1)), int(got.group(2)))
    # GuardPartHeapStart.v's count, per function named as an allocator: the bytes from the frontier's start to the
    # end of the memory the module starts with (-1: not read)
    got = re.search(r"=\(1031,\[(.*?)\]\):", text)
    if got:
        for m in re.finditer(r"\((\d+),(-?\d+)\)", got.group(1)):
            out[("room", int(m.group(1)))] = (int(m.group(2)),)
    # GuardPartOnce.v's `a_inc`: GuardPartInc.v's `inc_shape`, per candidate for the routine that takes a reference
    got = re.search(r"=\(1032,\[(.*?)\]\):", text)
    if got:
        out.update({("inc", int(m.group(1))): m.group(2) == "true" for m in ROW.finditer(got.group(1))})
    # ... and `a_floor`: per pair (a function that tests a floor, an allocator), whether the floor's global is set
    # by no body and starts as a constant between 0 and the frontier's start
    got = re.search(r"=\(1033,\[(.*?)\]\):", text)
    if got:
        for m in re.finditer(r"\((-?\d+),(-?\d+),(true|false)\)", got.group(1)):
            out[("floor", (int(m.group(1)), int(m.group(2))))] = m.group(3) == "true"
    # GuardPartOnce.v's `calls_by`: the calls by what is called, nine counts
    got = re.search(r"=\(1035,\[([^\]]*)\]\):", text)
    if got:
        ns = [int(v.replace("%nat", "")) for v in got.group(1).split(";") if v]
        if len(ns) == len(CALL_KINDS):
            out[("calls", 0)] = tuple(ns)
    # GuardPartOnce.v's `leaves_by`: the leaves of the code, seventeen counts
    got = re.search(r"=\(1036,\[([^\]]*)\]\):", text)
    if got:
        ns = [int(v.replace("%nat", "")) for v in got.group(1).split(";") if v]
        if len(ns) == 8 + len(CALL_KINDS):
            out[("leaves", 0)] = tuple(ns)
    # GuardPartOnce.v's `closed_by`: the code's trees, the closed of them, the exports, the exported code, the
    # exported closed
    got = re.search(r"=\(1037,\[([^\]]*)\]\):", text)
    if got:
        ns = [int(v.replace("%nat", "")) for v in got.group(1).split(";") if v]
        if len(ns) == 5:
            out[("closed", 0)] = tuple(ns)
    # GuardPartShareAsk.v's `guards_of`, three numbers for each of the room-keeping routines, the pushes, the puts:
    # their calls, those under the question "is this mine alone" still standing, those handed the local asked about
    got = re.search(r"=\(1038,\[([^\]]*)\]\):", text)
    if got:
        ns = [int(v.replace("%nat", "")) for v in got.group(1).split(";") if v]
        if len(ns) == 9:
            out[("guard", 0)] = tuple(ns)
    # GuardPartReadOnly.v's counts: the trees that only read, the calls of one of them, the calls in all
    got = re.search(r"=\(1034,\((\d+)(?:%nat)?,\((\d+)(?:%nat)?,(\d+)(?:%nat)?\)\)\):", text)
    if got:
        out[("reads", 0)] = (int(got.group(1)), int(got.group(2)), int(got.group(3)))
    return rc, out


def main():
    d = sys.argv[1]
    asked = collections.defaultdict(list)       # goal -> [(label, kind, function, position, accesses)]
    roles = {}                                   # (goal, kind, function) -> the callees part_goals.py listed, or "-"
    for line in open(f"{d}/index.tsv", encoding="utf-8"):
        t = line.rstrip("\n").split("\t")
        if len(t) in (6, 7):
            asked[t[0]].append((t[1], t[2], int(t[3]), int(t[4]), int(t[5])))
            if len(t) == 7:
                roles[(t[0], t[2], int(t[3]))] = t[6]
    tot = collections.Counter()
    rooms = []                                   # per module and allocator: the bytes before memory must grow
    base_true = {}                               # goal -> {(kind, function)} answered `true` as shipped
    base_calls = {}                              # goal -> the nine counts of its calls as shipped
    outs = {k: open(f"{d}/bodies-{k}.tsv", "w", encoding="utf-8") for k in list(KINDS) + list(BOTH)}
    for goal in sorted(asked):
        rc, ans = answers(d, goal)
        if rc != "0":
            tot["out of time" if rc in OUT_OF_TIME else "no answer" if rc in ("95", "97", "98")
                else "not accepted"] += 1
            tot["asked in a module with no answer"] += len(asked[goal])
            continue
        tot["accepted"] += 1
        base_true[goal] = {kf for kf, v in ans.items() if v is True}
        starts = [v for (kind, _a), v in ans.items() if kind == "start"]
        if starts:
            tot[("start", "modules")] += 1
            tot[("start", "asked")] += len(starts)
            tot[("start", "true")] += sum(1 for v in starts if v is True)
            if all(v is True for v in starts):
                tot[("start", "modules true")] += 1
        for lk in ("inc", "floor"):
            rows = [v for (kind, _a), v in ans.items() if kind == lk]
            if rows:
                tot[(lk, "modules")] += 1
                tot[(lk, "asked")] += len(rows)
                tot[(lk, "true")] += sum(1 for v in rows if v is True)
                tot[(lk, "modules some")] += 1 if any(v is True for v in rows) else 0
                tot[(lk, "modules true")] += 1 if all(v is True for v in rows) else 0
        by = ans.get(("calls", 0))
        if by:
            base_calls[goal] = by
            tot[("calls", "modules")] += 1
            for i, v in enumerate(by):
                tot[("calls", i)] += v
        gz = ans.get(("guard", 0))
        if gz:
            tot[("guard", "modules")] += 1
            for i, v in enumerate(gz):
                tot[("guard", i)] += v
        cz = ans.get(("closed", 0))
        if cz:
            tot[("closed", "modules")] += 1
            for i, v in enumerate(cz):
                tot[("closed", i)] += v
            tot[("closed", "modules with a closed export")] += cz[4] > 0
            tot[("closed", "modules every export closed")] += cz[3] > 0 and cz[4] == cz[3]
        lv = ans.get(("leaves", 0))
        if lv:
            tot[("leaves", "modules")] += 1
            for i, v in enumerate(lv):
                tot[("leaves", i)] += v
        reads = ans.get(("reads", 0))
        if reads:
            tot[("reads", "modules")] += 1
            tot[("reads", "trees")] += reads[0]
            tot[("reads", "calls of them")] += reads[1]
            tot[("reads", "calls")] += reads[2]
        held = ans.get(("bodies", 0))
        if held:
            tot[("bodies", "modules")] += 1
            tot[("bodies", "held")] += held[0]
            tot[("bodies", "read")] += held[1]
            if held[0] != held[1]:
                tot[("bodies", "modules short")] += 1
            # a module whose code section the kernel does not read holds 0 bodies and 0 trees: equal, and
            # nothing read -- counted apart, so that `equal` is not taken for `read`
            if held[0] == 0:
                tot[("bodies", "modules empty")] += 1
        for (kind, _a), v in ans.items():
            if kind == "room":
                if v[0] < 0:
                    tot[("room", "not read")] += 1
                else:
                    rooms.append(v[0])
        for label, kind, f, k, acc in asked[goal]:
            if kind == "mnew":
                tot[("roomask", "asked")] += 1
                if ans.get(("roomask", f)) is True:
                    tot[("roomask", "true")] += 1
                elif ans.get(("roomask", f)) is False:
                    tot[("roomask", "false")] += 1
                a_, b_, c_ = ans.get(("roomcount", f), (0, 0, 0))
                tot[("roomask", "callers a")] += a_
                tot[("roomask", "callers b")] += b_
                tot[("roomask", "callers other")] += c_
        for label, kind, f, k, acc in asked[goal]:
            tot[(kind, "asked")] += 1
            tot[(kind, "asked accesses")] += acc
            if (kind, f) not in ans:
                tot[(kind, "not read")] += 1
            elif ans[(kind, f)]:
                tot[(kind, "true")] += 1
                tot[(kind, "true accesses")] += acc
                outs[kind].write(f"{label}\t{f}\t{acc}\t{k}\t{roles.get((goal, kind, f), '-')}\n")
                for more in OF.get(kind, ()):
                    if ans.get((more, f)) is True:
                        tot[(more, "true")] += 1
                        tot[(more, "true accesses")] += acc
                        outs[more].write(f"{label}\t{f}\t{acc}\t{k}\t{roles.get((goal, kind, f), '-')}\n")
                if kind == "mset" and ans.get(("msetstr", f)) is True and ans.get(("msetheap", f)) is True:
                    tot[("msetstr+heap", "true")] += 1
                    tot[("msetstr+heap", "true accesses")] += acc
            else:
                tot[(kind, "false")] += 1
                tot[(kind, "false accesses")] += acc
    for o in outs.values():
        o.close()
    both_line = (f"   of those, the kernel's own list of 'the routine AND its comparison the strings' order' "
                 f"(proofs/GuardPartInsStr.v, `inss_string`, `msets_string`): the insert routine "
                 f"{tot[('insstr', 'true')]} of {tot[('ins', 'true')]} function(s), {tot[('insstr', 'true accesses')]} "
                 f"loads and stores; the put {tot[('msetstr', 'true')]} of {tot[('mset', 'true')]}, "
                 f"{tot[('msetstr', 'true accesses')]}")
    print(f"== runtime routines whose body HAS A THEOREM on the reference run: {len(asked)} module statement(s)")
    print(f"   accepted {tot['accepted']}; not accepted {tot['not accepted']}; out of time {tot['out of time']}; "
          f"no answer {tot['no answer']}  (accepted: the lists below are the kernel's own computation on the "
          f"module's bytes); functions asked in a module whose statement has no answer: "
          f"{tot['asked in a module with no answer']}")
    print(both_line)
    print("   and the kernel's own lists of 'the routine AND its allocator's body the allocator's AND, where it gives a "
          "block up, the function it does that with: for the put the free routine's body; for the two list routines "
          "the body of the routine that takes one from a block's count (proofs/GuardPartDec.v), the function THAT "
          "calls last the free routine's' (proofs/GuardPartConcatHeap.v `concats_heap`, GuardPartGrowHeap.v "
          "`push8s_heap` and `resvs_heap`, GuardPartMNewHeap.v `mnews_heap`, GuardPartPutHeap.v `msets_heap`: of such a "
          "routine those calls are runs of their own trees, not premises about memory): "
          + "; ".join(f"{kind} {tot[(hk, 'true')]} of {tot[(kind, 'true')]} function(s), "
                      f"{tot[(hk, 'true accesses')]} loads and stores" for kind, hk in HEAP_OF.items())
          + f"; the put in both its list and the strings' order's: {tot[('msetstr+heap', 'true')]}, "
          f"{tot[('msetstr+heap', 'true accesses')]}")
    print("   and what is passed to the routine that makes an empty keyed table (proofs/GuardPartRoomAsk.v, "
          "`rooms_asked`: `true` when every function of the module that calls the candidate does so right after one of "
          "two heads -- `the count of entries, or 16 when that is at most 16`, or `half of the word at +16 of a hash "
          "index, and one` -- and nowhere else; then `rooms_asked_sound`: at every such call the room passed is at "
          "least 16, or that half): "
          f"{tot[('roomask', 'true')]} of {tot[('roomask', 'asked')]} candidate(s) `true`, "
          f"{tot[('roomask', 'false')]} `false`; functions that call one with the first head "
          f"{tot[('roomask', 'callers a')]}, with the second {tot[('roomask', 'callers b')]}, "
          f"otherwise {tot[('roomask', 'callers other')]}")
    print("   and the heap a module starts with (proofs/GuardPartHeapStart.v, `starts_ok`, asked of the functions the "
          "candidates name as their allocator and of every function with the instructions of one so named in some "
          "module: `true` when that function has the allocator's body, the module has no start section, ONE "
          "memory and imports none, the pages that memory starts with hold the constant the global the function's tree "
          "reads first starts as, that constant is at least 100, and every entry of the data section is an active segment "
          "at a constant offset of at least 100 that ends at or below that constant; then `module_heap_start`: the "
          "memory the segments leave is a heap in the invariant with no block live): "
          f"{tot[('start', 'modules true')]} of {tot[('start', 'modules')]} module(s) with every row `true`; rows "
          f"`true` {tot[('start', 'true')]} of {tot[('start', 'asked')]}")
    print("   and the routine that takes a reference (proofs/GuardPartInc.v, `inc_shape`, asked of every function with "
          "that routine's instructions whatever its global: `true` when the tree the kernel reads is the proved "
          "tree; then `module_inc_runs`, `module_inc_heap`): "
          f"rows `true` {tot[('inc', 'true')]} of {tot[('inc', 'asked')]}, in {tot[('inc', 'modules some')]} of "
          f"{tot[('inc', 'modules')]} module(s) with a candidate")
    print("   and THE FLOOR (proofs/GuardPartOnce.v, `a_floor`, asked of each function a candidate for the push or for "
          "the routine that keeps room names as the routine that gives a block up, with the allocator named beside "
          "it, and of each candidate for the routine that takes a reference with every allocator: `true` when the kernel read a tree of EVERY body the code section holds, the start list's row of that allocator is `true`, and the first global the function's tree reads is set by NO body of the module and "
          "starts as a constant between 0 and the constant the allocator's frontier starts as; then `all_floor`: "
          "proofs/GuardPartGloModule.v's `floor_fixed` -- the floor is one number through the module's own execution, "
          "at or under the base of the heap the module starts with (`floor_row_start`, `floor_row_live`)): "
          f"rows `true` {tot[('floor', 'true')]} of {tot[('floor', 'asked')]}; modules with every row `true` "
          f"{tot[('floor', 'modules true')]}, with some row `true` {tot[('floor', 'modules some')]}, of "
          f"{tot[('floor', 'modules')]} module(s) with a row")
    calls_all = sum(tot[("calls", i)] for i in range(len(CALL_KINDS)))
    stepped = sum(tot[("calls", i)] for i in STEPPED)
    moved = sum(tot[("calls", i)] for i in TRANSFER)
    print("   and THE CALLS BY WHAT IS CALLED (proofs/GuardPartOnce.v, `calls_by`: every call by index the kernel's trees "
          f"hold, each place once, in {tot[('calls', 'modules')]} module(s)): {calls_all} call(s); "
          + "; ".join(f"{CALL_KINDS[i]}: {tot[('calls', i)]}" for i in range(len(CALL_KINDS)))
          + f" -- the first five kinds and the eighth, {stepped} call(s)"
          + (f" ({100.0 * stepped / calls_all:.1f}% of all)" if calls_all else "")
          + ", are calls proofs/GuardPartHeapWorld.v's chain has a step for (each step with premises of its own). A "
          f"call of any other function and a call through the table, {moved} call(s), are TRANSFERS: the function "
          "called is code of the module, and what it does is its own body's stores and calls, each counted at its own "
          f"place (proofs/GuardPartLeaves.v's `mfun_leaves`; that the function called is made of steps is no "
          f"statement here). {calls_all - moved - stepped} call(s) are of a function without a tree (an import -- the "
          "host's function -- or a body the kernel reads no tree for: of those the chain says nothing). NO SHARE IS "
          "PRINTED OF THE CALLS THAT ARE NO TRANSFER: the transfers are the calls of which nothing is known, and a "
          "share that leaves them out measures only how few calls go to the host. How far the chain reaches is "
          "counted below, over THE LEAVES OF THE CODE")
    L = [tot[("leaves", i)] for i in range(8 + len(CALL_KINDS))]
    code_w, rout_w, code_c = sum(L[0:4]), sum(L[4:8]), L[8:]
    c_moved = sum(code_c[i] for i in TRANSFER)
    c_step = sum(code_c[i] for i in STEPPED)
    c_leaf = sum(code_c) - c_moved
    leaves = code_w + c_leaf
    proved = c_step + L[0]
    print("   and THE LEAVES OF THE CODE (proofs/GuardPartOnce.v, `leaves_by`, in "
          f"{tot[('leaves', 'modules')]} module(s): of the trees that are no routine's -- none the kernel's checks of "
          "a routine's body answer `true` for, none a heap list's `true` row names as the routine or a part of it -- "
          f"the WRITING INSTRUCTIONS: `global.set` of a global that is not the frontier's {L[0]}, stores {L[1]}, "
          f"`memory.copy` and `memory.fill` {L[2]}, `global.set` of the frontier's global {L[3]} ({code_w} in all); "
          "and the CALLS, by what is called: "
          + "; ".join(f"{CALL_KINDS[i]}: {code_c[i]}" for i in range(len(CALL_KINDS)))
          + f" ({sum(code_c)} in all, {c_moved} of them transfers). The routines' own trees hold {rout_w} writing "
          f"instruction(s) (`global.set` {L[4] + L[7]}, stores {L[5]}, `memory.copy` and `memory.fill` {L[6]}: what "
          "they do is the routines' theorems). proofs/GuardPartLeaves.v's `mfun_leaves`: a function does to memory "
          f"and the globals what its leaves do, one after another. THE CODE'S LEAVES: {leaves} = {code_w} writing "
          f"instruction(s) + {c_leaf} call(s) that are no transfer. A LEAF THAT IS A STEP OF THE CHAIN BY A THEOREM: "
          f"{proved}" + (f" ({100.0 * proved / leaves:.1f}%)" if leaves else "")
          + f" = {c_step} call(s) the chain has a step for (a theorem of the routine called, with premises of its own; "
          f"none for a function that only reads) + {L[0]} `global.set`(s) of a global that is not the frontier's "
          "(proofs/GuardPartLeafSteps.v's `gset_step`: no premise). THE REST: "
          f"{L[1]} store(s), {L[2]} `memory.copy`/`memory.fill` and {L[3]} `global.set`(s) of the frontier's global "
          "are steps the chain takes AS GIVEN (no theorem says a store of the code is a step: it is `mfun_leaves`' "
          f"premise), and {code_c[5]} call(s) are of a function without a tree")
    GZ = [tot[("guard", i)] for i in range(9)]
    print("   and IS A ROUTINE THAT WRITES IN PLACE CALLED UNDER THE QUESTION `IS THIS MINE ALONE` (proofs/GuardPartShareAsk.v, "
          f"`guards_of`, in {tot[('guard', 'modules')]} module(s): the calls, in every tree, of the functions the heap "
          "lists answer `true` for, that lie in the THEN arm of an `if` asked right after `local.get p; global.get g; "
          "i32.ge_u; local.get p; i32.load 0; i32.const 1; i32.eq; i32.and` -- the address at or above a global and the "
          "count word one -- with no store, copy, fill, `global.set`, call, `memory.grow` or set of `p` before the call "
          "in the arm): "
          f"the routine that keeps room, {GZ[1]} of {GZ[0]} call(s)" + (f" ({100.0 * GZ[1] / GZ[0]:.1f}%)" if GZ[0] else "")
          + f", {GZ[2]} of them handed that local first; the push, {GZ[4]} of {GZ[3]} call(s); the put, {GZ[7]} of "
          f"{GZ[6]} call(s). NUMBERS: no theorem says the run comes to such a call with the count one. The push's and "
          "the put's own trees read neither the count nor a global (proofs/GuardPartShareRead.v), the room-keeping "
          "routine's reads both")
    Z = [tot[("closed", i)] for i in range(5)]
    print("   and THE FUNCTIONS EVERY LEAF OF WHICH HAS A STEP (proofs/GuardPartOnce.v, `closed_by`, in "
          f"{tot[('closed', 'modules')]} module(s): a tree that is no routine's, asks no `memory.grow`, whose writing "
          "instructions are all `global.set`s of a global that is not the frontier's, and whose calls are each of a "
          "kind the chain has a step for or of such a function again, to a depth of eight calls -- no store, copy or "
          "fill of its own, no call of a function without a tree or through the table): "
          f"{Z[1]} of the {Z[0]} tree(s) of the code" + (f" ({100.0 * Z[1] / Z[0]:.1f}%)" if Z[0] else "")
          + f"; THE EXPORTED FUNCTIONS: {Z[2]}, of which {Z[3]} are trees of the code, of which {Z[4]} are such "
          "functions" + (f" ({100.0 * Z[4] / Z[3]:.1f}% of the exported code)" if Z[3] else "")
          + f"; modules with one such exported function {tot[('closed', 'modules with a closed export')]}, with every "
          f"exported function of the code such {tot[('closed', 'modules every export closed')]}. THE ROUTINES' STEPS "
          "HAVE PREMISES NOTHING HERE READS (what a routine is handed is an object of the list): this counts what the "
          "chain could follow leaf by leaf with the steps it has: AN UPPER BOUND, under the depth, OF THE FUNCTIONS "
          "WITHOUT A STORE of which a theorem of that shape could speak -- not functions whose runs are proved "
          "chains, and no bound on the functions that hold a store (those of the shape a theorem is about are "
          "counted of the same trees by kind_verdicts.py). The exported functions are counted each once")
    print("   and the functions that ONLY READ (proofs/GuardPartReadOnly.v, `call_counts`: a tree with no store, no "
          "`global.set` and no call; then `calls_reads_only`: a call of one is a step of the chain that changes "
          "nothing): "
          f"{tot[('reads', 'trees')]} tree(s) in {tot[('reads', 'modules')]} module(s); of the "
          f"{tot[('reads', 'calls')]} call(s) by index their trees hold (each place once), {tot[('reads', 'calls of them')]} "
          f"are calls of such a tree")
    print("   and the bodies the kernel reads (proofs/GuardPartOnce.v, `a_bodies`: the bodies a module's code section "
          "holds, and the trees `module_trees` reads of them -- a body with no tree is passed by in every list; where "
          "the two counts are equal `all_bodies_read` says every function the module defines has a tree): "
          f"{tot[('bodies', 'read')]} tree(s) of {tot[('bodies', 'held')]} bodies in {tot[('bodies', 'modules')]} "
          f"module(s); modules with a body not read: {tot[('bodies', 'modules short')]}; modules of NO body (0 held, 0 read: "
          f"a code section the kernel does not read counts so): {tot[('bodies', 'modules empty')]}")
    rooms.sort()
    print("   and the bytes from the frontier's start to the end of the memory a module starts with (proofs/"
          "GuardPartHeapStart.v, `rooms_at_start`: a number the kernel computes, no statement -- what the allocator "
          "hands out before it must grow memory, where the theorems of the heap's invariant stop): "
          + (f"over {len(rooms)} allocator(s), least {rooms[0]}, median {rooms[len(rooms) // 2]}, most {rooms[-1]}; "
             f"under 65536: {sum(1 for r in rooms if r < 65536)}" if rooms else "none read")
          + f"; not read: {tot[('room', 'not read')]}")
    for kind in KINDS:
        print(f"   {WHAT[kind]}")
        print(f"      functions asked about: {tot[(kind, 'asked')]}, holding {tot[(kind, 'asked accesses')]} loads and stores")
        print(f"      of those, the routine (the tree the kernel reads from the module is the proved tree, instruction "
              f"by instruction): {tot[(kind, 'true')]}, holding {tot[(kind, 'true accesses')]}")
        print(f"      answered `false`: {tot[(kind, 'false')]}, holding {tot[(kind, 'false accesses')]}; asked and not in "
              f"what the statement printed: {tot[(kind, 'not read')]}")
    # the one-byte changes
    muts = sorted(glob.glob(f"{d}/PT_*_M*.v"))
    bad = 0
    if muts:
        c = collections.Counter()
        for p in muts:
            goal = os.path.basename(p)[:-2]
            base, j = goal.rsplit("_M", 1)
            rc, ans = answers(d, goal)
            if j in CALL_CHANGES:
                # the count of the calls of one kind must fall: the kernel's check of that body no longer holds
                k, name, _said = CALL_CHANGES[j]
                was = base_calls.get(base)
                if was and was[k] > 0:
                    c[("calls", name, "made")] += 1
                    now = ans.get(("calls", 0))
                    if rc != "0" or not now:
                        c[("calls", name, "no answer")] += 1
                    elif now[k] < was[k]:
                        c[("calls", name, "refused")] += 1
                    else:
                        c[("calls", name, "still")] += 1
            if j == "50":
                continue                       # the free routine's body alone: asked of the count above only
            if j == "30":
                # the comparison alone was changed (a load made a store): the insert routine and the routine that
                # puts a key in a table, `true` as shipped, must be `false`; and the comparison still be read
                reads = [v for (kind, _f), v in ans.items() if kind == "cmpread"]
                for _label, kind, f, _k, _acc in asked.get(base, []):
                    if kind in ("ins", "mset") and (kind, f) in base_true.get(base, set()):
                        c[(kind, "write", "made")] += 1
                        if rc != "0":
                            c[(kind, "write", "no answer")] += 1
                        elif ans.get((kind, f)) is True:
                            c[(kind, "write", "still")] += 1
                        elif ans.get((kind, f)) is False:
                            c[(kind, "write", "refused")] += 1
                            if reads and all(reads):
                                c[(kind, "write", "read")] += 1
                        else:
                            c[(kind, "write", "no answer")] += 1
                continue
            if j in ("40", "41"):
                # the allocator's own body (40) or the free routine's (41) changed by one byte, every candidate's as
                # it shipped: a row of a heap list `true` as shipped must be `false` -- and the routine's own list
                # still `true` (the refusal is the allocator's, the release's). Under 41 the rows of a routine that
                # gives no block up must stay `true`.
                for _label, kind, f, _k, _acc in asked.get(base, []):
                    hk = HEAP_OF.get(kind)
                    if hk is None or (hk, f) not in base_true.get(base, set()):
                        continue
                    if j == "41" and kind not in USES_FREE:
                        c[(hk, "free-kept", "asked")] += 1
                        if rc == "0" and ans.get((hk, f)) is True:
                            c[(hk, "free-kept", "kept")] += 1
                        continue
                    what = "alloc" if j == "40" else "free"
                    c[(hk, what, "made")] += 1
                    if rc != "0":
                        c[(hk, what, "no answer")] += 1
                    elif ans.get((hk, f)) is True:
                        c[(hk, what, "still")] += 1
                    elif ans.get((hk, f)) is False:
                        c[(hk, what, "refused")] += 1
                        if ans.get((kind, f)) is True:
                            c[(hk, what, "own")] += 1
                    else:
                        c[(hk, what, "no answer")] += 1
                continue
            if j == "42":
                # a caller of the routine that makes an empty keyed table passes `the count, or 0` in place of
                # `the count, or 16`: the room list, `true` as shipped, must be `false` -- and the routine's own
                # list still `true` (the refusal is the caller's)
                for _label, kind, f, _k, _acc in asked.get(base, []):
                    if kind != "mnew" or ("roomask", f) not in base_true.get(base, set()):
                        continue
                    c[("roomask", "caller", "made")] += 1
                    if rc != "0":
                        c[("roomask", "caller", "no answer")] += 1
                    elif ans.get(("roomask", f)) is True:
                        c[("roomask", "caller", "still")] += 1
                    elif ans.get(("roomask", f)) is False:
                        c[("roomask", "caller", "refused")] += 1
                        if ans.get(("mnew", f)) is True:
                            c[("roomask", "caller", "own")] += 1
                    else:
                        c[("roomask", "caller", "no answer")] += 1
                continue
            if j in START_CHANGES:
                # what the module starts with was changed (part_goals.py's `start_controls`): a row of the start
                # list `true` as shipped must be `false` -- and every row of a heap list `true` as shipped still
                # `true` (the refusal is the start's, not the allocator's body's: each of those rows asks the
                # allocator's shape itself)
                name = START_CHANGES[j][0]
                was = base_true.get(base, set())
                for _kind, al in sorted(kf for kf in was if kf[0] == "start"):
                    c[("start", name, "made")] += 1
                    if rc != "0":
                        c[("start", name, "no answer")] += 1
                    elif ans.get(("start", al)) is True:
                        c[("start", name, "still")] += 1
                    elif ans.get(("start", al)) is False:
                        c[("start", name, "refused")] += 1
                        if all(ans.get(kf) is True for kf in was if kf[0] in HEAP_OF.values()):
                            c[("start", name, "own")] += 1
                    else:
                        c[("start", name, "no answer")] += 1
                continue
            if j in FLOOR_CHANGES:
                # the reference-taking routine's body (48), or a body made to set the floor's global (49): a row of
                # the one list `true` as shipped must be `false` -- and every row of the other list `true` as
                # shipped still `true` (48 changes no global's use; 49 changes no instruction of that routine)
                name, lk, other, _said = FLOOR_CHANGES[j]
                was = base_true.get(base, set())
                for kf in sorted(kf for kf in was if kf[0] == lk):
                    c[(lk, name, "made")] += 1
                    if rc != "0":
                        c[(lk, name, "no answer")] += 1
                    elif ans.get(kf) is True:
                        c[(lk, name, "still")] += 1
                    elif ans.get(kf) is False:
                        c[(lk, name, "refused")] += 1
                        if all(ans.get(k2) is True for k2 in was if k2[0] == other):
                            c[(lk, name, "own")] += 1
                    else:
                        c[(lk, name, "no answer")] += 1
                continue
            for _label, kind, f, _k, _acc in asked.get(base, []):
                if not j.isdigit():
                    continue
                if int(j) < 5:
                    if kind in SOLO:
                        # this routine's own body is as it shipped here; the bodies of the routines it is
                        # compared WITH (the rotations, the copying routine) are the ones changed
                        was = base_true.get(base, set())
                        if (kind, f) in was:
                            c[(kind, "callee", "made")] += 1
                            if rc != "0":
                                c[(kind, "callee", "no answer")] += 1
                            elif ans.get((kind, f)) is True:
                                c[(kind, "callee", "still")] += 1
                            elif ans.get((kind, f)) is False:
                                c[(kind, "callee", "refused")] += 1
                            else:
                                c[(kind, "callee", "no answer")] += 1
                        continue
                    name = KINDS[kind][int(j)]
                else:
                    si, jj = divmod(int(j) - 5, 5)
                    if si >= len(SOLO) or kind != SOLO[si]:
                        continue
                    name = KINDS[kind][jj]
                c[(kind, name, "made")] += 1
                if rc != "0":
                    c[(kind, name, "no answer")] += 1
                elif ans.get((kind, f)) is True:
                    c[(kind, name, "still")] += 1
                    bad += 1
                elif ans.get((kind, f)) is False:
                    c[(kind, name, "refused")] += 1
                else:
                    c[(kind, name, "no answer")] += 1
        print("== a control: each routine's body with ONE byte changed (its place kept), asked the same question")
        print(f"   {'routine':<8} {'the change':<16} {'made':>6} {'refused':>8} {'STILL THE ROUTINE':>18} {'no answer':>10}")
        for kind in KINDS:
            for name in KINDS[kind]:
                if c[(kind, name, "made")]:
                    print(f"   {kind:<8} {name:<16} {c[(kind, name, 'made')]:>6} {c[(kind, name, 'refused')]:>8} "
                          f"{c[(kind, name, 'still')]:>18} {c[(kind, name, 'no answer')]:>10}")
        print(f"   changes still read as the routine: {bad}")
        print("== the other direction: a routine's own body as it shipped, the bodies of the routines it is compared with "
              "(the rotations, the copying routine) changed by one byte; asked of the functions the kernel answered "
              "`true` for in the module as it shipped")
        print(f"   {'routine':<8} {'made':>6} {'refused':>8} {'STILL THE ROUTINE':>18} {'no answer':>10}")
        still = 0
        for kind in SOLO:
            if c[(kind, "callee", "made")]:
                print(f"   {kind:<8} {c[(kind, 'callee', 'made')]:>6} {c[(kind, 'callee', 'refused')]:>8} "
                      f"{c[(kind, 'callee', 'still')]:>18} {c[(kind, 'callee', 'no answer')]:>10}")
                still += c[(kind, "callee", "still")]
        print(f"   still read as the routine though a routine it is compared with was changed: {still}")
        bad += still
        print("== and the insert routine's comparison: ONE load of it made the store of the same width (its place kept), "
              "every other byte as it shipped; asked of the functions the kernel answered `true` for in the module as "
              "it shipped (the check that the comparison is a tree that writes nothing)")
        print(f"   {'routine':<8} {'made':>6} {'refused':>8} {'STILL THE ROUTINE':>18} {'no answer':>10} "
              f"{'refused with the comparison still read as a tree':>50}")
        wrote = 0
        for kind in ("ins", "mset"):
            if c[(kind, "write", "made")]:
                print(f"   {kind:<8} {c[(kind, 'write', 'made')]:>6} {c[(kind, 'write', 'refused')]:>8} "
                      f"{c[(kind, 'write', 'still')]:>18} {c[(kind, 'write', 'no answer')]:>10} "
                      f"{c[(kind, 'write', 'read')]:>50}")
                wrote += c[(kind, "write", "still")]
        print(f"   still read as the routine though its comparison writes: {wrote}")
        bad += wrote
        print("== and the allocator's own body, the free routine's: the offset of ONE `i32.store` changed in every "
              "function the candidates call in the allocator's place (in the release's), every other byte as it "
              "shipped; asked of the rows of the heap lists the kernel answered `true` for in the module as it shipped")
        print(f"   {'list':<11} {'changed':<8} {'made':>6} {'refused':>8} {'STILL TRUE':>11} {'no answer':>10} "
              f"{'refused with the routine own list still true':>46}")
        heaped = 0
        for hk in HEAP_OF.values():
            for what in ("alloc", "free"):
                if c[(hk, what, "made")]:
                    print(f"   {hk:<11} {what:<8} {c[(hk, what, 'made')]:>6} {c[(hk, what, 'refused')]:>8} "
                          f"{c[(hk, what, 'still')]:>11} {c[(hk, what, 'no answer')]:>10} {c[(hk, what, 'own')]:>46}")
                    heaped += c[(hk, what, "still")]
        kept_asked = sum(n for (k, name, what), n in c.items() if name == "free-kept" and what == "asked")
        kept = sum(n for (k, name, what), n in c.items() if name == "free-kept" and what == "kept")
        print(f"   still `true` though the allocator (the free routine) was changed: {heaped}; rows of a routine that "
              f"gives no block up, the free routine changed: {kept_asked}, still `true` {kept}")
        bad += heaped
        if kept != kept_asked:
            bad += 1
        print("== and a caller of the routine that makes an empty keyed table: in ONE function that calls each candidate "
              "with the room `the count, or 16`, the first 16 made 0, every other byte as it shipped; asked of the rows "
              "of the room list the kernel answered `true` for in the module as it shipped")
        print(f"   {'made':>6} {'refused':>8} {'STILL TRUE':>11} {'no answer':>10} "
              f"{'refused with the routine own list still true':>46}")
        if c[("roomask", "caller", "made")]:
            print(f"   {c[('roomask', 'caller', 'made')]:>6} {c[('roomask', 'caller', 'refused')]:>8} "
                  f"{c[('roomask', 'caller', 'still')]:>11} {c[('roomask', 'caller', 'no answer')]:>10} "
                  f"{c[('roomask', 'caller', 'own')]:>46}")
        bad += c[("roomask", "caller", "still")]
        print("== and what the module STARTS with, changed, every other byte as it shipped; asked of the rows of the "
              "start list the kernel answered `true` for in the module as it shipped")
        print(f"   {'change':<58} {'made':>6} {'refused':>8} {'STILL TRUE':>11} {'no answer':>10} "
              f"{'refused with every heap list row still true':>46}")
        for _j, (name, said) in sorted(START_CHANGES.items()):
            print(f"   {said:<58} {c[('start', name, 'made')]:>6} {c[('start', name, 'refused')]:>8} "
                  f"{c[('start', name, 'still')]:>11} {c[('start', name, 'no answer')]:>10} "
                  f"{c[('start', name, 'own')]:>46}")
            bad += c[("start", name, "still")]
            # a refusal that takes a heap list's row with it is not the start's alone
            if c[("start", name, "own")] != c[("start", name, "refused")]:
                print(f"      NOT EVERY REFUSAL of `{name}` left the heap lists' rows `true`")
                bad += 1
        print("== and the routine that takes a reference, and the floor, changed, every other byte as it shipped; "
              "asked of the rows the kernel answered `true` for in the module as it shipped")
        print(f"   {'change':<62} {'made':>6} {'refused':>8} {'STILL TRUE':>11} {'no answer':>10} "
              f"{'refused with the other list rows still true':>46}")
        for _j, (name, lk, _other, said) in sorted(FLOOR_CHANGES.items()):
            print(f"   {said:<62} {c[(lk, name, 'made')]:>6} {c[(lk, name, 'refused')]:>8} "
                  f"{c[(lk, name, 'still')]:>11} {c[(lk, name, 'no answer')]:>10} {c[(lk, name, 'own')]:>46}")
            bad += c[(lk, name, "still")]
            if c[(lk, name, "own")] != c[(lk, name, "refused")]:
                print(f"      NOT EVERY REFUSAL of `{name}` left the other list's rows `true`")
                bad += 1
        print("== and the count of the calls of one kind, under a change of the body the kernel's check of that kind "
              "reads (asked of the modules whose count of that kind is not 0 as shipped: the count must fall)")
        print(f"   {'change':<62} {'made':>6} {'fell':>8} {'DID NOT FALL':>13} {'no answer':>10}")
        for _j, (_k, name, said) in sorted(CALL_CHANGES.items()):
            print(f"   {said:<62} {c[('calls', name, 'made')]:>6} {c[('calls', name, 'refused')]:>8} "
                  f"{c[('calls', name, 'still')]:>13} {c[('calls', name, 'no answer')]:>10}")
            bad += c[("calls", name, "still")]
        # A control the kernel did not answer is not a control that was refused: the run stops unless
        # every change made was refused.
        made = sum(n for (k, name, what), n in c.items() if what == "made")
        refused = sum(n for (k, name, what), n in c.items() if what == "refused")
        print(f"   the controls together: {made} change(s) made, {refused} refused"
              + ("" if made == refused else " -- NOT ALL REFUSED"))
        if made != refused:
            bad += 1
        # ... and a run asked for controls (PART_MUTANTS) that made none has not shown anything refused.
        if made == 0 and os.environ.get("PART_MUTANTS"):
            print("   NO CONTROL CHANGE WAS MADE though controls were asked for")
            bad += 1
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
