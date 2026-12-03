#!/usr/bin/env python3
"""Put the module's own execution (`mfun`) against a real engine.

proofs/GuardPartModExec.v's `mfun` is how this development says a module's function runs WITH its
calls: a call runs the function called and hands back what that leaves. The theorems of the heap's
invariant (proofs/GuardPartHeap*.v) are about `mfun` over the trees a module is read into, one call
after another from the state the one before ended with. This script makes that something an engine
can contradict.

A TEST is a module written here around bytes of ONE shipped module: the routines the theorems are
about that it holds -- the one that makes an empty keyed table, the put, the join of two strings,
the push of eight bytes, the routine that keeps room, and the allocator -- and EVERY function they
reach, each at its own index with its own bytes (an imported function a routine reaches is a
function that traps). Its memory is one page that may not grow; its first 4096 bytes are an IMAGE
made here (<out>/image-<id>.txt): a keys block at 512 and 24 strings from 1024 for the table's
keys, a full list of two elements at 3072 -- all under 4096, where the heap starts: the globals the
bodies read all start at 4096 (the allocator's frontier; the floor under which a block is static).

A CASE is a list of steps, run one after another by ONE exported function: calls of the routines
with constants or the RESULTS of earlier calls as operands, stores of four bytes (what code between
two calls does: a list's length set to nothing, a count word made two) and `global.set`. The
function returns ONE number folded from every result, every global and every byte of the page.

The statement put to the kernel (proofs/GuardPartModDiff.v): the kernel reads the bytes of the
module the engine ran -- every function reached has a tree in `module_trees`, the globals start as
written, the one data segment is the image -- and `mfun` over those trees, step by step from that
memory and those globals, folds to the number the engine returned; where the engine trapped,
`mfun` has no state. It is stated of the computation, so the kernel computes it again when the
statement is closed.

The control: the same module with the two rotations' bodies EXCHANGED. Where a put rotates, the
engine should then leave another number.

Three tests of every set of bodies (and up to four more, told after them):
  - one page: tables from their first room through their puts, joins, pushes, room kept, the
    allocator at the edges of its first classes, and the end of memory (the engine traps: the
    allocator's `memory.grow` fails, and so it does for `mfun`, whose environment answers one page);
  - FOUR pages (the same bodies, the same image): the edges of the LARGEST class -- blocks of 65,523,
    65,524 and 65,525 bytes; a class's free list empty, of one and of two; blocks past the classes
    given up and asked for again; tables of the largest room a class holds and one past it; a put on
    a table whose count word is set to its room (2,045, 2,046, 2,047: the put asks for a block of
    twice the room, the last past the classes); a push into the last eight bytes of a block;
  - PAST THE END of memory, kept apart: calls handed an address past the one page. An engine traps
    in each. The model's memory is every address, so `mfun` goes on: that test's statement is NOT
    one of agreement -- it says the engine trapped in every case, and the kernel prints how `mfun`
    ends them.
And of every case of the first two in which the engine trapped, the kernel prints how `mfun` ends
when its environment answers ONE PAGE MORE than the memory has: where the theorems' premise about
what `memory.size` answers is not what the engine's memory is.

A TRAP IS NOT ONE BIT. Inside `mfun` a call whose callee ran out of fuel or depth is a trap of the
caller, so "no state where the engine trapped" alone would count that as agreement. Two things are
asked besides, in the statement itself: (1) every case is a state or a trap at an instruction that
is no call, followed down the failed calls (GuardPartModDiff.v's `why_deep`: no fuel or depth out
anywhere, no function without a tree); (2) the STEP at which `mfun` has no state is the step the
engine trapped at -- the module also exports every SHORTER list of each case's steps, the engine
runs them all, and the first of them that traps says where.

A fourth test a set of bodies, A MEMORY THAT GROWS: one page that may grow to GROWMAX. The frontier
is set at the end of the page, and the next block -- the allocator's own, a join's, a push's, the
block of the routine that keeps room -- makes the allocator grow memory, and it succeeds. `mfun`'s
environment for a call there answers that `memory.grow` did not fail and hands back the memory the
call was entered with; the pages there are after a step are TOLD by this script (`GPages`), folded
by the kernel as told and by the engine as its own `memory.size` at that place.

A fifth test a set of bodies, AS SHIPPED: the image is the memory the shipped module's own data
segments leave, the globals start as the shipped module's own do, and the memory is the pages the
shipped module's starts with (it may not grow: the shipped module's may). The heap is then where
the module ships it -- the frontier and the floor the bodies were compiled against, not 4096 -- and
what is static is the module's own data. Nothing of the image is made here, so the cases make what
they use through the allocator (strings and a block of keys written by stores) or name strings the
module ships with. The statement says besides (GuardPartModDiff.v's `ships_as`) that the kernel
reads that image, those globals and those pages OF THE SHIPPED MODULE'S BYTES, with the definitions
the theorem of the heap a module starts with reads them by (GuardPartSegs.v).

A sixth test a set of bodies, THE MODULE'S IMPORTS KEPT: every other test is a module of no import
(a function index under the count of the shipped module's imports is a function that traps), so
nothing in them asks that the kernel and an engine count a module's functions from its imports on
alike. This one keeps the shipped module's import section -- its function imports, each with its
own type -- so the bodies stand at their own indices AFTER the imports, as they shipped. It is
written of a set whose module imports functions of `wasi_snapshot_preview1` only (an engine has
those). The routines reach an import only where the allocator has no memory left (it prints and
exits); the cases of this test, the first of the one-page test's, do not come there, so no import
is called -- on either side: the kernel is asked for a tree of every function reached that the
module DEFINES, and a call of an import would be answered by `mfun`'s environment, not run.

And one test in all, A TABLE OF REAL CONTENTS (one page; of the first set taken that holds the
table's routines): grown from room 1 through BIG puts, its keys strings written into blocks of the
allocator's. At every doubling the put takes a block of twice the room, copies the entries, gives
the old block up and inserts -- the copy and the tree's balancing on entries that are there. (The
cases of four pages whose count word is set to the room come to the same put with nothing to copy.)
It is one test because the kernel's memory is a function a store wraps: reading every byte of the
page back through some thousands of stores is minutes. A case of more than 64 steps has no shorter
lists exported.

And of the first sets with a test as shipped (at most MOD_RET_TESTS, 4 when not set), that test AGAIN WITH THE
STAND-INS OF THE IMPORTS RETURNING. In every other test a function index under the count of the shipped
module's imports is a function that traps, so where the shipped code calls an import and traps -- the
allocator with no memory left prints and exits -- both sides stop IN THE STAND-IN, a body this script wrote.
Here the stand-in returns (nothing, or a zero), and what traps is the shipped body's own instruction after
the call: the place the statement asks of is then a function the shipped module defines.

And tests of THE MODULE'S EXPORTED FUNCTIONS, as shipped (at most MOD_OWN_TESTS, 40 when not set; spread over
the modules read, each set of bodies once): every other test calls the ROUTINES. These call functions the
module exports -- code that is none of the routines -- each ONCE, WITH EVERY ARGUMENT 0, from the state the
module starts in (its own data, globals and pages, read by the kernel of the shipped module's bytes as in
the tests as shipped). The functions are those this script reads as calling the allocator and otherwise
only functions that write nothing, and as holding a store (`own_exports`): the functions a theorem of an
execution is about are close to these (proofs/GuardPartTrailWide.v, of the shape the KERNEL computes;
proofs/GuardPartOwnRun.v computes the same execution in the model, from the same start). The script's
reading chooses what is tested and no statement rests on it; the label of a test names the functions, so
that a reader can put the two lists side by side. A function with a tail call is not taken (`reach`
follows no tail call: the kernel would read another tree of the body than the shipped module's, and the
statement asks that they are the same).

The control is read by the kernel too: where the engine's numbers with the rotations exchanged are
others, the statement also says that `mfun` over the EXCHANGED module's bytes folds to the numbers
the engine gave for it, and that these are not the numbers of the module as it shipped.

  mod_follow.py gen <tools dir> <out dir> <max tests> <label>=<module.wasm> ...
      writes <out>/t/w<id>.wasm, <out>/tests.tsv, <out>/image-<id>.txt, <out>/cases-<id>.txt and
      <out>/meta-<id>.txt, and the control <out>/x/t/w<id>.wasm with <out>/x/tests.tsv (the layout
      scripts/probe-path-rule/diff_ref_node.js runs).
  mod_follow.py goals <tools dir> <out dir> <answers.tsv> <the control's answers.tsv> <goals dir>
      writes <goals dir>/MF_<id>.v, one a test.
  mod_follow.py verdict <tools dir> <out dir> <goals dir> <engine name>
      reads each .rc / .log and prints the totals; exit 1 on a disagreement. A test in which `mfun` runs out of
      the fuel its statement gives it where the engine answered is NOT COMPARED: counted and printed apart, in
      neither the agreements nor the disagreements.
"""
import collections
import os
import random
import re
import sys

CMD, TOOLS = sys.argv[1], sys.argv[2]
ARGS = sys.argv[3:]
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, TOOLS)
sys.path.insert(0, HERE)

BASE = 4096                     # where the heap starts: what every global the bodies read starts as
KEYS = 512                      # the keys block
STRINGS, CELL, NSTR = 1024, 32, 24      # the strings: where, how far apart, how many
SLIST = 3072                    # a static list, full: two elements
IMAGE = 4096
DEPTH, FUEL = 48, 20000         # `mfun`'s bounds: how deep calls go, and the instructions of one function
WIDE = 4                        # the pages of the second test's memory
TOP = 65524                     # the most bytes a block of the largest class holds
FAR = 70000                     # an address past the end of one page
GROWMAX = 16                    # the pages the growing test's memory may come to
SHIPMAX = 70000                 # the longest image of a shipped module a test is written of
BIG = 150                       # the puts of the table of real contents (eight doublings: room 1 to 256)
LONG = 64                       # a case of more steps has no shorter lists exported
IMPCASES = 4                    # the cases of the test that keeps the module's imports
OWNCASES = 6                    # the exported functions one test of them calls
RETTESTS = int(os.environ.get("MOD_RET_TESTS", "4"))       # the tests whose stand-ins of the imports return, at most
OWNTESTS = int(os.environ.get("MOD_OWN_TESTS", "40"))      # the tests of exported functions written at most
STORES = set(range(0x36, 0x3F))
STRIDE, OFF = 8, 4              # the keys block's stride and offset


def put(buf, at, v):
    buf[at:at + 4] = (v & 0xFFFFFFFF).to_bytes(4, "little")


def an_image(seed):
    rng = random.Random(seed)
    buf = bytearray(IMAGE)
    for j in range(NSTR):
        at = STRINGS + CELL * j
        n = rng.randrange(8)
        put(buf, at + 4, n)
        put(buf, at + 8, n)
        for i in range(n):
            buf[at + 12 + i] = rng.choice(b"abc")
    for e in range(1, NSTR + 1):
        put(buf, KEYS + 12 + (e - 1) * STRIDE + OFF, STRINGS + CELL * (e - 1))
    put(buf, SLIST + 4, 16)
    put(buf, SLIST + 8, 16)
    for i in range(16):
        buf[SLIST + 12 + i] = rng.randrange(256)
    return bytes(buf)


def reach(m, W, D, roots):
    """Every function reached from the roots: {index: (parameters, results, locals declared, body bytes,
    the globals it names, the first it reads)}.
    None when a body is not read, calls through a table, or names no function."""
    got, todo = {}, list(roots)
    while todo:
        g = todo.pop()
        if g in got:
            continue
        ps, rs = m.sig(g)
        if g < m.nimp:
            got[g] = (tuple(ps), tuple(rs), (), b"\x00\x0B", (), None)     # an import: a function that traps
            continue
        j = g - m.nimp
        if not 0 <= j < len(m.bodies):
            return None
        try:
            ins = W.instructions(m, j)
        except (W.Unread, IndexError):
            return None
        if any(x.op == 0x11 for x in ins):
            return None
        calls = [x.imm for x in ins if x.op == 0x10]
        if not all(isinstance(c, int) for c in calls):
            return None
        globs = tuple(x.imm for x in ins if x.op in (0x23, 0x24))
        types = D.local_types(m, j)
        first = next((x.imm for x in ins if x.op == 0x23), None)       # the first global it reads
        got[g] = (tuple(ps), tuple(rs), tuple(types[len(ps):]), bytes(m.bytes[ins[0].at:ins[-1].end]), globs, first)
        todo.extend(calls)
    return got


