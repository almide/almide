#!/usr/bin/env python3
"""Statements for proofs/GuardPartPrint.v, GuardPartCopy.v, GuardPartConcat.v, GuardPartStrEq.v,
GuardPartItoa.v, GuardPartRot.v, GuardPartSay.v, GuardPartBal.v, GuardPartIns.v, GuardPartPush8.v,
GuardPartMSet.v, GuardPartResv.v, GuardPartCmp.v, GuardPartInsWhole.v, GuardPartHash.v, GuardPartChars.v, GuardPartSHash.v and GuardPartMNew.v, one file per module: which functions of the module are the routine that prints a
line (crates/almide-wasi/src/wasi_shims.rs, `shim_print`), which are the routine that copies
bytes, which are the routine that joins two strings, which are the routine that says whether two
strings are equal, which are the routine that writes a number in decimal, which are one of the two
rotations of the keyed table's tree, which are the routine a string is printed through, which are
the routine that balances a node of that tree, which are the routine that puts a key in it, which
are the routine that adds an eight-byte value to a list, which are the routine that puts an entry's
key in a keyed table, which are the routine that makes room in a list, which are the routine
that orders two strings, which are the two routines of the hash table's places (put, look-up), and
which are the routine that counts a string's characters, which are the routine that hashes a
string's bytes, and which are the routine that makes an empty keyed table's tree.

  part_goals.py <tools dir> <out dir> [--mutants[=<n>]] <label>=<module.wasm> ...

Per module with a candidate, <out dir>/PT_<number>.v (the modules in the order given, from 0)
holds the module's own bytes and ONE computation of twenty-one lists, the module's trees read once
(proofs/GuardPartOnce.v: `Definition ANS := Eval vm_compute in (all_of wasm ASKED)`; each field of the
answer is, by that file's `all_print` .. `all_mnew`, the routine file's own list). Before, each list
was a computation of its own and read the module again; what each list is has not changed:

  Definition PCANDS : list cand := [(<function>, <descriptor>, <area's address>); ...].
  Definition PV := Eval vm_compute in (prints_all wasm PCANDS).
  Definition CCANDS : list Z := [<function>; ...].
  Definition CV := Eval vm_compute in (copies_all wasm CCANDS).
  Definition JCANDS : list (Z * Z) := [(<function>, <the function it calls>); ...].
  Definition JV := Eval vm_compute in (concats_all wasm JCANDS).
  Definition QCANDS : list (Z * Z) := [(<function>, <the function on its dead path>); ...].
  Definition QV := Eval vm_compute in (streqs_all wasm QCANDS).
  Definition ICANDS : list Z := [<function>; ...].
  Definition IV := Eval vm_compute in (itoas_all wasm ICANDS).
  Definition RCANDS : list (Z * Z) := [(<function>, <the offset of the child that comes up>); ...].
  Definition RV := Eval vm_compute in (rots_all wasm RCANDS).
  Definition SCANDS : list (Z * Z) := [(<function>, <the function it calls>); ...].
  Definition SV := Eval vm_compute in (says_print wasm SCANDS).
  Definition BCANDS : list (Z * Z * Z) := [(<function>, <the rotation it calls first>, <the other>); ...].
  Definition BV := Eval vm_compute in (bals_all wasm BCANDS).
  Definition NCANDS : list icand := [(<function>, <the comparison>, <the balancing routine>, <its two rotations>); ...].
  Definition NV := Eval vm_compute in (inss_whole wasm NCANDS).
  Definition P8CANDS : list pcand8 := [(<function>, <the allocator>, <the copying routine>, <the release>); ...].
  Definition P8V := Eval vm_compute in (push8s_all wasm P8CANDS).
  Definition MSCANDS : list mcand := [(<function>, <the allocator>, <the release>, <the insert routine>, <its four>); ...].
  Definition MSV := Eval vm_compute in (msets_whole wasm MSCANDS).
  Definition RSCANDS : list rcand := [(<function>, <the allocator>, <the copying routine>, <the exit>, <the release>, <the floor's global>); ...].
  Definition RSV := Eval vm_compute in (resvs_all wasm RSCANDS).
  Definition OCANDS : list Z := [<function>; ...].
  Definition OV := Eval vm_compute in (cmps_all wasm OCANDS).
  Definition HPCANDS : list Z := [<function>; ...].
  Definition HPV := Eval vm_compute in (hputs_all wasm HPCANDS).
  Definition HGCANDS : list (Z * Z) := [(<function>, <the global that holds the table>); ...].
  Definition HGV := Eval vm_compute in (hgets_all wasm HGCANDS).
  Definition CHCANDS : list Z := [<function>; ...].
  Definition CHV := Eval vm_compute in (chars_all wasm CHCANDS).
  Definition SHCANDS : list Z := [<function>; ...].
  Definition SHV := Eval vm_compute in (shashes_all wasm SHCANDS).
  Definition MNCANDS : list ncand := [(<function>, <the allocator>); ...].
  Definition MNV := Eval vm_compute in (mnews_all wasm MNCANDS).
  Definition KCANDS : list Z := [<the comparison of an insert candidate>; ...].
  (and, under 1017, which of KCANDS the kernel reads a tree for at all)

`prints_all`, `copies_all`, `concats_all`, `streqs_all`, `itoas_all`, `rots_all` and `says_print` have the kernel read the
module's trees from its bytes (GuardFunction.v's `module_tree`) and compare each candidate's tree,
instruction by instruction, with `print_tree <descriptor> <area's address>`, `copy_tree`,
`concat_tree <the function it calls>`, `streq_tree <the function on its dead path>`, `itoa_tree`,
`rot_tree <offset> <84 - offset>`, `say_tree <the function it calls>`, `bal_tree <the two rotations>`
(and those two functions' trees with the two rotations') or `ins_tree <the comparison> <itself> <the
balancing routine>` (and that routine's tree, and its two rotations', with theirs):
the trees `print_hands`, `copy_ends`, `concat_ends`, `streq_ends` and `itoa_ends` are proved about,
on the reference run. A `true` is, by the list's `_sound` theorem, `module_prints wasm f fd park`,
`module_copies wasm f`, `module_concats wasm f c`, `module_streqs wasm f x`, `module_itoas wasm f`,
`module_rots wasm f a`, `module_says wasm f c`, `module_bals wasm f ra rb` or
`module_inss wasm f cmp bal ra rb`, `module_push8s wasm f al cp dc`,
`module_msets wasm f al dc ins cmp bal ra rb`, `module_resvs wasm f al cp ex dc g` or `module_cmps wasm f`.

Each list is printed under a number of its own (1001 print, 1002 copy, 1003 concat, 1004 streq,
1005 itoa, 1006 rot, 1007 say, 1008 bal, 1009 ins, 1010 push8, 1011 mset, 1012 resv, 1013 cmp,
1014 hput, 1015 hget, 1016 chars, 1017 the comparisons read, 1018 shash, 1019 mnew, and -- asked of the
insert routine's and the put's own candidates, proofs/GuardPartInsStr.v -- 1020 the insert routine whose
comparison is the strings' order, 1021 the put whose insert routine's is; and the routines that call the
allocator, each asked whether its allocator has the allocator's body (and, where it gives a block up, its release
the free routine's): 1022 the put (proofs/GuardPartPutHeap.v), 1023 push8 and 1024 resv
(proofs/GuardPartGrowHeap.v), 1025 mnew (proofs/GuardPartMNewHeap.v), 1026 concat (proofs/GuardPartConcatHeap.v)):
that is how part_verdicts.py knows which list a row is of.

What this script chooses is which functions to ask about (and, for the first, with which two
numbers): by the number of parameters and of instructions and the first instructions. A wrong
guess is answered `false`; a function not guessed is not counted.

With `--mutants` each module (`--mutants=<n>`: every <n>th) is asked again with ONE byte of every candidate's body changed (its
place kept), once per kind of change. Every candidate must then be answered `false`
(part_verdicts.py checks that). The routines whose answer also looks at OTHER functions' bodies
(bal: its two rotations; ins: its balancing routine; push8 and resv: the copying routine; mset:
the insert routine) are changed ALONE, in files of their own (`_M5`..`_M9` bal, `_M10`..`_M14` ins,
`_M15`.. push8, `_M20`.. mset, `_M25`.. resv), so that a `false` there is of their own body.
`_M30` is the module with ONE load of each insert candidate's COMPARISON made the store of the same
width (its place kept) and every other byte as it shipped: the insert routine and the routine that
puts a key in a table must then be answered `false`, for the comparison is no longer a tree that
writes nothing -- while the kernel still reads a tree for it (list 1017).

Writes <out dir>/index.tsv:
  PT_<number>  <label>  print|copy|concat|streq|itoa|rot|say|bal|ins|push8|mset|resv|cmp|hput|hget|chars|shash|mnew  <function>  <position>  <loads and stores>  <alloc=<function>,release=<function> | ->
"""
import sys