def build(R, D, parts, ng, image, cases, pages=1, swap=None, maxpages=None, finals=None, ginit=None, imports=None):
    """The module: every function of `parts` at its own index, one exported function a case; a memory
    of `pages` pages that may not grow (or may, to `maxpages`). finals: per case, the pages its memory has at
    its end (how far its bytes are folded). imports: the shipped module's function imports kept, each (module
    name, field name, parameters, results) -- the functions under their count are then imports, not bodies."""
    I32, I64 = R.I32, R.I64
    types = []

    def tix(ps, rs):
        key = (tuple(ps), tuple(rs))
        if key not in types:
            types.append(key)
        return types.index(key)

    t_void, t_wrap = tix([], []), tix([], [I64])
    nfun = max(parts) + 1
    nimp = len(imports) if imports else 0
    imps = [(mo.encode(), nm.encode(), tix(ps, rs)) for mo, nm, ps, rs in (imports or [])]
    ftypes, codes = [], []
    for x in range(nimp, nfun):
        if x not in parts:
            ftypes.append(t_void)
            codes.append(b"\x00\x0B")
            continue
        ps, rs = parts[x][0], parts[x][1]
        src = parts[(swap or {}).get(x, x)]
        ftypes.append(tix(ps, rs))
        codes.append(R.decl(src[2]) + src[3])
    fold = b"\x20\x00" + b"\x42" + D.sleb(R.P) + b"\x7E" + b"\x7C" + b"\x21\x00"

    def arg(a, t):
        kind, v = a
        if kind == "r":
            return b"\x20" + D.uleb(3 + v)
        return D.const(t, v)

    for ci, steps in enumerate(cases):
        nres = sum(1 for s in steps if (s[0] == "call" and s[3]) or s[0] == "pages")
        code, k = b"", 0
        for s in steps:
            if s[0] == "call":
                _c, f, args, has = s
                for a, t in zip(args, parts[f][0]):
                    code += arg(a, t)
                code += b"\x10" + D.uleb(f)
                if has:
                    code += b"\x21" + D.uleb(3 + k)
                    k += 1
            elif s[0] == "store":
                _c, a, off, v = s
                code += arg(a, I32) + arg(v, I32) + b"\x36\x02" + D.uleb(off)
            elif s[0] == "pages":
                # the engine's own `memory.size` here, folded as a result
                code += b"\x3F\x00" + b"\x21" + D.uleb(3 + k)
                k += 1
            else:
                _c, g, v = s
                code += arg(v, I32) + b"\x24" + D.uleb(g)
        for i in range(nres):
            code += b"\x20" + D.uleb(3 + i) + b"\xAD" + fold
        for g in range(ng):
            code += b"\x23" + D.uleb(g) + b"\xAD" + fold
        # every byte of the memory, folded apart in 63 bits (GuardWasmRefDiff.v's `foldm`), and that folded in last
        code += b"\x03\x40" + b"\x20\x02" + b"\x42" + D.sleb(R.P) + b"\x7E" + b"\x20\x01" + b"\x31\x00\x00" + b"\x7C"
        code += b"\x42" + D.sleb((1 << 63) - 1) + b"\x83" + b"\x21\x02"
        code += b"\x20\x01" + R.i32c(1) + b"\x6A" + b"\x22\x01" + R.i32c(R.CK * (finals[ci] if finals else pages)) + b"\x49" + b"\x0D\x00" + b"\x0B"
        code += b"\x20\x02" + fold + b"\x20\x00" + b"\x0B"
        ftypes.append(t_wrap)
        codes.append(R.decl([I64, I32, I64] + [I32] * nres) + code)
    mod = b"\x00asm\x01\x00\x00\x00"
    mod += D.section(1, D.vec([b"\x60" + D.vec([bytes([t]) for t in ps]) + D.vec([bytes([t]) for t in rs])
                               for ps, rs in types]))
    if imps:
        mod += D.section(2, D.vec([D.uleb(len(mo)) + mo + D.uleb(len(nm)) + nm + b"\x00" + D.uleb(t)
                                   for mo, nm, t in imps]))
    mod += D.section(3, D.vec([D.uleb(t) for t in ftypes]))
    mod += D.section(5, D.vec([b"\x01" + bytes([pages, maxpages or pages])]))
    mod += D.section(6, D.vec([bytes([I32, 1]) + D.const(I32, ginit[g] if ginit is not None else BASE) + b"\x0B"
                               for g in range(ng)]))
    mod += D.section(7, D.vec([D.uleb(len(n)) + n + b"\x00" + D.uleb(nfun + i)
                               for i, n in ((i, f"s{i}".encode()) for i in range(len(cases)))]))
    mod += D.section(10, D.vec([D.uleb(len(c)) + c for c in codes]))
    mod += D.section(11, D.vec([b"\x00\x41\x00\x0b" + D.uleb(len(image)) + image]))
    return mod


def the_cases(rng, fs, gl):
    """The lists of steps of a test. fs: {kind: function}; gl: the frontier's global."""
    C = lambda v: ("c", v)
    Rk = lambda k: ("r", k)
    s = lambda j: STRINGS + CELL * j
    cases, names = [], []
    new, mset, cat, push, resv, al = (fs.get(k) for k in ("mnew", "mset", "concat", "push8", "resv", "alloc"))

    def puts(t, es, k0):
        """Puts of entries `es` on the table result `t`; returns the steps and the last table's result."""
        out, k = [], k0
        for e in es:
            out.append(("call", mset, [Rk(t), C(KEYS), C(STRIDE), C(OFF), C(e)], True))
            t, k = k, k + 1
        return out, t, k

    if new is not None and mset is not None:
        # a table from its first room through its puts: every put of a full table takes a block of twice
        # the room, copies, gives the old block up and inserts
        for room, n in ((1, 6), (2, 7), (3, 9), (1, 12), (4, 4), (16, 14), (5, 20)):
            st, _t, _k = puts(0, range(1, n + 1), 1)
            cases.append([("call", new, [C(room)], True)] + st)
            names.append(f"a table of room {room}, {n} put(s)")
        # two tables, their puts in turn: a block one gives up is the next the other is handed
        st = [("call", new, [C(1)], True), ("call", new, [C(1)], True)]
        a, b, k = 0, 1, 2
        for e in range(1, 9):
            st.append(("call", mset, [Rk(a), C(KEYS), C(STRIDE), C(OFF), C(e)], True)); a, k = k, k + 1
            st.append(("call", mset, [Rk(b), C(KEYS), C(STRIDE), C(OFF), C(e)], True)); b, k = k, k + 1
        cases.append(st)
        names.append("two tables, 8 puts each in turn")
        # no memory left: the frontier a few bytes under the end of the page, which may not grow
        cases.append([("glo", gl, C(65536 - 40)), ("call", new, [C(1)], True)])
        names.append("a table when the page is full (the engine traps)")
        cases.append([("glo", gl, C(65536 - 200)), ("call", new, [C(1)], True)]
                     + puts(0, range(1, 4), 1)[0])
        names.append("a table and puts until the page is full (the engine traps)")
    if cat is not None:
        cases.append([("call", cat, [C(s(0)), C(s(1))], True), ("call", cat, [Rk(0), C(s(2))], True),
                      ("call", cat, [Rk(1), Rk(0)], True), ("call", cat, [C(s(3)), Rk(2)], True),
                      ("call", cat, [Rk(3), Rk(3)], True), ("call", cat, [Rk(4), Rk(4)], True)])
        names.append("six joins: static with static, a block with static, blocks")
    if push is not None and al is not None:
        vals = [rng.getrandbits(64) for _ in range(12)]
        st = [("call", al, [C(8)], True), ("store", Rk(0), 4, C(0))]
        t, k = 0, 1
        for v in vals:
            st.append(("call", push, [Rk(t), C(v)], True)); t, k = k, k + 1
        cases.append(st)
        names.append("a list from a block of the allocator's, 12 pushes")
        # a list with a second owner: the push of a full one leaves it, its count one less
        st = [("call", al, [C(8)], True), ("store", Rk(0), 4, C(0)), ("store", Rk(0), 0, C(2))]
        t, k = 0, 1
        for v in vals[:6]:
            st.append(("call", push, [Rk(t), C(v)], True)); t, k = k, k + 1
        cases.append(st)
        names.append("a list whose count word is two, 6 pushes")
        # a static list, full: its first push answers a block and leaves it
        cases.append([("call", push, [C(SLIST), C(vals[0])], True), ("call", push, [Rk(0), C(vals[1])], True),
                      ("call", push, [Rk(1), C(vals[2])], True)])
        names.append("a static list, 3 pushes")
        if resv is not None:
            st = [("call", al, [C(8)], True), ("store", Rk(0), 4, C(0)),
                  ("call", resv, [Rk(0), C(8)], True), ("call", push, [Rk(1), C(vals[3])], True),
                  ("call", resv, [Rk(2), C(100)], True), ("call", push, [Rk(3), C(vals[4])], True),
                  ("call", resv, [Rk(4), C(4)], True)]
            cases.append(st)
            names.append("room kept: within the list's room, past it, within again")
            cases.append([("call", al, [C(8)], True), ("store", Rk(0), 4, C(0)), ("store", Rk(0), 0, C(2)),
                          ("call", resv, [Rk(0), C(100)], True)])
            names.append("room kept past the room of a list whose count word is two (the engine traps)")
    if al is not None:
        # the allocator alone, at the edges of its size classes
        st = [("call", al, [C(n)], True) for n in (0, 1, 3, 4, 5, 19, 20, 21, 51, 52, 53, 115, 116, 117, 243, 244, 245)]
        cases.append(st)
        names.append("17 blocks at the edges of the first size classes")
    if new is not None and mset is not None and cat is not None and push is not None and al is not None:
        st = [("call", new, [C(2)], True), ("call", al, [C(8)], True), ("store", Rk(1), 4, C(0))]
        t, l, k = 0, 1, 2
        for e in range(1, 7):
            st.append(("call", mset, [Rk(t), C(KEYS), C(STRIDE), C(OFF), C(e)], True)); t, k = k, k + 1
            st.append(("call", push, [Rk(l), C(e * 0x0101010101010101)], True)); l, k = k, k + 1
            st.append(("call", cat, [C(s(e)), C(s(e + 1))], True)); k += 1
        cases.append(st)
        names.append("a table, a list and joins in turn (6 rounds)")
    return cases, names


def wide_cases(rng, fs, gl, rel):
    """The cases of the test of four pages: the edges of the largest class. rel: the routine that gives a
    block up (one operand, no result), or None."""
    C = lambda v: ("c", v)
    Rk = lambda k: ("r", k)
    cases, names = [], []
    new, mset, push, al = (fs.get(k) for k in ("mnew", "mset", "push8", "alloc"))
    if al is not None:
        cases.append([("call", al, [C(n)], True) for n in (TOP - 1, TOP, 100, TOP + 1, 8)])
        names.append("blocks at the edge of the largest class, and one byte past it")
        if rel is not None:
            for n, what in ((8, "the smallest class"), (TOP, "the largest class")):
                cases.append([("call", al, [C(n)], True), ("call", rel, [Rk(0)], False),
                              ("call", al, [C(n)], True), ("call", al, [C(n)], True),
                              ("call", rel, [Rk(1)], False), ("call", rel, [Rk(2)], False),
                              ("call", al, [C(n)], True), ("call", al, [C(n)], True), ("call", al, [C(n)], True)])
                names.append(f"{what}: a block asked for with its free list empty, of one, of two")
            cases.append([("call", al, [C(TOP + 1)], True), ("call", rel, [Rk(0)], False),
                          ("call", al, [C(TOP + 1)], True), ("call", al, [C(70000)], True),
                          ("call", rel, [Rk(2)], False), ("call", rel, [Rk(1)], False),
                          ("call", al, [C(TOP + 1)], True), ("call", al, [C(8)], True)])
            names.append("blocks past the classes, given up and asked for again")
    if new is not None and mset is not None:
        def put(t, e):
            return ("call", mset, [Rk(t), C(KEYS), C(STRIDE), C(OFF), C(e)], True)
        for room, what in ((4092, "the largest a class holds"), (4093, "one more: its block is past the classes")):
            cases.append([("call", new, [C(room)], True), put(0, 1), put(1, 2), put(2, 3)])
            names.append(f"a table of room {room} ({what}), 3 puts")
        # a full table without its puts: the count word (28 past the table) set to the room. The put then
        # asks for a block of twice the room, copies, gives the old block up and inserts.
        for room in (2045, 2046, 2047):
            cases.append([("call", new, [C(room)], True), ("store", Rk(0), 28, C(room)), put(0, 1), put(1, 2)])
            names.append(f"a table of room {room}, its count word set to the room: a put"
                         + (" (its block is past the classes)" if room == 2047 else "") + ", and a second")
    if push is not None and al is not None:
        v = rng.getrandbits(64)
        cases.append([("call", al, [C(TOP)], True), ("store", Rk(0), 4, C(TOP - 12)), ("call", push, [Rk(0), C(v)], True)])
        names.append("a list in a block of the largest class with eight bytes of room left: a push")
    return cases, names


def big_case(fs):
    """One case, a test of its own (one page): a table of real contents. A block of keys and BIG strings of four
    bytes, each written into a block of the allocator's (the bytes a multiple of an odd number: all different,
    in no order), then the puts from room 1: at every doubling the put copies entries that are there."""
    C = lambda v: ("c", v)
    Rk = lambda k: ("r", k)
    new, mset, al = (fs.get(k) for k in ("mnew", "mset", "alloc"))
    if new is None or mset is None or al is None:
        return [], []
    st = [("call", new, [C(1)], True), ("call", al, [C(12 + STRIDE * BIG)], True)]
    k = 2
    for e in range(1, BIG + 1):
        st += [("call", al, [C(8)], True), ("store", Rk(k), 4, C(4)),
               ("store", Rk(k), 12, C((e * 2654435761) & 0x7FFFFFFF)),
               ("store", Rk(1), 12 + (e - 1) * STRIDE + OFF, Rk(k))]
        k += 1
    t = 0
    for e in range(1, BIG + 1):
        st.append(("call", mset, [Rk(t), Rk(1), C(STRIDE), C(OFF), C(e)], True)); t, k = k, k + 1
    return [st], [f"a table from room 1 through {BIG} puts, its keys strings written into blocks"]


def beyond_cases(fs, rel):
    """Cases handed an address past the end of the one page: an engine traps in each."""
    C = lambda v: ("c", v)
    cases, names = [], []
    mset, cat, push, resv, al = (fs.get(k) for k in ("mset", "concat", "push8", "resv", "alloc"))
    if push is not None:
        cases.append([("call", push, [C(FAR), C(1)], True)])
        names.append("a push on a list past the end of memory")
    if resv is not None:
        cases.append([("call", resv, [C(FAR), C(8)], True)])
        names.append("room kept for a list past the end of memory")
    if cat is not None:
        cases.append([("call", cat, [C(FAR), C(STRINGS)], True)])
        names.append("a join whose first string is past the end of memory")
        cases.append([("call", cat, [C(STRINGS), C(FAR)], True)])
        names.append("a join whose second string is past the end of memory")
    if mset is not None:
        cases.append([("call", mset, [C(FAR), C(KEYS), C(STRIDE), C(OFF), C(1)], True)])
        names.append("a put on a table past the end of memory")
    if rel is not None:
        cases.append([("call", rel, [C(FAR)], False)])
        names.append("a block past the end of memory given up")
    if al is not None:
        cases.append([("call", al, [C(8)], True), ("store", C(65536 - 3), 0, C(1))])
        names.append("four bytes stored one byte past the last place they fit")
    return cases, names


def grow_cases(fs, gl):
    """Cases in a memory of one page that may grow: the frontier set at the page's end, and blocks taken past
    it. Returns the cases, their names, and the pages each ends with. A step ("pages", n) says the memory is n
    pages there. Each step that takes a block takes ONE (the environment of a call hands back the memory the
    call was entered with: right for a call that writes nothing before its allocator grows)."""
    C = lambda v: ("c", v)
    Rk = lambda k: ("r", k)
    s = lambda j: STRINGS + CELL * j
    cat, push, resv, al = (fs.get(k) for k in ("concat", "push8", "resv", "alloc"))
    new, mset = fs.get("mnew"), fs.get("mset")
    cases, names, finals = [], [], []
    if new is not None and mset is not None:
        # the routines of a keyed table: an empty one made with the frontier at the page's end (its block makes
        # memory grow: one page more), a put that has room, then the frontier set at the end of the second page
        # and the put of the FULL table -- its block of twice the room makes memory grow again (two pages more:
        # the pages there are)
        put = lambda t, e: ("call", mset, [Rk(t), C(KEYS), C(STRIDE), C(OFF), C(e)], True)
        cases.append([("glo", gl, C(65536)), ("call", new, [C(1)], True), ("pages", 2), put(0, 1), ("pages", 2),
                      ("glo", gl, C(2 * 65536)), put(1, 2), ("pages", 4)])
        names.append("a table made at the page's end and the put of a full table at the end of the second page: "
                     "the block of each makes memory grow")
        finals.append(4)
    if al is not None:
        # the block that ends at the page's end (no growing), then one past it (one page more: the allocator asks
        # for the pages it lacks or the pages there are, whichever is more), a store in the new page, a block
        # of the largest class (two pages more), and a small one (none)
        cases.append([("glo", gl, C(65536 - 16)), ("call", al, [C(4)], True), ("pages", 1),
                      ("call", al, [C(4)], True), ("pages", 2), ("store", Rk(2), 12, C(0x5A5A5A5A)),
                      ("call", al, [C(60000)], True), ("pages", 4), ("store", Rk(4), 12, C(0x3C3C3C3C)),
                      ("call", al, [C(4)], True), ("pages", 4)])
        names.append("the allocator at the end of the page: a block that fits, then memory grown twice")
        finals.append(4)
        # blocks of half a page: the second ends past the page
        cases.append([("call", al, [C(30000)], True), ("pages", 1), ("call", al, [C(30000)], True), ("pages", 2),
                      ("call", al, [C(30000)], True), ("pages", 2), ("call", al, [C(30000)], True), ("pages", 4)])
        names.append("four blocks of half a page from the heap's start")
        finals.append(4)
    if cat is not None:
        cases.append([("glo", gl, C(65536)), ("call", cat, [C(s(0)), C(s(1))], True), ("pages", 2),
                      ("call", cat, [Rk(0), C(s(2))], True), ("pages", 2)])
        names.append("a join whose block makes memory grow, and a join after")
        finals.append(2)
    if push is not None and al is not None:
        cases.append([("call", al, [C(8)], True), ("store", Rk(0), 4, C(0)), ("glo", gl, C(65536)),
                      ("call", push, [Rk(0), C(0x1111111111111111)], True),
                      ("call", push, [Rk(1), C(0x2222222222222222)], True),
                      ("call", push, [Rk(2), C(0x3333333333333333)], True),
                      ("call", push, [Rk(3), C(0x4444444444444444)], True), ("pages", 2)])
        names.append("pushes on a list at the page's end: the block of the push that fills it makes memory grow")
        finals.append(2)
    if resv is not None and al is not None:
        cases.append([("call", al, [C(8)], True), ("store", Rk(0), 4, C(0)), ("glo", gl, C(65536)),
                      ("call", resv, [Rk(0), C(100)], True), ("pages", 2)])
        names.append("room kept past a list's room at the page's end: its block makes memory grow")
        finals.append(2)
    return cases, names, finals


def shipped_start(W, G, m, ng):
    """What the module starts with, as it shipped: (the constants its first `ng` globals start as, the memory
    its data segments leave from address 0 to the end of the last, the pages its memory starts with). None when
    one of those globals does not start as a 32-bit constant from 0 to under 2^31, an entry of the data section is
    not an active segment of memory 0 at a constant offset, the module has not a memory section of one memory of
    under 128 pages, or the segments end past that memory or past SHIPMAX."""
    b = bytes(m.bytes)
    inits = []
    for g in range(ng):
        span = G.global_init_span(b, g - m.globals_imported)
        if span is None:
            return None
        v = W.sleb(b, span[0])[0]
        if not 0 <= v < (1 << 31):
            return None
        inits.append(v)
    segs, pages, p = [], None, 8
    while p < len(b):
        sid = b[p]
        size, p = W.uleb(b, p + 1)
        if sid == 5:
            n, q = W.uleb(b, p)
            if n != 1:
                return None
            pages, q = W.uleb(b, q + 1)
        elif sid == 11:
            n, q = W.uleb(b, p)
            for _ in range(n):
                if b[q] != 0x00 or b[q + 1] != 0x41:
                    return None
                off, q = W.sleb(b, q + 2)
                if b[q] != 0x0B:
                    return None
                ln, q = W.uleb(b, q + 1)
                segs.append((off & 0xFFFFFFFF, bytes(b[q:q + ln])))
                q += ln
        p += size
    if pages is None or not 0 < pages < 128:
        return None
    top = max((o + len(c) for o, c in segs), default=0)
    if top > pages * 65536 or top > SHIPMAX:
        return None
    img = bytearray(top)
    for o, c in segs:
        img[o:o + len(c)] = c
    return inits, bytes(img), pages


def returning(parts, nimp, I32, I64):
    """`parts` with the stand-in of each of the module's imports a function that RETURNS (nothing, or one zero)
    where `reach` made it a function that traps: a call of an import comes back, and what traps after it is the
    shipped body's own instruction (the `unreachable` the compiler puts after a call that does not return)."""
    out = dict(parts)
    for g, p_ in parts.items():
        if g < nimp:
            body = {(): b"\x0B", (I32,): b"\x41\x00\x0B", (I64,): b"\x42\x00\x0B"}.get(tuple(p_[1]))
            if body is not None:
                out[g] = (p_[0], p_[1], (), body, (), None)
    return out


def own_exports(W, m, al, I32, I64):
    """The exported functions a test of its own calls with every argument 0: those whose body, as THIS SCRIPT reads
    it, calls the allocator and otherwise only functions that write nothing (no store, no `global.set`, no copy,
    fill or `memory.grow`, no call through the table, no tail call; their calls too, to a depth of eight), holds a
    store and no copy, fill, `memory.grow`, call through the table or tail call, takes 32- and 64-bit integers and
    leaves nothing or one 32-bit integer. THE READING CHOOSES WHAT IS TESTED; no statement rests on it (the shape a theorem is about is
    the kernel's to compute: proofs/GuardPartOwnShape.v's `own_wide`)."""
    ins = {}
    for j in range(len(m.bodies)):
        try:
            ins[j] = W.instructions(m, j)
        except (W.Unread, IndexError):
            pass
    # a tail call (`return_call`, `return_call_indirect`) is a call `reach` does not follow: no function with one
    quiet = {j for j, body in ins.items()
             if not any(x.op in STORES or x.op in (0x24, 0x40, 0x11, 0x12, 0x13, 0xFC) for x in body)}
    ro = set()
    for _ in range(8):
        ro = {m.nimp + j for j in quiet
              if all(isinstance(x.imm, int) and x.imm in ro for x in ins[j] if x.op == 0x10)}
    out = []
    for f in sorted(m.exports):
        j = f - m.nimp
        if j not in ins or f == al:
            continue
        body = ins[j]
        if any(x.op in (0x40, 0x11, 0x12, 0x13, 0xFC) for x in body):
            continue
        calls = [x.imm for x in body if x.op == 0x10]
        if not all(isinstance(c, int) and (c == al or c in ro) for c in calls):
            continue
        if al not in calls or not any(x.op in STORES for x in body):
            continue
        ps, rs = m.sig(f)
        if any(t not in (I32, I64) for t in ps) or tuple(rs) not in ((), (I32,)):
            continue
        out.append(f)
    return out


def only_function_imports(W, b):
    """Whether every entry of the module's import section is a function (no table, memory, global or tag)."""
    p = 8
    while p < len(b):
        sid = b[p]
        size, p = W.uleb(b, p + 1)
        if sid == 2:
            n, q = W.uleb(b, p)
            for _ in range(n):
                ln, q = W.uleb(b, q); q += ln
                ln, q = W.uleb(b, q); q += ln
                if b[q] != 0:
                    return False
                _, q = W.uleb(b, q + 1)
            return True
        p += size
    return True


def shipped_strings(img, under):
    """Addresses in the shipped image that read as a string of the module's data: a multiple of four from 100
    up, the word at +4 (the length) from 1 to 40 and the word at +8 (the capacity) the same, the bytes within the
    image and under `under`. At most three, none over another. (Whether the compiler put a string there is not
    asked: both sides read the same bytes.)"""
    out, a = [], 100
    while a + 12 <= len(img) and len(out) < 3:
        n = int.from_bytes(img[a + 4:a + 8], "little")
        c = int.from_bytes(img[a + 8:a + 12], "little")
        if 1 <= n <= 40 and c == n and a + 12 + n <= len(img) and a + 12 + n <= under:
            out.append(a)
            a += (12 + n + 3) // 4 * 4
        else:
            a += 4
    return out


def ship_cases(rng, fs, gl, rel, floor, inits, img, pages):
    """The cases of the test AS SHIPPED: nothing is where this script put it, so what a case uses it makes
    through the allocator, or it is a string of the module's own data. floor: the value the routine that gives a
    block up tests against (the global it reads first, as the module starts it), or None."""
    C = lambda v: ("c", v)
    Rk = lambda k: ("r", k)
    cases, names = [], []
    new, mset, cat, push, resv, al = (fs.get(k) for k in ("mnew", "mset", "concat", "push8", "resv", "alloc"))
    room = pages * 65536 - inits[gl]
    stat = shipped_strings(img, floor if floor is not None else 0)
    if al is not None:
        cases.append([("call", al, [C(n)], True) for n in (0, 1, 3, 4, 5, 19, 20, 21, 51, 52, 53, 115, 116, 117, 243, 244, 245)])
        names.append("17 blocks at the edges of the first size classes, from the frontier the module ships with")
        # blocks of 30,000 bytes (each a block of 32,768) until one does not fit the memory the module ships with
        fit = room // 32768 if room >= 0 else 0
        if fit <= 6:
            cases.append([("call", al, [C(30000)], True) for _ in range(fit + 1)])
            names.append(f"{fit + 1} block(s) of 30,000 bytes: the last is past the memory the module ships with")
        if rel is not None:
            cases.append([("call", al, [C(8)], True), ("call", rel, [Rk(0)], False), ("call", al, [C(8)], True),
                          ("call", al, [C(8)], True)])
            names.append("a block given up and asked for again, at the frontier the module ships with")
    if rel is not None and al is not None and stat:
        cases.append([("call", rel, [C(a)], False) for a in stat] + [("call", al, [C(8)], True)])
        names.append(f"the routine that gives a block up, handed {len(stat)} string(s) of the module's own data "
                     "(under the floor it ships with), then a block")
    if cat is not None and len(stat) >= 2:
        cases.append([("call", cat, [C(stat[0]), C(stat[1])], True), ("call", cat, [Rk(0), C(stat[-1])], True),
                      ("call", cat, [Rk(1), Rk(0)], True)])
        names.append("joins of strings of the module's own data, and of their results")
    if cat is not None and al is not None:
        cases.append([("call", al, [C(8)], True), ("store", Rk(0), 4, C(3)), ("store", Rk(0), 12, C(0x00636261)),
                      ("call", al, [C(8)], True), ("store", Rk(1), 4, C(4)), ("store", Rk(1), 12, C(0x64636261)),
                      ("call", cat, [Rk(0), Rk(1)], True), ("call", cat, [Rk(2), Rk(0)], True),
                      ("call", cat, [Rk(3), Rk(3)], True)])
        names.append("two strings written into blocks, three joins")
    if push is not None and al is not None:
        vals = [rng.getrandbits(64) for _ in range(12)]
        st = [("call", al, [C(8)], True), ("store", Rk(0), 4, C(0))]
        t, k = 0, 1
        for v in vals:
            st.append(("call", push, [Rk(t), C(v)], True)); t, k = k, k + 1
        cases.append(st)
        names.append("a list from a block of the allocator's, 12 pushes")
        st = [("call", al, [C(8)], True), ("store", Rk(0), 4, C(0)), ("store", Rk(0), 0, C(2))]
        t, k = 0, 1
        for v in vals[:6]:
            st.append(("call", push, [Rk(t), C(v)], True)); t, k = k, k + 1
        cases.append(st)
        names.append("a list whose count word is two, 6 pushes")
        if resv is not None:
            cases.append([("call", al, [C(8)], True), ("store", Rk(0), 4, C(0)),
                          ("call", resv, [Rk(0), C(8)], True), ("call", push, [Rk(1), C(vals[3])], True),
                          ("call", resv, [Rk(2), C(100)], True), ("call", push, [Rk(3), C(vals[4])], True),
                          ("call", resv, [Rk(4), C(4)], True)])
            names.append("room kept: within the list's room, past it, within again")
    if new is not None and mset is not None and al is not None:
        # a table and its keys: a block of keys and six strings, each written into a block of the allocator's
        n = 6
        st = [("call", new, [C(2)], True), ("call", al, [C(12 + STRIDE * n)], True)]
        k = 2
        for e in range(1, n + 1):
            st += [("call", al, [C(8)], True), ("store", Rk(k), 4, C(1 + e % 4)),
                   ("store", Rk(k), 12, C(0x64636261 + 7 * e)),
                   ("store", Rk(1), 12 + (e - 1) * STRIDE + OFF, Rk(k))]
            k += 1
        t = 0
        for e in range(1, n + 1):
            st.append(("call", mset, [Rk(t), Rk(1), C(STRIDE), C(OFF), C(e)], True)); t, k = k, k + 1
        cases.append(st)
        names.append("a table of room 2 and 6 puts, its keys strings written into blocks")
    return cases, names