# `--mutants` or `--mutants=<n>`: the one-byte changes, of every module or of every <n>th
EVERY = 0
for a_ in list(sys.argv):
    if a_ == "--mutants" or a_.startswith("--mutants="):
        EVERY = int(a_.split("=", 1)[1]) if "=" in a_ else 1
        sys.argv.remove(a_)
MUTANTS = EVERY > 0
# `--start-all`: the changes of the module's START (`_M43`..`_M47`, `_M51`, `_M52`) of EVERY module, whatever <n> is
START_ALL = "--start-all" in sys.argv
if START_ALL:
    sys.argv.remove("--start-all")
sys.path.insert(0, sys.argv[1])
import wasm_read as W

ACCESS = {0x28, 0x29, 0x2A, 0x2B, 0x2C, 0x2D, 0x2E, 0x2F, 0x30, 0x31, 0x32, 0x33, 0x34, 0x35,
          0x36, 0x37, 0x38, 0x39, 0x3A, 0x3B, 0x3C, 0x3D, 0x3E}
CHUNK = 4096
STORE_OF = {0x28: 0x36, 0x29: 0x37, 0x2D: 0x3A}      # a load -> the store of the same width
HEAD = """From Stdlib Require Import ZArith List Bool.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardModule GuardFunction GuardProvClosed GuardPartPrint GuardPartCopy GuardPartConcat GuardPartStrEq GuardPartItoa
  GuardPartRot GuardPartSay GuardPartEval GuardPartBal GuardPartIns GuardPartPush8 GuardPartMSet GuardPartResv GuardPartFuel GuardPartCmp
  GuardPartCopyRuns GuardPartGrow GuardPartInsWhole GuardPartHash GuardPartChars GuardPartSHash GuardPartOnce.
Import ListNotations.
Open Scope Z_scope.
"""
# One byte of the body changed, its place kept: (name, instruction, which byte of it).
# print: 14 the second `i32.const 65536`; 17 `i32.store offset=4`; 6 the first `br_if 1`;
#        22 the first `call 0`; 42 `i32.store8 offset=24`.
# copy:  1 `i32.const 16`; 11 `i32.const 8`; 16 `i64.load offset=0`; 51 `br_if 1`; 57 `i32.const 1`.
# concat: 1 `i32.load offset=4` (the first length); 21 `i32.const 12` (past the result's header);
#        29 `i32.const 16`; 41 `br_if 1`; 105 `local.get 3` (the second copy's length).
# streq: 8 `i32.load offset=4` (the first length); 15 `i32.const 0` (the answer to two lengths that
#        differ); 31 `i64.load offset=12`; 27 `br_if 1`; 53 `i32.const 1` (the answer at the end).
# itoa:  0 `i32.const 48` (where the text ends); 18 `i32.const 1` (a round's step); 32 `i64.const 10`
#        (the divisor); 38 `br_if 0`; 43 `i32.const 1` (the sign's step).
# rot:   5 `i32.load offset=44|40` (the child that comes up); 18 `i32.store offset=44|40` (the field
#        the crossing subtree is put in); 25 `i32.store offset=40|44` (the field the node is put in);
#        2 `i32.const 4` (a slot's sixteen bytes); 61 `i32.const 1` (one more than the taller).
# say:   1 `i32.const 12` (past the header); 4 `i32.load offset=4` (the length); 5 `call c`;
#        0 and 3 `local.get 0`.
# bal:   37 `i32.store offset=48` (the height); 63 `i32.const 1` (leans left by more than one);
#        104 the first `call`; 105 `i32.store offset=40` (the left field); 113 `i32.const -1`.
# ins:   4 `i32.load offset=28` (the count); 37 `i32.const 1` (a new node's height); 44 `i32.const 12`
#        (past the keys' header); 81 the `call` of itself on the left; 106 the `call` that balances.
# push8: 9 `i32.const 8` (the room wanted); 16 `i64.store offset=12`; 35 `i32.const 32` (the least
#        capacity); 45 `i32.const 12` (past the new block's header); 59 `i32.const 8` (the length's step).
# mset:  1 `i32.load offset=28` (the count); 9 `i32.const 24` (before the nodes); 38 `i32.store offset=32`
#        (the new room); 45 `i32.const 12` (past the keys' header); 60 `i32.load offset=24` (the root).
# resv:  9 `local.get 1` (the room wanted); 26 `i32.const 2` (four times); 39 `i32.const 12`; 48
#        `i32.store offset=4` (the length); 54 `i32.const 1` (a count of more than one).
# cmp:   1 `i32.load offset=4` (the first length); 22 `i32.const 12` (past the header); 20 `br_if 1`
#        (out of the walk); 40 `i32.const 1` (the answer at a larger byte); 58 `i32.const 0` (equal).
KINDS = {"print": [("chunk", 14, 1), ("length-offset", 17, -1), ("branch", 6, -1), ("callee", 22, -1),
                   ("newline-offset", 42, -1)],
         "copy": [("threshold", 1, -1), ("eight", 11, -1), ("load-offset", 16, -1), ("branch", 51, -1),
                  ("step", 57, -1)],
         "concat": [("length-offset", 1, -1), ("header", 21, -1), ("threshold", 29, -1), ("branch", 41, -1),
                    ("second-length", 105, -1)],
         "streq": [("length-offset", 8, -1), ("answer", 15, -1), ("header", 31, -1), ("branch", 27, -1),
                   ("last-answer", 53, -1)],
         "itoa": [("start", 0, -1), ("step", 18, -1), ("ten", 32, -1), ("branch", 38, -1), ("sign-step", 43, -1)],
         "rot": [("child-field", 5, -1), ("cross-store", 18, -1), ("back-store", 25, -1), ("slot-shift", 2, -1),
                 ("height-step", 61, -1)],
         "say": [("header", 1, -1), ("length-offset", 4, -1), ("callee", 5, -1), ("argument", 0, -1),
                 ("second-argument", 3, -1)],
         "bal": [("height-store", 37, -1), ("left-test", 63, -1), ("first-callee", 104, -1), ("child-store", 105, -1),
                 ("right-test", 113, -1)],
         "ins": [("count-offset", 4, -1), ("leaf-height", 37, -1), ("key-header", 44, -1), ("left-callee", 81, -1),
                 ("bal-callee", 106, -1)],
         "push8": [("room", 9, -1), ("value-offset", 16, -1), ("least", 35, -1), ("header", 45, -1),
                   ("length-step", 59, -1)],
         "mset": [("count-offset", 1, -1), ("before-nodes", 9, -1), ("room-store", 38, -1), ("key-header", 45, -1),
                  ("root-offset", 60, -1)],
         "resv": [("wanted", 9, -1), ("four-times", 26, -1), ("header", 39, -1), ("length-store", 48, -1),
                  ("shared-test", 54, -1)],
         "cmp": [("length-offset", 1, -1), ("header", 22, -1), ("branch", 20, -1), ("answer", 40, -1),
                 ("equal-answer", 58, -1)],
         # hput: 1 `i32.load offset=12` (the mask); 19 `i32.const 3` (a pair's eight bytes); 23 `i32.load
         #       offset=20` (the key word); 30 `i32.store offset=24` (the value); 48 `i32.store offset=16` (the count).
         "hput": [("mask-offset", 1, -1), ("pair-shift", 19, -1), ("key-offset", 23, -1), ("value-store", 30, -1),
                  ("count-store", 48, -1)],
         # hget: 8 the mask; 26 `i32.const 3`; 30 the key word; 42 `i32.load offset=24` (the value); 46 `i32.const 1`
         #       (the walk's step).
         "hget": [("mask-offset", 8, -1), ("pair-shift", 26, -1), ("key-offset", 30, -1), ("value-offset", 42, -1),
                  ("step", 46, -1)],
         # chars: 1 `i32.load offset=4` (the length); 16 `i32.load8_u offset=12` (a byte); 17 `i32.const 192` (the top
         #        two bits); 19 `i32.const 128` (a continuation byte's); 28 `i32.const 1` (the walk's step).
         "chars": [("length-offset", 1, -1), ("byte-offset", 16, -1), ("top-bits", 17, -1), ("continuation", 19, -1),
                   ("step", 28, -1)],
         # shash: 1 `i32.load offset=4` (the length); 17 `i64.load offset=8` (a word); 19 `i64.const 2654435761`;
         #        23 `i32.const 8` (the walk's step); 51 `i64.const 32` (the last mixing's shift).
         "shash": [("length-offset", 1, -1), ("word-offset", 17, -1), ("constant", 19, -1), ("step", 23, -1),
                   ("mixing-shift", 51, -1)],
         # mnew:  0 `i32.const 24` (the bytes before the nodes); 10 `i32.const 12` (past the header); 13 `i32.const 40`
         #        (how many bytes are made zero); 17 `i32.store offset=16` (the mark); 20 `i32.store offset=32` (the room).
         "mnew": [("before-nodes", 0, -1), ("header", 10, -1), ("zeroed", 13, -1), ("mark-offset", 17, -1),
                  ("room-offset", 20, -1)]}