def coq_step(s):
    if s[0] == "call":
        args = "; ".join(f"AConst {v}" if kind == "c" else f"ARes {v}" for kind, v in s[2])
        return f"SCall {s[1]} [{args}] {1 if s[3] else 0}"
    if s[0] == "store":
        a, v = (f"AConst {x[1]}" if x[0] == "c" else f"ARes {x[1]}" for x in (s[1], s[3]))
        return f"SStore ({a}) {s[2]} ({v})"
    v = f"AConst {s[2][1]}" if s[2][0] == "c" else f"ARes {s[2][1]}"
    return f"SGlo {s[1]} ({v})"


def coq_steps(steps):
    return "[" + "; ".join(coq_step(s) for s in steps) + "]"


def coq_gsteps(steps, final):
    return ("([" + "; ".join(f"GPages {s[1]}" if s[0] == "pages" else f"GDo ({coq_step(s)})" for s in steps)
            + f"], {final})")


def gen(out, cap, specs):
    sys.argv = [sys.argv[0], TOOLS]          # part_goals.py reads its tools dir from there
    import part_goals as G
    import diff_ref as R
    W, D = G.W, R.D
    I32, I64 = R.I32, R.I64
    seen = collections.OrderedDict()
    owns = []       # (label, path, the allocator, the exported functions a test of its own calls)
    read, with_any, left = 0, 0, collections.Counter()
    for spec in specs:
        label, path = spec.split("=", 1)
        try:
            m = W.Module(path)
        except Exception:
            continue
        read += 1
        cands = G.candidates(m)
        by = {}
        for c in cands:
            by.setdefault(c[0], c)
        fs = {}
        if "mnew" in by and "mset" in by and by["mset"][4][0] == by["mnew"][4]:
            # the put whose comparison is the strings' order: the image's keys are strings
            if by["mset"][5][0] in {c[2] for c in cands if c[0] == "cmp"}:
                fs["mnew"], fs["mset"], fs["alloc"] = by["mnew"][2], by["mset"][2], by["mnew"][4]
        al = fs.get("alloc")
        if "concat" in by and (al is None or by["concat"][4] == al):
            fs["concat"], al = by["concat"][2], by["concat"][4]
            fs["alloc"] = al
        if "push8" in by and (al is None or by["push8"][4][0] == al):
            fs["push8"], al = by["push8"][2], by["push8"][4][0]
            fs["alloc"] = al
        if "resv" in by and "push8" in fs and by["resv"][4][0] == al:
            fs["resv"] = by["resv"][2]
        if al is None:
            left["no routine the tool's reader guesses"] += 1
            continue
        with_any += 1
        mine = own_exports(W, m, al, I32, I64)
        if mine:
            owns.append((label, path, al, mine))
        parts = reach(m, W, D, sorted(set(fs.values())))
        if parts is None:
            left["a function reached is not read, or calls through a table"] += 1
            continue
        want = {"mnew": ((I32,), (I32,)), "mset": ((I32,) * 5, (I32,)), "concat": ((I32, I32), (I32,)),
                "push8": ((I32, I64), (I32,)), "resv": ((I32, I32), (I32,)), "alloc": ((I32,), (I32,))}
        if any(parts[f][:2] != want[k] for k, f in fs.items()):
            left["a routine with other operands"] += 1
            continue
        gt = R.global_types(m.bytes)
        used = sorted({g for p in parts.values() for g in p[4]})
        if any(not isinstance(g, int) or g >= len(gt) or gt[g] != I32 for g in used):
            left["a global that is not a 32-bit integer"] += 1
            continue
        ng = max(used) + 1 if used else 0
        gl = parts[al][5]
        if gl is None:
            left["an allocator that reads no global"] += 1
            continue
        rots = by["mset"][5][2:] if "mset" in fs else ()
        # the routine that gives a block up: the third the push calls (part_goals.py), when it takes one
        # address and answers nothing
        rel = by["push8"][4][2] if "push8" in fs and len(by["push8"][4]) > 2 else None
        if rel is not None and (rel not in parts or rel < m.nimp or parts[rel][:2] != ((I32,), ())):
            rel = None
        key = tuple(sorted((f, p[3]) for f, p in parts.items())) + tuple(sorted(fs.items()))
        if key not in seen:
            # the function imports, kept in one test: when the module imports nothing else and an engine has
            # them all
            kept = None
            if (m.nimp and not m.globals_imported
                    and all(mo == "wasi_snapshot_preview1" for mo, _nm in m.imports)
                    and only_function_imports(W, bytes(m.bytes))):
                kept = [(mo, nm) + tuple(tuple(x) for x in m.sig(g)) for g, (mo, nm) in enumerate(m.imports)]
            seen[key] = [0, label, parts, fs, ng, gl, rots, rel, shipped_start(W, G, m, ng), path, kept, m.nimp]
        seen[key][0] += 1
    keys = list(seen)
    keys.sort(key=lambda k: (-len(seen[k][3]), sum(len(b) for _f, b in k if isinstance(b, bytes)), seen[k][1]))
    # The sets taken: spread over the COMBINATIONS of routines a set holds (the richest first), and
    # within a combination spread over its sets -- most sets hold the join alone.
    groups = collections.OrderedDict()
    for k in keys:
        groups.setdefault(" ".join(sorted(seen[k][3])), []).append(k)
    print("sets of bodies by the routines they hold: " + "; ".join(f"{g}: {len(ks)}" for g, ks in groups.items()))
    if cap and len(keys) > cap:
        gs = list(groups.values())
        share, more, i = [0] * len(gs), cap, 0
        while more > 0 and any(share[j] < len(gs[j]) for j in range(len(gs))):
            j = i % len(gs)
            if share[j] < len(gs[j]):
                share[j] += 1
                more -= 1
            i += 1
        keys = []
        for ks, n in zip(gs, share):
            step = (len(ks) - 1) / (n - 1) if n > 1 else 0
            take = [ks[round(t * step)] for t in range(n)]
            # a combination none of whose sets taken has a start that can be written as it shipped, though a set
            # of it has one: that set, in place of the last taken
            if take and not any(seen[k][8] is not None for k in take):
                alt = next((k for k in ks if seen[k][8] is not None), None)
                if alt is not None:
                    take[-1] = alt
            keys += take
    for d in (f"{out}/t", f"{out}/x/t"):
        os.makedirs(d, exist_ok=True)
    rows, ncases, nid, nrel, nprefix, nmain, nship, noship, nkept = [], 0, 0, 0, 0, {}, 0, 0, 0
    shipped_groups, kept_groups, big_done, nret = set(), set(), False, 0
    for kix, key in enumerate(keys):
        occ, label, parts, fs, ng, gl, rots, rel, start, path, kept, nimp = seen[key]
        nrel += rel is not None
        image = an_image(1000 + kix)
        swap = {rots[0]: rots[1], rots[1]: rots[0]} if len(rots) == 2 and rots[0] in parts and rots[1] in parts else {}
        gcases, gnames, gfinals = grow_cases(fs, gl)
        first = the_cases(random.Random(7000 + kix), fs, gl)
        sets = [("agree", 1, 1, "one page", first, swap, None, image, None),
                ("agree", WIDE, WIDE, f"{WIDE} pages: the edges of the largest class",
                 wide_cases(random.Random(8000 + kix), fs, gl, rel), {}, None, image, None),
                ("beyond", 1, 1, "one page: addresses past its end", beyond_cases(fs, rel), {}, None, image, None),
                ("grow", 1, GROWMAX, f"one page that may grow to {GROWMAX}", (gcases, gnames), {}, gfinals, image, None)]
        # the test as shipped and the test that keeps the imports: of the FIRST set taken of each combination of
        # routines (a statement of seven pages is a hundred seconds of the kernel's)
        group = " ".join(sorted(fs))
        if start is not None and group not in shipped_groups:
            shipped_groups.add(group)
            inits, simg, spages = start
            # the floor the routine that gives a block up tests: the global its body reads first, as shipped
            fg = parts[rel][5] if rel is not None else None
            floor = inits[fg] if fg is not None and fg < len(inits) else None
            sets.append(("ship", spages, spages,
                         f"AS SHIPPED: the module's own data ({len(simg)} bytes), globals and {spages} page(s)",
                         ship_cases(random.Random(9000 + kix), fs, gl, rel, floor, inits, simg, spages), {}, None,
                         simg, inits))
            nship += 1
            # the same test with the stand-ins of the imports RETURNING: where the allocator has no memory left it
            # prints and exits through imports, and the trap after them is then its own `unreachable`
            if nret < RETTESTS and any(g < nimp for g in parts):
                sets.append(("ship", spages, spages,
                             f"AS SHIPPED, THE STAND-INS OF THE MODULE'S {nimp} IMPORT(S) RETURN: the module's own data "
                             f"({len(simg)} bytes), globals and {spages} page(s)",
                             ship_cases(random.Random(9000 + kix), fs, gl, rel, floor, inits, simg, spages), {}, None,
                             simg, inits))
                nret += 1
        elif start is None:
            noship += 1
        if not big_done:
            bc = big_case(fs)
            if bc[0]:
                # with its control: the module with the two rotations exchanged, where the set has both
                sets.append(("agree", 1, 1, f"one page: A TABLE OF REAL CONTENTS, {BIG} puts", bc, swap, None, image, None))
                big_done = True
        if kept is not None and group not in kept_groups:
            kept_groups.add(group)
            sets.append(("agree", 1, 1, f"one page, THE MODULE'S {len(kept)} IMPORT(S) KEPT",
                         (first[0][:IMPCASES], first[1][:IMPCASES]), {}, None, image, None))
            nkept += 1
        for kind, pg, mx, what, (cases, names), sw, finals, image, ginit in sets:
            if not cases:
                continue
            imports = kept if "IMPORT(S) KEPT" in what else None
            ncases += len(cases)
            # every SHORTER list of a case's steps, a function of its own after the cases: the engine runs them
            # too, and where a case traps the first of them that traps says at which step (`goals`)
            pre = ([(i, k) for i, c in enumerate(cases) if len(c) <= LONG for k in range(1, len(c))]
                   if kind in ("agree", "ship") else [])
            allc = cases + [cases[i][:k] for i, k in pre]
            nprefix += len(pre)
            bp = returning(parts, nimp, I32, I64) if "IMPORT(S) RETURN" in what else parts
            wasm = build(R, D, bp, ng, image, allc, pg, None, mx, finals, ginit, imports)
            with open(f"{out}/t/w{nid}.wasm", "wb") as o:
                o.write(wasm)
            with open(f"{out}/x/t/w{nid}.wasm", "wb") as o:
                o.write(build(R, D, bp, ng, image, allc, pg, sw, mx, finals, ginit, imports))
            with open(f"{out}/image-{nid}.txt", "w", encoding="utf-8") as o:
                o.write(" ".join(str(b) for b in image) + "\n")
            with open(f"{out}/cases-{nid}.txt", "w", encoding="utf-8") as o:
                if kind == "grow":
                    o.write("".join(f"{n}\t{coq_gsteps(c, f)}\t{len(c)}\n" for n, c, f in zip(names, cases, finals)))
                else:
                    o.write("".join(f"{n}\t{coq_steps(c)}\t{len(c)}\n" for n, c in zip(names, cases)))
            with open(f"{out}/pre-{nid}.txt", "w", encoding="utf-8") as o:
                o.write("".join(f"{i}\t{k}\n" for i, k in pre))
            with open(f"{out}/meta-{nid}.txt", "w", encoding="utf-8") as o:
                o.write(f"{ng}\n{' '.join(str(f) for f in sorted(parts) if not imports or f >= len(imports))}\n"
                        f"{' '.join(f'{k}={f}' for k, f in sorted(fs.items()))}\n{1 if sw else 0}\n{pg}\n{kind}\n{mx}\n"
                        + ("ship " + " ".join(str(v) for v in ginit) if ginit is not None else "-") + "\n")
            if kind == "ship":
                # the shipped module's own bytes: the statement has the kernel read the start of them
                with open(f"{out}/shipped-{nid}.txt", "w", encoding="utf-8") as o:
                    o.write(" ".join(str(b) for b in open(path, "rb").read()) + "\n")
            rows.append([str(nid), "mod", f"{label} [{what}]", str(fs.get("mset", "-")), str(fs.get("alloc", "-")),
                         str(len(parts)), "1", str(occ), str(len(wasm)), " ".join(sorted(fs))] + [n for n in names]
                        + [f"{names[i]} <{k}" for i, k in pre])
            nmain[str(nid)] = len(cases)
            nid += 1
    # THE MODULE'S EXPORTED FUNCTIONS, each called once with every argument 0 from the state the module starts
    # in: a test AS SHIPPED of its own per module (`own_exports` chooses the functions). The modules whose test
    # can be written, each set of bodies once, spread over the modules read.
    ready, done, noown = [], set(), collections.Counter()
    for label, path, al, mine in owns:
        m = W.Module(path)
        mine = mine[:OWNCASES]
        parts = reach(m, W, D, [al] + mine)
        if parts is None:
            noown["a function reached is not read, or calls through a table"] += 1
            continue
        gt = R.global_types(m.bytes)
        used = sorted({g for p_ in parts.values() for g in p_[4]})
        if any(not isinstance(g, int) or g >= len(gt) or gt[g] != I32 for g in used):
            noown["a global that is not a 32-bit integer"] += 1
            continue
        ng = max(used) + 1 if used else 0
        start = shipped_start(W, G, m, ng)
        if start is None or parts[al][5] is None:
            noown["no start that can be written as it shipped"] += 1
            continue
        key = tuple(parts[f][3] for f in mine)
        if key in done:
            noown["the same bodies as a module before"] += 1
            continue
        done.add(key)
        ready.append((label, path, al, mine, parts, ng, start))
    if OWNTESTS and len(ready) > OWNTESTS:
        step = (len(ready) - 1) / (OWNTESTS - 1) if OWNTESTS > 1 else 0
        ready = [ready[round(t * step)] for t in range(OWNTESTS)]
    elif not OWNTESTS:
        ready = []
    nown, nownc = 0, 0
    for label, path, al, mine, parts, ng, (inits, simg, spages) in ready:
        cases = [[("call", f, [("c", 0)] * len(parts[f][0]), bool(parts[f][1]))] for f in mine]
        names = [f"the exported function {f}, every argument 0" for f in mine]
        what = (f"AS SHIPPED, THE EXPORTED FUNCTION(S) {' '.join(str(f) for f in mine)} each called once with every "
                f"argument 0: the module's own data ({len(simg)} bytes), globals and {spages} page(s)")
        wasm = build(R, D, parts, ng, simg, cases, spages, None, spages, None, inits, None)
        for d in (f"{out}/t", f"{out}/x/t"):
            with open(f"{d}/w{nid}.wasm", "wb") as o:
                o.write(wasm)
        with open(f"{out}/image-{nid}.txt", "w", encoding="utf-8") as o:
            o.write(" ".join(str(b) for b in simg) + "\n")
        with open(f"{out}/cases-{nid}.txt", "w", encoding="utf-8") as o:
            o.write("".join(f"{n}\t{coq_steps(c)}\t{len(c)}\n" for n, c in zip(names, cases)))
        open(f"{out}/pre-{nid}.txt", "w", encoding="utf-8").close()
        with open(f"{out}/meta-{nid}.txt", "w", encoding="utf-8") as o:
            o.write(f"{ng}\n{' '.join(str(f) for f in sorted(parts))}\nalloc={al}\n0\n{spages}\nship\n{spages}\n"
                    + "ship " + " ".join(str(v) for v in inits) + "\n")
        with open(f"{out}/shipped-{nid}.txt", "w", encoding="utf-8") as o:
            o.write(" ".join(str(b) for b in open(path, "rb").read()) + "\n")
        rows.append([str(nid), "mod", f"{label} [{what}]", "-", str(al), str(len(parts)), "1", "1", str(len(wasm)),
                     "alloc"] + names)
        nmain[str(nid)] = len(cases)
        ncases += len(cases)
        nown += 1
        nownc += len(cases)
        nid += 1
    print(f"tests of THE MODULE'S EXPORTED FUNCTIONS (each called once with every argument 0, as shipped): modules "
          f"with such a function by the tool's reading {len(owns)}; left out: "
          + ("; ".join(f"{k} {v}" for k, v in sorted(noown.items())) or "none")
          + f"; tests written {nown} (at most {OWNTESTS}: MOD_OWN_TESTS), {nownc} function(s) in all")
    for d in (out, f"{out}/x"):
        with open(f"{d}/tests.tsv", "w", encoding="utf-8") as o:
            o.write("".join("\t".join(r) + "\n" for r in rows))
    print(f"modules read: {read}; with a routine the tool's reader guesses: {with_any}; left out: "
          + ("; ".join(f"{k} {v}" for k, v in sorted(left.items())) or "none")
          + f"; distinct (the bytes of every function reached, and which are the routines): {len(seen)}; sets of "
          f"bodies taken: {len(keys)} ({nrel} with a routine that gives a block up, called by itself in the cases "
          f"of {WIDE} pages); tests written: {len(rows)}, {ncases} case(s) in all, and {nprefix} shorter list(s) "
          f"of their steps the engine runs besides (where a case traps: at which step); sets with a test AS "
          f"SHIPPED: {nship} (the first set of each combination of routines that has such a start; sets without "
          f"one: {noship} -- a global that starts as no constant under 2^31, a data section with another kind of "
          f"entry, or data past {SHIPMAX} bytes); sets with a test that keeps the module's imports: {nkept} (the "
          f"first of each combination whose module imports only functions an engine has); tests as shipped in "
          f"which the stand-ins of the imports RETURN: {nret} (at most {RETTESTS}: MOD_RET_TESTS)")
    for r in rows:
        print(f"   test {r[0]}: {r[2]} (routines: {r[9]}; {r[5]} function(s) reached, each its own bytes; the module "
              f"{r[8]} byte(s)); those bytes ship in {r[7]} module(s) of those read; {nmain[r[0]]} case(s)")


def answers(path):
    got = {}
    for line in open(path, encoding="utf-8"):
        t = line.rstrip("\n").split("\t")
        if len(t) == 3:
            got[(t[0], int(t[1]))] = t[2]
    return got


def goals(out, apath, xpath, gdir):
    os.makedirs(gdir, exist_ok=True)
    ans, xans = answers(apath), answers(xpath)
    # where the engine trapped, of its own report (the runners write it when asked: TRAP_PLACES): per (test, case)
    # the reason (`unreachable`, `bounds`, `other`) and the function it stopped in (-1: not read)
    places = {}
    tpath = apath[:-4] + "-traps.tsv" if apath.endswith(".tsv") else ""
    if tpath and os.path.exists(tpath):
        for line in open(tpath, encoding="utf-8"):
            t = line.rstrip("\n").split("\t")
            if len(t) >= 4:
                places[(t[0], int(t[1]))] = (t[2], int(t[3]) if re.fullmatch(r"-?\d+", t[3]) else -1)
    open(f"{gdir}/bindex.tsv", "w", encoding="utf-8").close()
    with open(f"{gdir}/index.tsv", "w", encoding="utf-8") as idx:
        for line in open(f"{out}/tests.tsv", encoding="utf-8"):
            t = line.rstrip("\n").split("\t")
            nid, label = t[0], t[2]
            meta = open(f"{out}/meta-{nid}.txt", encoding="utf-8").read().split("\n")
            ng, fs, _kinds, swapped, pg, kind, mx = meta[:7]
            gstart = meta[7].split()[1:] if len(meta) > 7 and meta[7].startswith("ship") else None
            img = open(f"{out}/image-{nid}.txt", encoding="utf-8").read().split()
            wasm = open(f"{out}/t/w{nid}.wasm", "rb").read()
            rows_ = [c.rstrip("\n").split("\t") for c in open(f"{out}/cases-{nid}.txt", encoding="utf-8")]
            cases = [r[1] for r in rows_]
            lens = [int(r[2]) for r in rows_]
            pre = [tuple(int(v) for v in l.split("\t")) for l in open(f"{out}/pre-{nid}.txt", encoding="utf-8") if l.strip()]
            eng, swp, left, tpos, esteps = [], [], collections.Counter(), [], []
            efuns, ewhys, said = [], [], collections.Counter()
            for i in range(len(cases)):
                a = ans.get((nid, i), "error:no answer")
                x = xans.get((nid, i), "error:no answer")
                if a != "trap":
                    efuns.append("-1")
                    ewhys.append("-1")
                if a.isdigit():
                    eng.append(f"Some {a}")
                    esteps.append("-1")
                elif a == "trap":
                    eng.append("None")
                    left["trap"] += 1
                    tpos.append(str(i))
                    # the engine's own report: 1 `unreachable` (the one instruction `mfun` traps at), 2 an address
                    # out of bounds, 3 anything else or not read
                    why, fn = places.get((nid, i), ("?", -1))
                    code = {"unreachable": 1, "bounds": 2}.get(why, 3)
                    said[why if code != 3 else "not read" if why == "?" else "other"] += 1
                    if code == 3 or fn < 0:
                        left["place not read"] += 1
                    efuns.append(str(fn))
                    ewhys.append(str(code))
                    # the step the engine trapped at: the first shorter list of this case's steps that traps is
                    # one step longer than the steps that went through; none traps: the last step
                    short = [(k, ans.get((nid, len(cases) + j), "error:no answer"))
                             for j, (ci, k) in enumerate(pre) if ci == i]
                    if any(v != "trap" and not v.isdigit() for _k, v in short):
                        left["error"] += 1
                    trapped = [k for k, v in short if v == "trap"]
                    esteps.append(str((min(trapped) if trapped else lens[i]) - 1))
                else:
                    eng.append("Some (-1)")          # no number the fold gives: the statement does not compile
                    esteps.append("-1")
                    left["error"] += 1
                swp.append(f"Some {x}" if x.isdigit() else "None")
            # the control is stated when the engine answered every case of the exchanged module and one number
            # of it is another
            ctl = (kind == "agree" and swapped == "1"
                   and all(xans.get((nid, i), "error").isdigit() or xans.get((nid, i)) == "trap" for i in range(len(cases)))
                   and any(e != x for e, x in zip(eng, swp)))
            # the place of the engine's traps is in the statement when every one of them was read: "1" all of them
            # (each `unreachable`); "2" those the engine does not report at an address out of bounds (the reference
            # run has no end of memory: of a trap so reported the statement asks no place)
            place = ("-" if not left["trap"] or kind not in ("agree", "ship") else "0" if left["place not read"]
                     else "2" if said["bounds"] else "1")
            idx.write(f"MF_{nid}\t{label}\t{t[9]}\t{len(cases)}\t{left['trap']}\t{left['error']}\t{swapped}\t{pg}\t{kind}"
                      f"\t{','.join(tpos) or '-'}\t{mx}\t{1 if ctl else 0}\t{place}"
                      f"\t{said['unreachable']},{said['bounds']},{said['other']},{said['not read']}\n")
            alloc = next((kv.split("=")[1] for kv in _kinds.split() if kv.startswith("alloc=")), None)

            def lst(name, items):
                if len(items) <= 16384:
                    return f"Definition {name} : list Z := [{'; '.join(items)}].\n"
                # a long list in pieces
                parts_ = [items[i:i + 4096] for i in range(0, len(items), 4096)]
                return ("".join(f"Definition {name}_{i} : list Z := [{'; '.join(c)}].\n" for i, c in enumerate(parts_))
                        + f"Definition {name} : list Z := " + " ++ ".join(f"{name}_{i}" for i in range(len(parts_))) + ".\n")
            glos = "; ".join(f"({g}, {gstart[g] if gstart is not None else BASE})" for g in range(int(ng)))
            call = f"{DEPTH} (Z.to_nat {FUEL})"
            if kind in ("agree", "ship", "beyond"):
                # THE SAME TEST IN A MEMORY THAT ENDS (proofs/GuardPartModDiffB.v over proofs/GuardPartBounded.v's
                # `mfunb`: an access past the end of the test's pages traps), a statement of its own (MB_<id>): the
                # engine's numbers; and, of every case, the step with no state, the function and the reason are the
                # engine's -- of a trap the engine reports at an address out of bounds too, which the statement over
                # `mfun` (MF_<id>) cannot ask. The tests whose memory grows are not asked here (the size is one
                # number). Where a trap's place was not read of the engine's report, the steps alone are asked.
                place_b = "-" if not left["trap"] else "0" if left["place not read"] else "1"
                with open(f"{gdir}/MB_{nid}.v", "w", encoding="utf-8") as o:
                    o.write("From Stdlib Require Import ZArith List Bool.\n"
                            "From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardWasmRef GuardWasmRefDiff "
                            "GuardPartModDiff GuardPartBounded GuardPartModDiffB.\nImport ListNotations.\nOpen Scope Z_scope.\n")
                    o.write(lst("WASM", [str(b) for b in wasm]))
                    o.write(lst("IMG", img))
                    o.write(lst("FS", fs.split()))
                    o.write(f"Definition GLOS : list (Z * Z) := [{glos}].\n" if glos
                            else "Definition GLOS : list (Z * Z) := [].\n")
                    o.write("Definition ENGINE : list (option Z) := [" + "; ".join(eng) + "].\n")
                    o.write("Definition CASES : list (list sstep) :=\n  [" + ";\n   ".join(cases) + "].\n")
                    o.write("Definition ESTEPS : list Z := [" + "; ".join(esteps) + "].\n")
                    o.write("Definition EFUNS : list Z := [" + "; ".join(efuns) + "].\n")
                    o.write("Definition EWHYS : list Z := [" + "; ".join(ewhys) + "].\n")
                    o.write(f"Eval vm_compute in (3231, mod_reads WASM IMG GLOS FS {pg}).\n")
                    o.write(f"Definition WHEREB : list (Z * Z * Z) := Eval vm_compute in "
                            f"(mod_where_b {pg} {call} WASM IMG GLOS CASES).\n")
                    # a state; a trap at an instruction that is no call; AN ACCESS PAST THE END; out of fuel; out of
                    # depth or no tree; otherwise
                    o.write("Eval vm_compute in (3232, [count_where 0 WHEREB; count_where 1 WHEREB; count_where 5 WHEREB; "
                            "count_where 2 WHEREB; count_where 3 WHEREB; count_where 4 WHEREB]).\n")
                    o.write("Eval vm_compute in (3233, where_differ_b WHEREB ESTEPS EFUNS EWHYS).\n")
                    o.write(f"Definition GOTB : list (option Z) := Eval vm_compute in "
                            f"(mod_all_b {call} {pg} {ng} WASM IMG GLOS CASES).\n")
                    o.write("Eval vm_compute in (3234, differ_t GOTB ENGINE).\n")
                    # the statement names the computations themselves: closing it, the kernel goes through them again
                    asks_b = (f"where_ok_b (mod_where_b {pg} {call} WASM IMG GLOS CASES) ESTEPS EFUNS EWHYS"
                              if place_b != "0" else
                              f"steps_ok_b (mod_where_b {pg} {call} WASM IMG GLOS CASES) ESTEPS")
                    o.write("Example in_a_memory_that_ends_the_module_ends_as_the_engines : "
                            f"mod_reads WASM IMG GLOS FS {pg} && same_t (mod_all_b {call} {pg} {ng} WASM IMG GLOS CASES) ENGINE\n"
                            f"  && {asks_b} = true.\n"
                            "Proof. vm_cast_no_check (@eq_refl bool true). Qed.\n")
                with open(f"{gdir}/bindex.tsv", "a", encoding="utf-8") as bidx:
                    bidx.write(f"MB_{nid}\t{label}\t{kind}\t{len(cases)}\t{left['trap']}\t{left['error']}\t{pg}\t{place_b}"
                               f"\t{said['unreachable']},{said['bounds']},{said['other']},{said['not read']}\n")
            with open(f"{gdir}/MF_{nid}.v", "w", encoding="utf-8") as o:
                o.write("From Stdlib Require Import ZArith List Bool.\n"
                        "From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardWasmRef GuardWasmRefDiff "
                        + ("GuardPartHeapStart " if kind == "ship" else "")
                        + "GuardPartModDiff.\nImport ListNotations.\nOpen Scope Z_scope.\n")
                o.write(lst("WASM", [str(b) for b in wasm]))
                o.write(lst("IMG", img))
                o.write(lst("FS", fs.split()))
                o.write(f"Definition GLOS : list (Z * Z) := [{glos}].\n" if glos
                        else "Definition GLOS : list (Z * Z) := [].\n")
                o.write("Definition ENGINE : list (option Z) := [" + "; ".join(eng) + "].\n")
                if kind == "grow":
                    # a memory that grows: the steps with the pages told, and the pages each case ends with
                    o.write("Definition CASES : list (list gstep * Z) :=\n  [" + ";\n   ".join(cases) + "].\n")
                    o.write(f"Definition WHYS : list Z := Eval vm_compute in (mod_whys_g {call} {pg} WASM IMG GLOS CASES).\n")
                    o.write(f"Eval vm_compute in (3201, mod_reads_g WASM IMG GLOS FS {pg} {mx}).\n")
                    o.write("Eval vm_compute in (3203, [count_why 0 WHYS; count_why 1 WHYS; count_why 2 WHYS; "
                            "count_why 3 WHYS]).\n")
                    o.write("Eval vm_compute in (3205, WHYS).\n")
                    o.write(f"Definition GOT : list (option Z) := Eval vm_compute in (mod_all_g {call} {pg} {ng} WASM IMG GLOS CASES).\n")
                    o.write("Eval vm_compute in (3202, differ_t GOT ENGINE).\n")
                    o.write("Example the_module_ends_as_the_engines_where_memory_grows : "
                            f"mod_reads_g WASM IMG GLOS FS {pg} {mx} && same_t (mod_all_g {call} {pg} {ng} WASM IMG GLOS CASES) ENGINE\n"
                            "  && all_some ENGINE = true.\n"
                            "Proof. vm_cast_no_check (@eq_refl bool true). Qed.\n")
                    continue
                o.write("Definition CASES : list (list sstep) :=\n  [" + ";\n   ".join(cases) + "].\n")
                o.write("Definition SWAPPED : list (option Z) := [" + "; ".join(swp) + "].\n")
                o.write("Definition ESTEPS : list Z := [" + "; ".join(esteps) + "].\n")
                # why there is no state, followed down the calls, and at which step
                o.write(f"Definition DEEP : list (Z * Z) := Eval vm_compute in (mod_deep {pg} {call} WASM IMG GLOS CASES).\n")
                o.write("Eval vm_compute in (3207, [count_deep 0 DEEP; count_deep 1 DEEP; count_deep 2 DEEP; "
                        "count_deep 3 DEEP; count_deep 4 DEEP]).\n")
                o.write(f"Definition WHYS : list Z := Eval vm_compute in (mod_whys {pg} {call} WASM IMG GLOS CASES).\n")
                o.write(f"Eval vm_compute in (3201, mod_reads WASM IMG GLOS FS {pg}).\n")
                o.write("Eval vm_compute in (3203, [count_why 0 WHYS; count_why 1 WHYS; count_why 2 WHYS; "
                        "count_why 3 WHYS]).\n")
                o.write("Eval vm_compute in (3205, WHYS).\n")
                if kind == "beyond":
                    # Not a statement of agreement: the engine trapped in every case (an address past the end
                    # of its memory); how `mfun`, whose memory is every address, ends them is printed above
                    # (and, followed down the calls, in 3207).
                    o.write("Example the_engine_traps_in_every_case : "
                            f"mod_reads WASM IMG GLOS FS {pg} && all_none ENGINE = true.\n"
                            "Proof. vm_cast_no_check (@eq_refl bool true). Qed.\n")
                    continue
                o.write(f"Definition GOT : list (option Z) := Eval vm_compute in (mod_all {call} {pg} {ng} WASM IMG GLOS CASES).\n")
                o.write("Eval vm_compute in (3202, differ_t GOT ENGINE).\n")
                o.write("Eval vm_compute in (3204, differ_t GOT SWAPPED).\n")
                ships = ""
                if kind == "ship":
                    # the start is the shipped module's: its bytes, read by the kernel
                    o.write(lst("SHIPPED", open(f"{out}/shipped-{nid}.txt", encoding="utf-8").read().split()))
                    o.write(f"Eval vm_compute in (3213, ships_as SHIPPED IMG GLOS {pg}).\n")
                    # ... the shipped module's start is a heap in the invariant (proofs/GuardPartHeapStart.v's
                    # `start_ok` of its allocator: no start section, one memory and none imported among what it
                    # asks), and every function reached that the shipped module defines has in the engine's module
                    # the tree the kernel reads of it in the shipped one
                    o.write(f"Eval vm_compute in (3215, start_ok SHIPPED {alloc}).\n")
                    o.write("Eval vm_compute in (3216, bodies_as SHIPPED WASM FS).\n")
                    # ... and the functions reached are closed under the calls of the shipped module's own trees
                    # (none through the table): the execution comes to no function but those
                    o.write("Eval vm_compute in (3219, fs_closed SHIPPED FS).\n")
                    ships = (f"ships_as SHIPPED IMG GLOS {pg} && start_ok SHIPPED {alloc} && bodies_as SHIPPED WASM FS\n"
                             "  && fs_closed SHIPPED FS && ")
                # how the cases end when the environment answers one page more than the memory has
                # (3209: the reasons; 0 is a state)
                o.write(f"Eval vm_compute in (3209, map fst (mod_deep {int(pg) + 1} {call} WASM IMG GLOS CASES)).\n")
                o.write("Eval vm_compute in (3208, differ_z (deep_steps DEEP) ESTEPS).\n")
                o.write("Eval vm_compute in (3212, deep_steps DEEP).\n")
                # The statement names the computation itself, not the list printed above: closing it, the
                # kernel reads the module's bytes and computes `mfun` through every case again. It says the
                # engine's numbers; that no case ran out of fuel or depth anywhere down its calls; and that
                # `mfun` has no state at the step the engine trapped at.
                # Where every trap of the engine's was read of its own report, the statement asks its PLACE too:
                # the function `mfun` has no state in is the function the engine stopped in, and the engine's
                # reason is `unreachable` (`where_ok`; an address out of bounds does not compile).
                if place in ("1", "2"):
                    o.write("Definition EFUNS : list Z := [" + "; ".join(efuns) + "].\n")
                    o.write("Definition EWHYS : list Z := [" + "; ".join(ewhys) + "].\n")
                    # computed once for the two prints (the statement below names the computation itself and makes
                    # the kernel go through it again)
                    o.write(f"Definition WHERE_ : list (Z * Z * Z) := Eval vm_compute in "
                            f"(mod_where {pg} {call} WASM IMG GLOS CASES).\n")
                    o.write("Eval vm_compute in (3214, map snd WHERE_).\n")
                    # of the traps the engine reports at an address out of bounds: in how many the function is the same
                    o.write("Eval vm_compute in (3217, oob_same WHERE_ EFUNS EWHYS).\n")
                    if place == "2":
                        # ... and, of those traps: the function of the FIRST ACCESS PAST THE END OF MEMORY in the
                        # module's own execution of that step (the reference run's memory has no end; an engine
                        # stops there) -- in how many it is the function the engine stopped in, in how many the
                        # execution has no such access (printed here; the statement below asks the first of the two)
                        o.write(f"Eval vm_compute in (3218, oob_first (mod_oob {pg} {call} WASM IMG GLOS CASES ESTEPS EWHYS) "
                                f"EFUNS EWHYS).\n")
                    asks = (f"{'where_ok' if place == '1' else 'where_part'} "
                            f"(mod_where {pg} {call} WASM IMG GLOS CASES) ESTEPS EFUNS EWHYS")
                    if place == "2":
                        # ... and THE STATEMENT ASKS IT of every trap the engine reports at an address out of bounds:
                        # the first access past the end of memory, in the module's own execution of that step, is in
                        # the function the engine stopped in (the count `oob_first` gives is the count of such traps)
                        asks += (f"\n  && Nat.eqb (fst (oob_first (mod_oob {pg} {call} WASM IMG GLOS CASES ESTEPS EWHYS) "
                                 f"EFUNS EWHYS)) (length (filter (fun w : Z => w =? 2) EWHYS))")
                else:
                    asks = f"deep_ok (mod_deep {pg} {call} WASM IMG GLOS CASES) ESTEPS"
                o.write(("Example the_module_ends_as_the_engines_from_the_start_it_ships_with : " if ships
                         else "Example the_module_ends_as_the_engines : ")
                        + f"{ships}mod_reads WASM IMG GLOS FS {pg} && same_t (mod_all {call} {pg} {ng} WASM IMG GLOS CASES) ENGINE\n"
                        f"  && {asks} = true.\n"
                        "Proof. vm_cast_no_check (@eq_refl bool true). Qed.\n")
                if ctl:
                    # the control, read by the kernel: the module with the rotations exchanged
                    xw = open(f"{out}/x/t/w{nid}.wasm", "rb").read()
                    o.write(lst("XWASM", [str(b) for b in xw]))
                    o.write(f"Definition XGOT : list (option Z) := Eval vm_compute in (mod_all {call} {pg} {ng} XWASM IMG GLOS CASES).\n")
                    o.write("Eval vm_compute in (3210, differ_t XGOT SWAPPED).\n")
                    o.write("Eval vm_compute in (3211, differ_t XGOT ENGINE).\n")
                    o.write("Example the_exchanged_module_ends_as_the_engines_and_otherwise : "
                            f"mod_reads XWASM IMG GLOS FS {pg}\n"
                            f"  && ctl_ok (mod_all {call} {pg} {ng} XWASM IMG GLOS CASES) SWAPPED ENGINE = true.\n"
                            "Proof. vm_cast_no_check (@eq_refl bool true). Qed.\n")
    print(f"statements written: {sum(1 for _ in open(f'{gdir}/index.tsv', encoding='utf-8'))}")