# changed alone, in files of their own (their answer also looks at other functions' bodies)
SOLO = ["bal", "ins", "push8", "mset", "resv"]


def lit(bs):
    return "[" + "; ".join(str(x) for x in bs) + "]" if len(bs) else "(@nil Z)"


def candidates(m):
    """(kind, position, function, instructions, descriptor, area's address) per function guessed."""
    out = []
    bals = {}       # a balancing routine guessed -> its two rotations
    for k in range(len(m.bodies)):
        try:
            ins = W.instructions(m, k)
        except (W.Unread, IndexError):
            continue
        calls = [x.imm for x in ins if x.op == 0x10]
        if (len(ins) == 164 and m.nparams(k) == 2 and len(calls) == 4 and calls[0] == calls[3]
                and calls[1] == calls[2] and all(isinstance(c, int) for c in calls)):
            bals[m.nimp + k] = (calls[0], calls[1])
    inss = {}       # an insert routine guessed -> (its comparison, its balancing routine)
    for k in range(len(m.bodies)):
        try:
            ins = W.instructions(m, k)
        except (W.Unread, IndexError):
            continue
        calls = [x.imm for x in ins if x.op == 0x10]
        if (len(ins) == 108 and m.nparams(k) == 7 and len(calls) == 4 and all(isinstance(c, int) for c in calls)
                and calls[1] == calls[2] == m.nimp + k):
            inss[m.nimp + k] = (calls[0], calls[3])
    for k in range(len(m.bodies)):
        try:
            ins = W.instructions(m, k)
        except (W.Unread, IndexError):
            continue
        np_ = m.nparams(k)
        if (len(ins) == 56 and np_ == 2 and ins[0].op == 0x41 and (ins[1].op, ins[1].imm) == (0x21, 3)
                and ins[18].op == 0x41 and isinstance(ins[0].imm, int) and isinstance(ins[18].imm, int)):
            out.append(("print", k, m.nimp + k, ins, ins[18].imm, ins[0].imm))
        elif (len(ins) == 74 and np_ == 3 and (ins[0].op, ins[0].imm) == (0x20, 2)
              and (ins[1].op, ins[1].imm) == (0x41, 16) and ins[71].op == 0xFC):
            out.append(("copy", k, m.nimp + k, ins, None, None))
        elif (len(ins) == 110 and np_ == 2 and (ins[0].op, ins[0].imm) == (0x20, 0)
              and (ins[1].op, ins[2].op, ins[2].imm) == (0x28, 0x21, 2) and ins[18].op == 0x10
              and isinstance(ins[18].imm, int) and ins[61].op == 0xFC and ins[106].op == 0xFC):
            out.append(("concat", k, m.nimp + k, ins, ins[18].imm, None))    # (.., the function it calls, -)
        elif (len(ins) == 79 and np_ == 2 and (ins[0].op, ins[0].imm) == (0x20, 0)
              and (ins[1].op, ins[1].imm) == (0x20, 1) and ins[2].op == 0x46 and ins[76].op == 0x10
              and isinstance(ins[76].imm, int) and ins[77].op == 0x00):
            out.append(("streq", k, m.nimp + k, ins, ins[76].imm, None))     # (.., the function on its dead path, -)
        elif (len(ins) == 54 and np_ == 1 and (ins[0].op, ins[0].imm) == (0x41, 48)
              and (ins[1].op, ins[1].imm) == (0x21, 1) and ins[4].op == 0x53 and ins[33].op == 0x7F):
            out.append(("itoa", k, m.nimp + k, ins, None, None))
        elif (len(ins) == 104 and np_ == 2 and (ins[0].op, ins[0].imm) == (0x20, 0) and ins[5].op == 0x28
              and ins[5].imm in (40, 44) and ins[18].op == 0x36 and ins[25].op == 0x36
              and not any(x.op in (0x10, 0x11, 0x02, 0x03, 0x04) for x in ins)):
            out.append(("rot", k, m.nimp + k, ins, ins[5].imm, None))      # (.., the child's offset, -)
        elif (len(ins) == 7 and np_ == 1 and [x.op for x in ins[:6]] == [0x20, 0x41, 0x6A, 0x20, 0x28, 0x10]
              and ins[1].imm == 12 and ins[4].imm == 4 and isinstance(ins[5].imm, int)):
            out.append(("say", k, m.nimp + k, ins, ins[5].imm, None))      # (.., the function it calls, -)
        elif (m.nimp + k) in bals:
            out.append(("bal", k, m.nimp + k, ins, bals[m.nimp + k][0], bals[m.nimp + k][1]))
        elif (m.nimp + k) in inss:
            # (.., (the comparison, the balancing routine), that routine's two rotations)
            cmp_, bal_ = inss[m.nimp + k]
            out.append(("ins", k, m.nimp + k, ins, (cmp_, bal_), bals.get(bal_, (0, 0))))
        elif len(ins) == 66 and np_ == 2 and (ins[1].op, ins[1].imm) == (0x28, 4):
            calls = [x.imm for x in ins if x.op == 0x10]
            globs = [x.imm for x in ins if x.op == 0x23]
            if len(calls) == 3 and all(isinstance(c, int) for c in calls) and ins[16].op == 0x37:
                out.append(("push8", k, m.nimp + k, ins, tuple(calls), None))      # (.., (alloc, copy, release), -)
            elif len(calls) == 4 and len(globs) == 1 and all(isinstance(c, int) for c in calls + globs):
                out.append(("resv", k, m.nimp + k, ins, tuple(calls), globs[0]))   # (.., (alloc, copy, exit, release), floor)
        elif (len(ins) == 68 and np_ == 2 and [x.op for x in ins[:6]] == [0x20, 0x28, 0x21, 0x20, 0x28, 0x21]
              and ins[1].imm == 4 and ins[4].imm == 4 and sum(1 for x in ins if x.op == 0x03) == 1
              and not any(x.op in (0x10, 0x11) for x in ins)):
            out.append(("cmp", k, m.nimp + k, ins, None, None))
        elif (len(ins) == 62 and np_ == 3 and (ins[0].op, ins[0].imm) == (0x20, 0) and (ins[1].op, ins[1].imm) == (0x28, 12)
              and (ins[6].op, ins[6].imm) == (0x41, 2654435761) and not any(x.op in (0x10, 0x11) for x in ins)):
            out.append(("hput", k, m.nimp + k, ins, None, None))
        elif (len(ins) == 55 and np_ == 1 and ins[0].op == 0x23 and isinstance(ins[0].imm, int)
              and (ins[13].op, ins[13].imm) == (0x41, 2654435761) and not any(x.op in (0x10, 0x11) for x in ins)):
            out.append(("hget", k, m.nimp + k, ins, ins[0].imm, None))      # (.., the global that holds the table, -)
        elif (len(ins) == 36 and np_ == 1 and (ins[1].op, ins[1].imm) == (0x28, 4) and (ins[16].op, ins[16].imm) == (0x2D, 12)
              and (ins[17].op, ins[17].imm) == (0x41, 192) and (ins[19].op, ins[19].imm) == (0x41, 128)
              and sum(1 for x in ins if x.op == 0x03) == 1 and not any(x.op in (0x10, 0x11) for x in ins)):
            out.append(("chars", k, m.nimp + k, ins, None, None))
        elif (len(ins) == 61 and np_ == 1 and (ins[1].op, ins[1].imm) == (0x28, 4) and ins[17].op == 0x29
              and (ins[19].op, ins[19].imm) == (0x42, 2654435761) and sum(1 for x in ins if x.op == 0x03) == 1
              and not any(x.op in (0x10, 0x11) for x in ins)):
            out.append(("shash", k, m.nimp + k, ins, None, None))
        elif (len(ins) == 23 and np_ == 1
              and [x.op for x in ins[:8]] == [0x41, 0x20, 0x41, 0x6A, 0x41, 0x74, 0x6A, 0x10] and ins[0].imm == 24
              and isinstance(ins[7].imm, int) and ins[14].op == 0xFC):
            out.append(("mnew", k, m.nimp + k, ins, ins[7].imm, None))       # (.., the allocator, -)
        elif len(ins) == 70 and np_ == 5 and (ins[1].op, ins[1].imm) == (0x28, 28):
            calls = [x.imm for x in ins if x.op == 0x10]
            if len(calls) == 3 and all(isinstance(c, int) for c in calls):
                cmp_, bal_ = inss.get(calls[2], (0, 0))
                # (.., (alloc, release, insert), the insert routine's (comparison, balancing routine, its rotations))
                out.append(("mset", k, m.nimp + k, ins, tuple(calls), (cmp_, bal_) + bals.get(bal_, (0, 0))))
    return out


def first_segment_offset(b):
    """(start, end) of the bytes of the constant offset of the module's first data segment, when that segment is
    an active one of memory 0 (`0x00 ; i32.const z ; end`); None otherwise."""
    p = 8
    while p < len(b):
        sid = b[p]
        size, p = W.uleb(b, p + 1)
        if sid == 11:
            n, q = W.uleb(b, p)
            if n == 0 or b[q] != 0x00 or b[q + 1] != 0x41:
                return None
            lo = hi = q + 2
            while b[hi] & 0x80:
                hi += 1
            hi += 1
            return (lo, hi) if b[hi] == 0x0B else None
        p += size
    return None


def sleb_fixed(v, w):
    """`v` (0 <= v < 2^(7w-1)) as a signed LEB128 of exactly `w` bytes."""
    return bytes([((v >> (7 * i)) & 0x7F) | 0x80 for i in range(w - 1)] + [(v >> (7 * (w - 1))) & 0x7F])


def global_init_span(b, k):
    """(start, end) of the bytes of the constant in the initializer `i32.const z ; end` of the module's k-th
    DEFINED global, when it is an i32 so started; None otherwise."""
    p = 8
    while p < len(b):
        sid = b[p]
        size, p = W.uleb(b, p + 1)
        if sid == 6:
            n, q = W.uleb(b, p)
            if not 0 <= k < n:
                return None
            for i in range(n):
                vt = b[q]
                q += 2
                op = b[q]
                if op in (0x41, 0x42):
                    lo = hi = q + 1
                    while b[hi] & 0x80:
                        hi += 1
                    hi += 1
                    if b[hi] != 0x0B:
                        return None
                    if i == k:
                        return (lo, hi) if (op == 0x41 and vt == 0x7F) else None
                    q = hi + 1
                elif op in (0x43, 0x44):
                    q += 1 + (4 if op == 0x43 else 8)
                    if b[q] != 0x0B or i == k:
                        return None
                    q += 1
                elif op == 0x23:
                    _, q = W.uleb(b, q + 1)
                    if b[q] != 0x0B or i == k:
                        return None
                    q += 1
                else:
                    return None
            return None
        p += size
    return None