def verdict(out, gdir, engine):
    tot = collections.Counter()
    bad = 0
    for line in open(f"{gdir}/index.tsv", encoding="utf-8"):
        goal, label, kinds, n, traps, errors, swapped, pg, kind, tpos, mx, ctl, place, esaid = line.rstrip("\n").split("\t")
        try:
            rc = open(f"{gdir}/{goal}.rc", encoding="utf-8").read().split()[0]
        except (OSError, IndexError):
            rc = "98"
        try:
            text = "".join(open(f"{gdir}/{goal}.log", encoding="utf-8", errors="replace").read().split())
        except OSError:
            text = ""
        reads = re.search(r"=\(3201,(true|false)\)", text)
        dif = re.search(r"=\(3202,(-?\d+)\)", text)
        whys = re.search(r"=\(3203,\[([^\]]*)\]\)", text)
        swp = re.search(r"=\(3204,(-?\d+)\)", text)
        deep = re.search(r"=\(3207,\[([^\]]*)\]\)", text)
        stepd = re.search(r"=\(3208,(-?\d+)\)", text)
        mdeep = re.search(r"=\(3209,\[([^\]]*)\]\)", text)
        xsame = re.search(r"=\(3210,(-?\d+)\)", text)
        xother = re.search(r"=\(3211,(-?\d+)\)", text)
        shp = re.search(r"=\(3213,(true|false)\)", text)
        kfun = re.search(r"=\(3214,\[([^\]]*)\]\)", text)
        ksame = re.search(r"=\(3217,(\d+)%?n?a?t?\)", text)
        kfirst = re.search(r"=\(3218,\((\d+)%?n?a?t?,(\d+)%?n?a?t?\)\)", text)
        sok = re.search(r"=\(3215,(true|false)\)", text)
        bok = re.search(r"=\(3216,(true|false)\)", text)
        cok = re.search(r"=\(3219,(true|false)\)", text)
        w = [int(v) for v in whys.group(1).split(";")] if whys else []
        dp = [int(v) for v in deep.group(1).split(";")] if deep and deep.group(1) else []
        said = "the statement compiles" if rc == "0" else f"THE STATEMENT DOES NOT COMPILE (exit {rc})"
        read = (f"the kernel reads the engine's module (every function reached a tree, the globals, the image, a "
                f"memory of {pg} page(s)): {reads.group(1) if reads else '?'}")
        if kind == "beyond":
            tot["b tests"] += 1
            tot["b cases"] += int(n)
            tot["b trap"] += int(traps)
            ok = (rc == "0" and reads and reads.group(1) == "true" and int(n) > 0 and int(errors) == 0
                  and int(traps) == int(n) and len(w) == 4)
            print(f"   {goal}: {label} (routines: {kinds}): {said}; {read}; cases {n}; the engine trapped in {traps}, "
                  f"did not answer {errors}; how `mfun` ends them (a state, a trap, out of fuel, no answer): {w}")
            if ok:
                tot["b ok"] += 1
                for i, v in enumerate(w):
                    tot[("b why", i)] += v
                for i, v in enumerate(dp):
                    tot[("b deep", i)] += v
            else:
                bad += 1
                tot["past the end: the engine did not trap in every case, or the statement has no answer"] += 1
            continue
        if kind == "grow":
            tot["g tests"] += 1
            tot["g cases"] += int(n)
            tot["g trap"] += int(traps)
            ok = (rc == "0" and reads and reads.group(1) == "true" and dif and dif.group(1) == "0" and int(n) > 0
                  and int(errors) == 0 and len(w) == 4 and w[2] == 0 and w[3] == 0)
            print(f"   {goal}: {label} (routines: {kinds}): {said}; the kernel reads the engine's module (every function "
                  f"reached a tree, the globals, the image, a memory of {pg} page(s) that may grow to {mx}): "
                  f"{reads.group(1) if reads else '?'}; cases {n}, differing from the engine "
                  f"{dif.group(1) if dif else '?'}; how `mfun` ends them (a state, a trap, out of fuel, no answer): {w}; "
                  f"the engine trapped in {traps}, did not answer {errors}")
            if ok:
                tot["g agree"] += 1
                tot["g state"] += w[0]
                tot["g ktrap"] += w[1]
            else:
                bad += 1
                tot["a memory that grows: a number differs, or the statement has no answer"] += 1
            continue
        ship = kind == "ship"
        imp = "IMPORT(S) KEPT" in label
        own = "THE EXPORTED FUNCTION(S)" in label
        ret = re.search(r"THE STAND-INS OF THE MODULE'S (\d+) IMPORT\(S\) RETURN", label)
        tot["ret tests"] += bool(ret)
        tot["ret cases"] += int(n) if ret else 0
        bigt = "A TABLE OF REAL CONTENTS" in label
        tot["own tests"] += own
        tot["own cases"] += int(n) if own else 0
        tot["own trap"] += int(traps) if own else 0
        tot["big tests"] += bigt
        tot["imp tests"] += imp
        tot["imp cases"] += int(n) if imp else 0
        wide = pg != "1" and not ship
        tot["ship tests"] += ship
        tot["ship cases"] += int(n) if ship else 0
        tot["ship trap"] += int(traps) if ship else 0
        tot["tests"] += 1
        tot["cases"] += int(n)
        tot["trap"] += int(traps)
        tot["error"] += int(errors)
        tot["wide tests"] += wide
        tot["wide cases"] += int(n) if wide else 0
        ok = (rc == "0" and reads and reads.group(1) == "true" and dif and dif.group(1) == "0" and int(n) > 0
              and int(errors) == 0
              # no case out of fuel or depth anywhere down its calls, and the step the engine's
              and len(dp) == 5 and dp[2] == dp[3] == dp[4] == 0 and stepd and stepd.group(1) == "0"
              # a test as shipped: the kernel reads the image, the globals and the pages of the shipped module
              and (not ship or (shp is not None and shp.group(1) == "true" and sok is not None
                               and sok.group(1) == "true" and bok is not None and bok.group(1) == "true"
                               and cok is not None and cok.group(1) == "true"))
              # the control, where it is stated: the exchanged module's numbers are the engine's for it, and others
              and (ctl != "1" or (xsame and xsame.group(1) == "0" and xother and int(xother.group(1)) > 0)))
        md = [int(v) for v in mdeep.group(1).split(";")] if mdeep and mdeep.group(1) else []
        told = md
        at = [int(i) for i in tpos.split(",")] if tpos != "-" else []
        goes = sum(1 for i in at if i < len(told) and told[i] == 0)
        print(f"   {goal}: {label} (routines: {kinds}): {said}; {read}; cases {n}, differing from the engine "
              f"{dif.group(1) if dif else '?'}; how `mfun` ends them (a state, a trap, out of fuel, no answer): {w}; the "
              f"engine trapped in {traps}, did not answer {errors}; why there is no state, followed down the calls "
              f"(a state, a trap at an instruction that is no call, out of fuel, out of depth or no tree, otherwise): "
              f"{dp}; steps at which `mfun` has no state that are not the engine's: {stepd.group(1) if stepd else '?'}; "
              f"told one page more, `mfun` ends in a state in {goes} "
              f"of those {len(at)}; with the rotations exchanged the engine's number is another in "
              f"{swp.group(1) if swp else '?'}"
              + (f"; THE KERNEL READS THAT START OF THE SHIPPED MODULE'S BYTES: {shp.group(1) if shp else '?'}; that "
                 f"start is a heap in the invariant (`start_ok` of the shipped module's allocator): "
                 f"{sok.group(1) if sok else '?'}; every function reached that the shipped module defines has the tree "
                 f"the kernel reads of it in the shipped module: {bok.group(1) if bok else '?'}; every call of those "
                 f"trees is by index and of a function reached: {cok.group(1) if cok else '?'}"
                 if ship else "")
              + ("" if place == "-" else
                 f"; the engine's own report of its traps (`unreachable`, an address out of bounds, another reason, "
                 f"not read): {esaid}; "
                 + (f"THE STATEMENT ASKS THEIR PLACE (the function `mfun` has no state in is the one the engine "
                    f"stopped in, and its reason is `unreachable`); the functions, a case (-1: a state): "
                    f"[{kfun.group(1) if kfun else '?'}]" if place == "1"
                    else f"THE STATEMENT ASKS THE PLACE OF THOSE THE ENGINE CALLS `unreachable` ONLY; of those it "
                    f"reports at an address out of bounds it asks no place of where `mfun` has no state (the reference "
                    f"run's memory has no end: a store past the engine's memory goes on in it, and `mfun` has no state "
                    f"at a later instruction of the same step) -- in {ksame.group(1) if ksame else '?'} of them the "
                    f"function is the engine's all the same; of each of them THE STATEMENT ASKS that THE FIRST ACCESS "
                    f"PAST THE END OF MEMORY in the module's own execution of that step is in the function the engine "
                    f"stopped in (the kernel's count: {kfirst.group(1) if kfirst else '?'}; no such access: "
                    f"{kfirst.group(2) if kfirst else '?'}); "
                    f"the functions, a case (-1: a state): [{kfun.group(1) if kfun else '?'}]"
                    if place == "2"
                    else "their place is NOT in the statement (a trap's report was not read)"))
              + (f"; the kernel reads the exchanged module: its numbers differ from the engine's for it in "
                 f"{xsame.group(1) if xsame else '?'}, from the shipped module's in {xother.group(1) if xother else '?'}"
                 if ctl == "1" else ""))
        if place != "-":
            tot["trap tests"] += 1
            tot["place asked"] += place == "1"
            tot["place part"] += place == "2"
            if place == "2":
                tot["oob same"] += int(ksame.group(1)) if ksame else 0
                tot["oob same unread"] += 0 if ksame else 1
                tot["oob first"] += int(kfirst.group(1)) if kfirst else 0
                tot["oob none"] += int(kfirst.group(2)) if kfirst else 0
                tot["oob first unread"] += 0 if kfirst else 1
                tot["oob traps"] += int(esaid.split(",")[1])
            for i, v in enumerate(int(x) for x in esaid.split(",")):
                tot[("said", i)] += v
        if ok:
            tot["agree"] += 1
            tot["place agree"] += place == "1"
            tot["place part agree"] += place == "2"
            tot["wide agree"] += wide
            tot["ship agree"] += ship
            tot["imp agree"] += imp
            tot["big agree"] += bigt
            tot["ship state"] += w[0] if ship else 0
            tot["ship ktrap"] += w[1] if ship else 0
            if ret:
                # where the cases trapped: the functions the statement asked (the engine's, when it asked the place)
                fns = [int(v) for v in kfun.group(1).split(";")] if kfun and kfun.group(1) else []
                tot["ret agree"] += 1
                tot["ret traps"] += sum(1 for v in fns if v >= 0)
                tot["ret traps in a body"] += sum(1 for v in fns if v >= int(ret.group(1)))
                tot["ret place asked"] += place == "1"
                tot["ret place part"] += place == "2"
            tot["own agree"] += own
            tot["own agreed cases"] += int(n) if own else 0
            tot["own state"] += w[0] if own else 0
            tot["own ktrap"] += w[1] if own else 0
            for i, v in enumerate(w):
                tot[("why", i)] += v
            tot["swap"] += int(swp.group(1)) if swp and int(swapped) else 0
            tot["swapped"] += int(swapped)
            tot["told traps"] += len(at)
            tot["told goes"] += goes
            for i, v in enumerate(dp):
                tot[("deep", i)] += v
            for i in at:
                if i < len(told) and told[i] != 0 and i < len(md):
                    tot[("told deep", md[i])] += 1
            if ctl == "1":
                tot["ctl tests"] += 1
                tot["ctl other"] += int(xother.group(1))
                tot["big ctl"] += bigt
                tot["big other"] += int(xother.group(1)) if bigt else 0
        elif (reads and reads.group(1) == "true" and int(errors) == 0 and dif and len(w) == 4 and w[2] > 0 and w[3] == 0
              and int(dif.group(1)) == w[2] and int(traps) == 0 and len(dp) == 5 and dp[3] == dp[4] == 0
              and (not ship or (shp is not None and shp.group(1) == "true" and sok is not None
                                and sok.group(1) == "true" and bok is not None and bok.group(1) == "true"
                                and cok is not None and cok.group(1) == "true"))):
            # THE MODEL'S BOUND WAS SPENT: every case that differs from the engine is one `mfun` runs out of fuel in
            # (the function's own, or a callee's), and nothing else is amiss. That is what the condition says ONLY
            # because the engine trapped in no case of the test (`traps` 0): a case out of fuel then differs (the
            # engine left a state, the model none), so as many differing as out of fuel are the same cases. With a
            # trap of the engine's in the test a case out of fuel need not differ, and another case could -- such a
            # test is a disagreement, as before. NOT COMPARED -- neither an agreement nor
            # a number that differs: the statement does not compile, and the test is in neither count
            tot["spent"] += 1
            tot["spent cases"] += w[2]
            tot["own spent"] += own
            tot["ship spent"] += ship
        else:
            bad += 1
            if reads and reads.group(1) == "false":
                tot["not read"] += 1
            elif int(errors):
                tot["the engine did not answer"] += 1
            elif reads and dif and dif.group(1) != "0":
                tot["a number differs"] += 1
            else:
                tot["no answer"] += 1
    print(f"== {engine}: `mfun` over the trees the kernel reads of the engine's module, through each case's calls, "
          f"against the engine's run of the same bytes")
    print(f"   tests {tot['tests']}; in agreement (every case: the engine's number, or no state where it trapped) "
          f"{tot['agree']}; cases {tot['cases']}; cases the engine trapped in {tot['trap']}, did not answer {tot['error']}")
    print(f"   NOT COMPARED -- `mfun` ran out of the fuel its statement gives it ({FUEL} instructions in one function) in "
          f"every case of the test that differs from the engine, and nothing else is amiss: {tot['spent']} test(s), "
          f"{tot['spent cases']} case(s); as shipped {tot['ship spent']}, of the exported functions' "
          f"{tot['own spent']}. Their statements do not compile; they are in neither count (no agreement is said of "
          f"them, and no number of theirs differs)")
    print(f"   of those, in a memory of {WIDE} pages (the edges of the largest class): tests {tot['wide tests']}; in "
          f"agreement {tot['wide agree']}; cases {tot['wide cases']}")
    print(f"   of those, AS SHIPPED (the image the shipped module's own data segments leave, its globals as it starts "
          f"them, the pages its memory starts with -- each read by the kernel of the shipped module's bytes): tests "
          f"{tot['ship tests']}; in agreement {tot['ship agree']}; cases {tot['ship cases']} (`mfun` ends them: in a "
          f"state {tot['ship state']}, in a trap {tot['ship ktrap']}); the engine trapped in {tot['ship trap']}")
    print(f"   of the tests as shipped, THE MODULE'S EXPORTED FUNCTIONS, each called once with every argument 0 (the "
          f"functions are chosen by the tool's reading -- they call the allocator and otherwise functions that write "
          f"nothing, and hold a store --: no statement rests on that reading; the label of a test names them): tests "
          f"{tot['own tests']}; in agreement {tot['own agree']}; functions called {tot['own cases']}, in the tests in "
          f"agreement {tot['own agreed cases']} (`mfun` ends them: in a state {tot['own state']}, in a trap "
          f"{tot['own ktrap']}); the engine trapped in {tot['own trap']}; not compared (the model's fuel spent) "
          f"{tot['own spent']} test(s)")
    print(f"   of the tests as shipped, THE STAND-INS OF THE MODULE'S IMPORTS RETURN (a call of an import comes back, with "
          f"nothing or a zero: what traps after it is an instruction of a body): tests {tot['ret tests']}; in "
          f"agreement {tot['ret agree']}; cases {tot['ret cases']}; of the tests in agreement, whose statement asks the "
          f"place of every trap {tot['ret place asked']}, of those the engine calls `unreachable` only "
          f"{tot['ret place part']}; cases `mfun` has no state in {tot['ret traps']}, of them IN A FUNCTION THE "
          f"SHIPPED MODULE DEFINES (its index at or past the count of the module's imports; the kernel is asked that "
          f"the engine's module has there the tree it reads of the shipped module: `bodies_as`) "
          f"{tot['ret traps in a body']}")
    print(f"   of those, WITH THE MODULE'S IMPORTS KEPT (its function imports in the engine's module, the bodies at "
          f"their own indices after them): tests {tot['imp tests']}; in agreement {tot['imp agree']}; cases "
          f"{tot['imp cases']}")
    print(f"   of those, A TABLE OF REAL CONTENTS ({BIG} puts from room 1, the keys strings written into blocks): tests "
          f"{tot['big tests']}; in agreement {tot['big agree']}; with its control read by the kernel (the rotations "
          f"exchanged) {tot['big ctl']}, the exchanged module's numbers other than the shipped module's in "
          f"{tot['big other']} case(s)")
    print(f"   how `mfun` ends the cases of the tests in agreement: in a state {tot[('why', 0)]}; in a trap "
          f"{tot[('why', 1)]}; out of fuel {tot[('why', 2)]}; with no answer {tot[('why', 3)]}")
    print(f"   why `mfun` has no state in a case, followed down the failed calls (tests in agreement): a trap at an "
          f"instruction that is no call {tot[('deep', 1)]}; out of fuel {tot[('deep', 2)]}; out of depth or a function "
          f"without a tree {tot[('deep', 3)]}; otherwise {tot[('deep', 4)]} -- each statement asks the last three to "
          f"be 0, and the step at which `mfun` has no state to be the step the engine trapped at")
    print(f"   THE PLACE OF A TRAP, of the engine's own report: tests with a case the engine trapped in "
          f"{tot['trap tests']}; whose statement asks the place of every one (the function `mfun` has no state in is "
          f"the function the engine stopped in, and the engine's reason is `unreachable`) {tot['place asked']}, in "
          f"agreement {tot['place agree']}; whose statement asks it of the traps the engine calls `unreachable` and "
          f"asks NO PLACE of those it reports at an address out of bounds {tot['place part']}, in agreement "
          f"{tot['place part agree']}; the engine's reasons over those tests' traps: `unreachable` {tot[('said', 0)]}, "
          f"an address out of bounds {tot[('said', 1)]}, another {tot[('said', 2)]}, not read {tot[('said', 3)]}")
    print(f"      WHERE THE ENGINE STOPS AT AN ADDRESS OUT OF BOUNDS THE MODEL DOES NOT: the reference run's memory has "
          f"no end. `mfun` has no state at the same STEP (each statement asks that), at a later instruction; the "
          f"function it has no state in is the engine's all the same in {tot['oob same']} of those traps"
          + (f" ({tot['oob same unread']} test(s) whose number was not read)" if tot["oob same unread"] else ""))
    print(f"      THE FIRST ACCESS PAST THE END OF MEMORY in the module's own execution of the step (computed by the "
          f"kernel over `mfun`'s events and those of the calls it entered, in the order they ran; each test's "
          f"statement asks it of every such trap, so a test in agreement has it for all of its own): of the "
          f"{tot['oob traps']} trap(s) the engine reports at an address out of bounds in those tests, "
          f"it is in the function the engine stopped in for {tot['oob first']}; the execution has no such access for "
          f"{tot['oob none']}"
          + (f" ({tot['oob first unread']} test(s) whose numbers were not read)" if tot["oob first unread"] else ""))
    print(f"   in a memory that GROWS (one page that may grow to {GROWMAX}; the environment of a call answers that "
          f"`memory.grow` did not fail and hands back the memory the call was entered with; the pages told after a "
          f"step folded against the engine's own `memory.size`): tests {tot['g tests']}; in agreement {tot['g agree']}; "
          f"cases {tot['g cases']} (`mfun` ends them: in a state {tot['g state']}, in a trap {tot['g ktrap']}); the "
          f"engine trapped in {tot['g trap']}")
    print(f"   the control (the two rotations exchanged in the engine's module, {tot['swapped']} test(s) with both): "
          f"the engine's number is another in {tot['swap']} case(s) -- those in which a rotation ran and the two "
          f"leave different memories; READ BY THE KERNEL in {tot['ctl tests']} test(s): `mfun` over the exchanged "
          f"module's bytes folds to the engine's numbers for it in every case, and to other numbers than the shipped "
          f"module's in {tot['ctl other']} case(s)")
    print(f"   WHERE THE MODEL AND THE ENGINE PART (not agreement; numbers of the model's edge):")
    print(f"   an environment that answers one page more than the memory has: of the {tot['told traps']} case(s) the "
          f"engine trapped in (tests in agreement), `mfun` so told ends in a state in {tot['told goes']}; the others, "
          f"followed down: a trap at an instruction that is no call {tot[('told deep', 1)]}; out of fuel "
          f"{tot[('told deep', 2)]}; out of depth or no tree {tot[('told deep', 3)]}; otherwise {tot[('told deep', 4)]}")
    print(f"   addresses past the end of memory: tests {tot['b tests']}; cases {tot['b cases']}; the engine trapped in "
          f"{tot['b trap']}; of the {tot['b ok']} test(s) in which it trapped in every case, `mfun` ends the cases: in a "
          f"state {tot[('b why', 0)]}; in a trap {tot[('b why', 1)]}; out of fuel {tot[('b why', 2)]}; with no answer "
          f"{tot[('b why', 3)]}; followed down the calls: a trap at an instruction that is no call "
          f"{tot[('b deep', 1)]}; out of fuel {tot[('b deep', 2)]}; out of depth or no tree {tot[('b deep', 3)]}; "
          f"otherwise {tot[('b deep', 4)]}")
    # a run in which no memory grew, or no control was read by the kernel though there were tests with both
    # rotations, has not shown what it is run for
    if tot["g agree"] == 0:
        print("   NO TEST of a memory that grows is in agreement")
        bad += 1
    if tot["big agree"] == 0:
        print("   NO TEST of a table of real contents is in agreement")
        bad += 1
    if tot["imp agree"] == 0:
        print("   NO TEST that keeps the module's imports is in agreement")
        bad += 1
    if tot["ship agree"] == 0:
        print("   NO TEST as shipped is in agreement")
        bad += 1
    if tot["big tests"] and tot["swapped"] and not tot["big ctl"]:
        print("   THE TABLE OF REAL CONTENTS has no control read by the kernel")
        bad += 1
    if tot["swapped"] and tot["ctl tests"] == 0:
        print("   NO CONTROL was read by the kernel though there were tests with both rotations")
        bad += 1
    if bad or tot["tests"] == 0 or tot["cases"] == 0:
        print(f"   NOT IN AGREEMENT: {bad} test(s) -- the kernel does not read the engine's module as the script wrote "
              f"it: {tot['not read']}; the engine did not answer a case: {tot['the engine did not answer']}; a number "
              f"is not the engine's, or a trap is on one side only: {tot['a number differs']}; the statement has no "
              f"answer: {tot['no answer']}; a test past the end of memory in which the engine did not trap in every "
              f"case, or without an answer: "
              f"{tot['past the end: the engine did not trap in every case, or the statement has no answer']}; a test "
              f"of a memory that grows not in agreement: "
              f"{tot['a memory that grows: a number differs, or the statement has no answer']}")
        return 1
    return 0