def with_start_section(b, f):
    """The module's bytes with a start section `(start f)` put in before its element or code section; None
    when it has one already or has neither section."""
    p = 8
    while p < len(b):
        sid = b[p]
        size, q = W.uleb(b, p + 1)
        if sid == 8:
            return None
        if sid in (9, 10):
            idx = bytearray()
            v = f
            while True:
                idx.append((v & 0x7F) | (0x80 if v > 0x7F else 0))
                v >>= 7
                if not v:
                    break
            return bytes(b[:p]) + bytes([8, len(idx)]) + bytes(idx) + bytes(b[p:])
        p = q + size
    return None


def uleb_enc(v):
    """`v` (>= 0) as an unsigned LEB128."""
    out = bytearray()
    while True:
        b7 = v & 0x7F
        v >>= 7
        out.append(b7 | (0x80 if v else 0))
        if not v:
            return bytes(out)


def sleb_dec(b, p):
    """The signed LEB128 at `p`."""
    v = sh = 0
    while True:
        x = b[p]
        p += 1
        v |= (x & 0x7F) << sh
        sh += 7
        if not x & 0x80:
            return v - (1 << sh) if x & 0x40 else v


def with_one_page(b):
    """The module's bytes with the pages its (first) memory starts with made 1; None when it has no memory
    section, the entry's flag is not 0 or 1, or it starts with one page or none already."""
    p = 8
    while p < len(b):
        sid = b[p]
        size, q = W.uleb(b, p + 1)
        if sid == 5:
            n, r = W.uleb(b, q)
            if n < 1 or b[r] not in (0, 1):
                return None
            mn, e = W.uleb(b, r + 1)
            if mn <= 1:
                return None
            body = bytes(b[q:r + 1]) + b"\x01" + bytes(b[e:q + size])
            return bytes(b[:p]) + bytes([5]) + uleb_enc(len(body)) + body + bytes(b[q + size:])
        p = q + size
    return None


def with_memory_import(b):
    """The module's bytes with `(import "m" "m" (memory 1))` put in after its other imports (in a new import
    section when it has none): memory 0 is then the host's and the module's own is memory 1. No function's index
    moves (a memory import takes none)."""
    entry = bytes([1, 0x6D, 1, 0x6D, 2, 0, 1])
    p = 8
    while p < len(b):
        sid = b[p]
        size, q = W.uleb(b, p + 1)
        if sid == 2:
            n, r = W.uleb(b, q)
            body = uleb_enc(n + 1) + bytes(b[r:q + size]) + entry
            return bytes(b[:p]) + bytes([2]) + uleb_enc(len(body)) + body + bytes(b[q + size:])
        if sid > 2:
            body = uleb_enc(1) + entry
            return bytes(b[:p]) + bytes([2]) + uleb_enc(len(body)) + body + bytes(b[p:])
        p = q + size
    return None


def start_controls(out, goal, m, data, cs):
    """Seven changes of what the module STARTS with, every other byte as it shipped; each is asked the whole list
    again (part_verdicts.py: a row of the start list `true` as shipped must be `false`, and every row of a heap
    list `true` as shipped still `true` -- the refusal is the start's, not the allocator's body's).
      _M43  the first data segment's offset made 96 (below the hundred the heap's invariant keeps clear)
      _M44  the initial value of the global the allocator reads first made 99 (below that hundred)
      _M45  that initial value made 100: under the end of the first data segment (written when it holds a byte)
      _M46  the first data segment made a passive one (its flag 1): the kernel does not read the data section
      _M47  a start section `(start <the allocator>)` put in: instantiating the module would run its code
      _M51  the pages the memory starts with made 1 (written when the frontier starts past one page: it then
            starts past the end of the memory)
      _M52  a memory import put in beside the module's own memory: memory 0 is then the host's"""
    als = sorted({d1[0] for kind, _k, _f, _i, d1, _d2 in cs if kind in ("push8", "resv", "mset")}
                 | {d1 for kind, _k, _f, _i, d1, _d2 in cs if kind in ("mnew", "concat")} | set(EXTRA_ALLOCS))
    if not als:
        return
    try:
        at = first_segment_offset(data)
    except IndexError:
        at = None
    if at is not None:
        lo, hi = at
        b = bytearray(data)
        if hi - lo == 1:
            b[lo] = 0x60          # one byte holds no 96: -32, which is far above the frontier
        else:
            b[lo] = 0xE0
            for i in range(lo + 1, hi - 1):
                b[i] = 0x80
            b[hi - 1] = 0x00
        if bytes(b) != data:
            write(f"{out}/{goal}_M43.v", bytes(b), cs)
        # the same segment made passive: its flag is two bytes before its offset's constant
        if data[lo - 2] == 0x00:
            b = bytearray(data)
            b[lo - 2] = 0x01
            write(f"{out}/{goal}_M46.v", bytes(b), cs)
    # the global the (first) allocator's body reads first
    gl = None
    j = als[0] - m.nimp
    if 0 <= j < len(m.bodies):
        try:
            gl = next((x.imm for x in W.instructions(m, j) if x.op == 0x23), None)
        except Exception:
            gl = None
    span = global_init_span(data, gl - m.globals_imported) if gl is not None else None
    if span is not None:
        lo, hi = span
        w = hi - lo
        b = bytearray(data)
        b[lo:hi] = bytes([0x63]) if w == 1 else sleb_fixed(99, w)
        if bytes(b) != data:
            write(f"{out}/{goal}_M44.v", bytes(b), cs)
        try:
            seg_len = W.uleb(data, at[1] + 1)[0] if at is not None else 0
        except IndexError:
            seg_len = 0
        if w >= 2 and seg_len > 0:
            b = bytearray(data)
            b[lo:hi] = sleb_fixed(100, w)
            if bytes(b) != data:
                write(f"{out}/{goal}_M45.v", bytes(b), cs)
    started = with_start_section(data, als[0])
    if started is not None:
        write(f"{out}/{goal}_M47.v", started, cs)
    if span is not None and sleb_dec(data, span[0]) > 65536:
        one = with_one_page(data)
        if one is not None:
            write(f"{out}/{goal}_M51.v", one, cs)
    imported = with_memory_import(data)
    if imported is not None:
        write(f"{out}/{goal}_M52.v", imported, cs)


# The functions of the module being written whose instructions are those of an allocator some module's
# routines name (set a module by `main`): `starts_ok` is asked of them too -- a module whose own routines
# name no allocator has one all the same when it takes blocks some other way.
EXTRA_ALLOCS = []

# The routine that takes a reference (proofs/GuardPartInc.v's `inc_tree`, whatever its global): (opcode,
# immediate or None for "any"). The functions of the module being written with these instructions (set a module
# by `main`) are the candidates `inc_shape` is asked of -- the kernel's answer is the row, not this pattern.
INC = [(0x20, 0), (0x23, None), (0x49, None), (0x04, 0x40), (0x0F, None), (0x0B, None), (0x20, 0), (0x20, 0),
       (0x28, 0), (0x41, 1), (0x6A, None), (0x36, 0), (0x0B, None)]
INCS = []


def is_inc(ins):
    if len(ins) != len(INC):
        return False
    return all(x.op == op and (imm is None or x.imm == imm) for x, (op, imm) in zip(ins, INC))


def floor_pairs(cs):
    """(the routine that gives a block up, the allocator) of every candidate for the push and for the routine
    that keeps room. (The put names the free routine itself in that place: it tests no floor.)"""
    return ({(d1[2], d1[0]) for kind, _k, _f, _i, d1, _d2 in cs if kind == "push8"}
            | {(d1[3], d1[0]) for kind, _k, _f, _i, d1, _d2 in cs if kind == "resv"})


def floor_controls(out, goal, m, data, cs):
    """Two changes more, every other byte as it shipped (part_verdicts.py):
      _M48  the `i32.add` of every candidate for the routine that takes a reference made `i32.sub`: a row of that
            routine's list `true` as shipped must be `false`
      _M49  for each global a function of the floor list reads first, ONE `global.set` of some body made a set of
            that global: every row of the floor list `true` as shipped must be `false` (the module so changed need
            not validate -- a floor's global is not one that may be set; the kernel's check reads the bodies)"""
    if INCS:
        b = bytearray(data)
        for f in INCS:
            b[W.instructions(m, f - m.nimp)[10].at] = 0x6B
        write(f"{out}/{goal}_M48.v", bytes(b), cs)
    gds = set()
    for f in sorted({f for f, _al in floor_pairs(cs)} | set(INCS)):
        j = f - m.nimp
        if not 0 <= j < len(m.bodies):
            continue
        try:
            g = next((x.imm for x in W.instructions(m, j) if x.op == 0x23), None)
        except Exception:
            g = None
        if g is not None:
            gds.add(g)
    if not gds or any(g >= 128 for g in gds):
        return
    sets = []
    for j in range(len(m.bodies)):
        try:
            body = W.instructions(m, j)
        except Exception:
            continue
        sets += [x for x in body if x.op == 0x24 and x.end - x.at == 2 and x.imm not in gds]
    if len(sets) < len(gds):
        return
    b = bytearray(data)
    for g, x in zip(sorted(gds), sets):
        b[x.at + 1] = g
    write(f"{out}/{goal}_M49.v", bytes(b), cs)


def named_allocators(m, cs):
    out = set()
    for kind, _k, _f, _i, d1, _d2 in cs:
        a = d1[0] if kind in ("push8", "resv", "mset") else d1 if kind in ("mnew", "concat") else None
        if isinstance(a, int):
            out.add(a)
    return out