def bverdict(out, gdir, engine):
    """The statements in a memory that ends (MB_<id>, of `goals`): what each says, and the totals."""
    tot = collections.Counter()
    bad = 0
    for line in open(f"{gdir}/bindex.tsv", encoding="utf-8"):
        goal, label, kind, n, traps, errors, pg, place, esaid = line.rstrip("\n").split("\t")
        try:
            rc = open(f"{gdir}/{goal}.rc", encoding="utf-8").read().split()[0]
        except (OSError, IndexError):
            rc = "98"
        try:
            text = "".join(open(f"{gdir}/{goal}.log", encoding="utf-8", errors="replace").read().split())
        except OSError:
            text = ""
        reads = re.search(r"=\(3231,(true|false)\)", text)
        ws = re.search(r"=\(3232,\[([^\]]*)\]\)", text)
        df = re.search(r"=\(3233,\((-?\d+),(-?\d+),(-?\d+),(-?\d+)\)\)", text)
        dif = re.search(r"=\(3234,(-?\d+)\)", text)
        w = [int(v) for v in ws.group(1).split(";")] if ws and ws.group(1) else []
        d4 = [int(v) for v in df.groups()] if df else []
        eu, eb, eo, en = (int(v) for v in esaid.split(","))
        tot["tests"] += 1
        tot["cases"] += int(n)
        tot["trap"] += int(traps)
        tot[("tests", kind)] += 1
        tot[("cases", kind)] += int(n)
        tot["e unreachable"] += eu
        tot["e bounds"] += eb
        tot["e other"] += eo
        tot["e not read"] += en
        # the statement compiles (the kernel computed the two lists again and they are what it asks); and the
        # numbers printed beside it say the same
        ok = (rc == "0" and reads and reads.group(1) == "true" and dif and dif.group(1) == "0" and int(n) > 0
              and int(errors) == 0 and len(w) == 6 and w[3] == w[4] == w[5] == 0 and len(d4) == 4 and d4[0] == 0
              and (place == "0" or (d4[1] == 0 and d4[2] == 0)))
        print(f"   {goal}: {label} [{kind}; a memory of {pg} page(s) that ends]: "
              + ("the statement compiles" if rc == "0" else f"THE STATEMENT DOES NOT COMPILE (exit {rc})")
              + f"; the kernel reads the engine's module: {reads.group(1) if reads else '?'}; cases {n}, differing from "
              f"the engine {dif.group(1) if dif else '?'}; how the bounded execution ends them (a state, a trap at an "
              f"instruction that is no call, AN ACCESS PAST THE END, out of fuel, out of depth or no tree, otherwise): "
              f"{w}; the engine trapped in {traps} (`unreachable`, an address out of bounds, another reason, not read: "
              f"{esaid}), did not answer {errors}; cases whose step / function / reason is not the engine's, and cases "
              f"that end at a store step of their own past the end (no function asked): {d4}"
              + ("" if place != "0" else "; A TRAP'S PLACE WAS NOT READ: the statement asks the steps alone"))
        if ok:
            tot["agree"] += 1
            tot[("agree", kind)] += 1
            tot["agree cases"] += int(n)
            tot["agree trap"] += int(traps)
            tot["agree state"] += w[0]
            tot["agree unreachable"] += w[1]
            tot["agree past"] += w[2]
            tot["agree own store"] += d4[3]
            tot["agree e bounds"] += eb
            tot["agree e unreachable"] += eu
            tot["agree placed"] += place != "0"
        elif (reads and reads.group(1) == "true" and int(errors) == 0 and dif and len(w) == 6 and w[3] > 0
              and w[4] == w[5] == 0 and int(dif.group(1)) == w[3] and int(traps) == 0 and len(d4) == 4
              and d4[0] == w[3] and d4[1] == d4[2] == 0):
            # THE MODEL'S BOUND WAS SPENT -- `verdict`'s rule, in a memory that ends: the engine trapped in no case of
            # the test, and every case that differs from it is one the bounded execution runs out of fuel in (as many
            # differing as out of fuel, and no step, function or reason amiss beyond those). NOT COMPARED: the
            # statement does not compile, and the test is in neither count
            tot["spent"] += 1
            tot["spent cases"] += w[3]
            tot[("spent", kind)] += 1
        else:
            bad += 1
            tot["not read" if not (reads and reads.group(1) == "true") else "no answer" if rc != "0" and not dif
                else "differs"] += 1
    print(f"== THE MODULE'S OWN EXECUTION IN A MEMORY THAT ENDS (proofs/GuardPartBounded.v's `mfunb`: an access past the "
          f"end of the test's pages traps; proofs/GuardPartModDiffB.v) AGAINST {engine}")
    print(f"   tests {tot['tests']} (one page or more, as written: {tot[('tests', 'agree')]}; as shipped: "
          f"{tot[('tests', 'ship')]}; handed an address past the end: {tot[('tests', 'beyond')]}; the tests of a memory "
          f"that grows are not asked here); cases {tot['cases']}; the engine trapped in {tot['trap']} (its own report: "
          f"`unreachable` {tot['e unreachable']}, an address out of bounds {tot['e bounds']}, another reason "
          f"{tot['e other']}, not read {tot['e not read']})")
    print(f"   IN AGREEMENT: {tot['agree']} test(s) ({tot[('agree', 'agree')]} / {tot[('agree', 'ship')]} / "
          f"{tot[('agree', 'beyond')]}), {tot['agree cases']} case(s): the bounded execution folds to the engine's "
          f"number in every case the engine answered ({tot['agree state']}), and has no state at the step the engine "
          f"trapped at in the others ({tot['agree trap']}); of those, in the tests where every trap's place was read "
          f"({tot['agree placed']} test(s)), THE FUNCTION IS THE ONE THE ENGINE STOPPED IN AND THE REASON IS THE "
          f"ENGINE'S: a trap at an instruction that is no call where the engine says `unreachable` "
          f"({tot['agree unreachable']} case(s); the engine's count there {tot['agree e unreachable']}), AN ACCESS PAST "
          f"THE END OF MEMORY where the engine says an address out of bounds ({tot['agree past']} case(s); the "
          f"engine's count there {tot['agree e bounds']}) -- {tot['agree own store']} of them a store step of the "
          f"case's own exported function, of which no function is asked")
    print(f"   NOT COMPARED -- the bounded execution ran out of the fuel its statement gives it ({FUEL} instructions in one "
          f"function) in every case of the test that differs from the engine, the engine trapped in no case of the test, "
          f"and nothing else is amiss: {tot['spent']} test(s) ({tot[('spent', 'agree')]} / {tot[('spent', 'ship')]} / "
          f"{tot[('spent', 'beyond')]}), {tot['spent cases']} case(s). Their statements do not compile; they are in "
          f"neither count (no agreement is said of them, and no number of theirs differs)")
    print("   NOT SAID: that the bounded execution is what an engine does elsewhere (these are the cases run); anything of "
          "a memory that grows; that the size told is the engine's beyond the module's own declaration, which the kernel "
          "reads (`mod_reads`)")
    if bad or tot["tests"] == 0:
        print(f"   NOT IN AGREEMENT: {bad} test(s) -- the kernel does not read the engine's module: {tot['not read']}; the "
              f"statement has no answer: {tot['no answer']}; a number, a step, a function or a reason is not the "
              f"engine's: {tot['differs']}")
        return 1
    return 0


if __name__ == "__main__":
    if CMD == "gen":
        gen(ARGS[0], int(ARGS[1]), ARGS[2:])
    elif CMD == "goals":
        goals(ARGS[0], ARGS[1], ARGS[2], ARGS[3])
    elif CMD == "verdict":
        sys.exit(verdict(ARGS[0], ARGS[1], ARGS[2]))
    elif CMD == "bverdict":
        sys.exit(bverdict(ARGS[0], ARGS[1], ARGS[2]))
    else:
        sys.exit(__doc__)