def write(path, data, cs):
    chunks = [data[i:i + CHUNK] for i in range(0, len(data), CHUNK)]
    pc = [(f, fd, park) for kind, _k, f, _i, fd, park in cs if kind == "print"]
    cc = [f for kind, _k, f, _i, _fd, _park in cs if kind == "copy"]
    jc = [(f, callee) for kind, _k, f, _i, callee, _park in cs if kind == "concat"]
    qc = [(f, callee) for kind, _k, f, _i, callee, _park in cs if kind == "streq"]
    ic = [f for kind, _k, f, _i, _fd, _park in cs if kind == "itoa"]
    rc = [(f, a) for kind, _k, f, _i, a, _park in cs if kind == "rot"]
    pof = {f: (fd, park) for f, fd, park in pc}      # a print routine guessed -> (its descriptor, its iovec's address)
    sc = [(f, c) + pof.get(c, (0, 0)) for kind, _k, f, _i, c, _park in cs if kind == "say"]
    bc = [(f, ra, rb) for kind, _k, f, _i, ra, rb in cs if kind == "bal"]
    nc_ = [(f, d1[0], d1[1], d2[0], d2[1]) for kind, _k, f, _i, d1, d2 in cs if kind == "ins"]
    p8 = [(f,) + d1 for kind, _k, f, _i, d1, _d2 in cs if kind == "push8"]
    ms = [(f,) + d1 + d2 for kind, _k, f, _i, d1, d2 in cs if kind == "mset"]
    rs = [(f,) + d1 + (d2,) for kind, _k, f, _i, d1, d2 in cs if kind == "resv"]
    oc = [f for kind, _k, f, _i, _d1, _d2 in cs if kind == "cmp"]
    hp = [f for kind, _k, f, _i, _d1, _d2 in cs if kind == "hput"]
    hg = [(f, g) for kind, _k, f, _i, g, _d2 in cs if kind == "hget"]
    ch = [f for kind, _k, f, _i, _d1, _d2 in cs if kind == "chars"]
    kc = sorted({d1[0] for kind, _k, _f, _i, d1, _d2 in cs if kind == "ins"})
    sh = [f for kind, _k, f, _i, _d1, _d2 in cs if kind == "shash"]
    mn = [(f, al) for kind, _k, f, _i, al, _d2 in cs if kind == "mnew"]
    # the functions the candidates name as their allocator: proofs/GuardPartHeapStart.v's `starts_ok` is asked of each
    al_ = sorted({d1[0] for kind, _k, _f, _i, d1, _d2 in cs if kind in ("push8", "resv", "mset")}
                 | {d1 for kind, _k, _f, _i, d1, _d2 in cs if kind in ("mnew", "concat")} | set(EXTRA_ALLOCS))
    # the candidates for the routine that takes a reference, and the pairs (a function that tests a floor, an
    # allocator) proofs/GuardPartOnce.v's `floors_of` is asked of: each routine that gives a block up with the
    # allocator its caller names, and each candidate for the routine that takes a reference with every allocator
    ic_ = sorted(set(INCS))
    fl_ = sorted(floor_pairs(cs) | {(i, a) for i in ic_ for a in al_})

    def tups(rows):
        return "[" + "; ".join("(" + ", ".join(str(v) for v in c) + ")" for c in rows) + "]"

    with open(path, "w", encoding="utf-8") as o:
        o.write(HEAD)
        o.write("".join(f"Definition wasm_{i} : list Z := {lit(c)}.\n" for i, c in enumerate(chunks)))
        o.write("Definition wasm : list Z := " + " ++ ".join(f"wasm_{i}" for i in range(len(chunks))) + ".\n")
        # every list at once, the module's trees read once (proofs/GuardPartOnce.v's `all_of`; each field of the
        # answer IS that routine file's own list: `all_print`, ..., `all_shash`)
        o.write("Definition ASKED : asked := mkQ\n  " + "\n  ".join(
            [tups(pc), lit(cc), tups(jc), tups(qc), lit(ic), tups(rc), tups(sc), tups(bc), tups(nc_), tups(p8), tups(ms),
             tups(rs), lit(oc), lit(hp), tups(hg), lit(ch), lit(sh), lit(kc), tups(mn), lit(al_), lit(ic_),
             tups(fl_)]) + ".\n")
        o.write("Definition ANS : answers := Eval vm_compute in (all_of wasm ASKED).\n")
        o.write("Example ans_ok : all_of wasm ASKED = ANS.\n"
                "Proof. vm_cast_no_check (@eq_refl answers ANS). Qed.\n")
        # each list under a number of its own: part_verdicts.py reads a row as of the list it stands in
        for number, field in ((1001, "a_print"), (1002, "a_copy"), (1003, "a_concat"), (1004, "a_streq"),
                              (1005, "a_itoa"), (1006, "a_rot"), (1007, "a_say"), (1008, "a_bal"), (1009, "a_ins"),
                              (1010, "a_push8"), (1011, "a_mset"), (1012, "a_resv"), (1013, "a_cmp"),
                              (1014, "a_hput"), (1015, "a_hget"), (1016, "a_chars"), (1017, "a_kread"),
                              (1018, "a_shash"), (1019, "a_mnew"), (1020, "a_insstr"), (1021, "a_msetstr"),
                              (1022, "a_msetheap"), (1023, "a_push8heap"), (1024, "a_resvheap"),
                              (1025, "a_mnewheap"), (1026, "a_concatheap"), (1027, "a_roomask"),
                              (1028, "a_roomcount"), (1029, "a_start"), (1030, "a_bodies"), (1031, "a_room"),
                              (1032, "a_inc"), (1033, "a_floor"), (1034, "a_reads"), (1035, "a_calls"),
                              (1036, "a_leaves"), (1037, "a_closed"), (1038, "a_guard")):
            o.write(f"Eval vm_compute in ({number}, {field} ANS).\n")


def main():
    out = sys.argv[2]
    n, written = 0, 0
    nc = {"print": 0, "copy": 0, "concat": 0, "streq": 0, "itoa": 0, "rot": 0, "say": 0, "bal": 0, "ins": 0, "push8": 0, "mset": 0, "resv": 0, "cmp": 0, "hput": 0, "hget": 0, "chars": 0, "shash": 0, "mnew": 0}
    # a first reading of every module: the opcodes of the bodies the routines name as their allocator
    sigs = set()
    for spec in sys.argv[3:]:
        try:
            m = W.Module(spec.split("=", 1)[1])
        except Exception:
            continue
        for a in named_allocators(m, candidates(m)):
            if 0 <= a - m.nimp < len(m.bodies):
                try:
                    sigs.add(tuple(x.op for x in W.instructions(m, a - m.nimp)))
                except Exception:
                    pass
    shaped = {"modules": 0, "functions": 0, "new modules": 0, "inc modules": 0, "inc functions": 0}
    with open(f"{out}/index.tsv", "w", encoding="utf-8") as idx:
        for spec in sys.argv[3:]:
            label, wasm = spec.split("=", 1)
            goal = f"PT_{n:05d}"
            n += 1
            try:
                m = W.Module(wasm)
            except Exception as e:      # an unreadable module is named and skipped
                print(f"{label}: unread ({type(e).__name__})")
                continue
            cs = candidates(m)
            if not cs:
                continue
            EXTRA_ALLOCS.clear()
            INCS.clear()
            for j in range(len(m.bodies)):
                try:
                    body = W.instructions(m, j)
                except Exception:
                    continue
                if tuple(x.op for x in body) in sigs:
                    EXTRA_ALLOCS.append(m.nimp + j)
                if is_inc(body):
                    INCS.append(m.nimp + j)
            if INCS:
                shaped["inc modules"] += 1
                shaped["inc functions"] += len(INCS)
            if EXTRA_ALLOCS:
                shaped["modules"] += 1
                shaped["functions"] += len(EXTRA_ALLOCS)
                shaped["new modules"] += 0 if named_allocators(m, cs) else 1
            data = bytes(m.bytes)
            write(f"{out}/{goal}.v", data, cs)
            written += 1
            for kind, k, f, ins, d1, _park in cs:
                nc[kind] += 1
                acc = sum(1 for x in ins if x.op in ACCESS)
                # the functions called in the allocator's and the release's place (yard_sum.py puts the numbers
                # against row 1's proven routines; nothing is asked of the kernel about them)
                # ... and, of the insert routine and the put, the function called in the comparison's place
                # (yard_sum.py looks whether the kernel answered `true` for it in `cmps_all`).
                roles = {"push8": lambda c, p: f"alloc={c[0]},release={c[2]}",
                         "resv": lambda c, p: f"alloc={c[0]},release={c[3]}",
                         "mset": lambda c, p: f"alloc={c[0]},release={c[1]},cmp={p[0]}",
                         "ins": lambda c, p: f"cmp={c[0]}",
                         "mnew": lambda c, p: f"alloc={c}"}.get(kind, lambda c, p: "-")(d1, _park)
                idx.write(f"{goal}\t{label}\t{kind}\t{f}\t{k}\t{acc}\t{roles}\n")
            if MUTANTS and (n - 1) % EVERY == 0:
                for j in range(5):
                    b = bytearray(data)
                    for kind, _k, _f, ins, _fd, _park in cs:
                        if kind in SOLO:
                            continue
                        _name, at, which = KINDS[kind][j]
                        x = ins[at]
                        b[x.at + which if which >= 0 else x.end + which] ^= 0x01
                    write(f"{out}/{goal}_M{j}.v", bytes(b), cs)
                for si, solo in enumerate(SOLO):
                    if not any(c[0] == solo for c in cs):
                        continue
                    for j in range(5):
                        b = bytearray(data)
                        for kind, _k, _f, ins, _fd, _park in cs:
                            if kind != solo:
                                continue
                            _name, at, which = KINDS[kind][j]
                            x = ins[at]
                            b[x.at + which if which >= 0 else x.end + which] ^= 0x01
                        write(f"{out}/{goal}_M{5 + 5 * si + j}.v", bytes(b), cs)
                # the comparison of each insert candidate: ONE load made the store of the same width. Written only
                # when EVERY insert candidate's comparison has such a load (else one of them would be as it shipped).
                b = bytearray(data)
                cmps = sorted({d1[0] for kind, _k, _f, _i, d1, _d2 in cs if kind == "ins"})
                changed = 0
                for cmp_ in cmps:
                    j = cmp_ - m.nimp
                    if not 0 <= j < len(m.bodies):
                        continue
                    try:
                        body = W.instructions(m, j)
                    except Exception:
                        continue
                    for x in body:
                        if x.op in STORE_OF:      # i32.load -> i32.store; i64.load -> i64.store; i32.load8_u -> i32.store8
                            b[x.at] = STORE_OF[x.op]
                            changed += 1
                            break
                if cmps and changed == len(cmps):
                    write(f"{out}/{goal}_M30.v", bytes(b), cs)
                # the allocator's own body (`_M40`), the free routine's (`_M41`): the offset of ONE `i32.store` of
                # every function the candidates call in the allocator's (the release's) place changed, every other
                # byte as it shipped. Written only when every such function has a store.
                als, dcs = set(), set()
                for kind, _k, _f, _i, d1, _d2 in cs:
                    if kind == "push8":
                        als.add(d1[0]); dcs.add(d1[2])
                    elif kind == "resv":
                        als.add(d1[0]); dcs.add(d1[3])
                    elif kind == "mset":
                        als.add(d1[0]); dcs.add(d1[1])
                    elif kind in ("mnew", "concat"):
                        als.add(d1)
                for tag, fns in (("40", sorted(als)), ("41", sorted(dcs))):
                    b = bytearray(data)
                    changed = 0
                    for g in fns:
                        j = g - m.nimp
                        if not 0 <= j < len(m.bodies):
                            continue
                        try:
                            body = W.instructions(m, j)
                        except Exception:
                            continue
                        for x in body:
                            if x.op == 0x36:
                                b[x.end - 1] ^= 0x01
                                changed += 1
                                break
                    if fns and changed == len(fns):
                        write(f"{out}/{goal}_M{tag}.v", bytes(b), cs)
                # the FREE routine's own body alone (`_M50`): the function a keyed table's put calls in the release's
                # place IS the free routine (it reads no count) -- the offset of its first `i32.store` changed, every
                # other byte as it shipped. Under it the count of the calls of a function with the free routine's
                # body must fall (GuardPartOnce.v's `calls_by`, the eighth count).
                frs = sorted({d1[1] for kind, _k, _f, _i, d1, _d2 in cs if kind == "mset"})
                b = bytearray(data)
                changed = 0
                for g in frs:
                    j = g - m.nimp
                    if not 0 <= j < len(m.bodies):
                        continue
                    try:
                        body = W.instructions(m, j)
                    except Exception:
                        continue
                    for x in body:
                        if x.op == 0x36:
                            b[x.end - 1] ^= 0x01
                            changed += 1
                            break
                if frs and changed == len(frs):
                    write(f"{out}/{goal}_M50.v", bytes(b), cs)
                # a caller of the routine that makes an empty keyed table (`_M42`): in ONE function that calls each
                # candidate with the room `the count, or 16` (GuardPartRoomAsk.v's `ask_a`), the first `i32.const 16`
                # made `i32.const 0`, every other byte as it shipped. Written only when every candidate has such a
                # caller.
                mns = sorted({f for kind, _k, f, _i, _d1, _d2 in cs if kind == "mnew"})
                b = bytearray(data)
                changed = 0
                for g in mns:
                    done = False
                    for j in range(len(m.bodies)):
                        try:
                            body = W.instructions(m, j)
                        except Exception:
                            continue
                        for i, x in enumerate(body):
                            if (x.op == 0x10 and x.imm == g and i >= 5 and body[i - 1].op == 0x1B
                                    and (body[i - 5].op, body[i - 5].imm) == (0x41, 16)
                                    and body[i - 5].end - body[i - 5].at == 2):
                                b[body[i - 5].end - 1] = 0x00
                                done = True
                                break
                        if done:
                            break
                    changed += 1 if done else 0
                if mns and changed == len(mns):
                    write(f"{out}/{goal}_M42.v", bytes(b), cs)
            if MUTANTS and (START_ALL or (n - 1) % EVERY == 0):
                start_controls(out, goal, m, data, cs)
                floor_controls(out, goal, m, data, cs)
    print(f"{written} module statement(s) written; candidates: print {nc['print']}, copy {nc['copy']}, concat {nc['concat']}, streq {nc['streq']}, itoa {nc['itoa']}, rot {nc['rot']}, say {nc['say']}, bal {nc['bal']}, ins {nc['ins']}, push8 {nc['push8']}, mset {nc['mset']}, resv {nc['resv']}, cmp {nc['cmp']}, hput {nc['hput']}, hget {nc['hget']}, chars {nc['chars']}, shash {nc['shash']}, mnew {nc['mnew']}"
          + (f"; every {EVERY}th module asked again under 5 one-byte change(s) of every candidate" if MUTANTS else "")
          + ("; the seven changes of the module's start (`_M43`..`_M47`, `_M51`, `_M52`) and the two of the routine that takes a "
             "reference and of the floor (`_M48`, `_M49`) of EVERY module" if MUTANTS and START_ALL else "")
          + f"; functions with the instructions of an allocator the routines name ({len(sigs)} sequence(s) of opcodes): "
          f"{shaped['functions']} in {shaped['modules']} module(s), {shaped['new modules']} of them module(s) whose own "
          f"routines name none -- the heap's start is asked of all of them; candidates for the routine that takes "
          f"a reference: {shaped['inc functions']} in {shaped['inc modules']} module(s)")


if __name__ == "__main__":
    main()
