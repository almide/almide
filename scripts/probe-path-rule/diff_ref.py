#!/usr/bin/env python3
"""Cross-check the kernel's REFERENCE RUN of a function body against a real engine.

proofs/GuardWasmRef.v states how a function body runs (blocks on a stack of their own, `br` by
depth, a loop that starts again, `if` / `else`, stores that write bytes, a call that
leaves what an oracle says), and proofs/GuardPathAdequate.v's theorem is about that run. Nothing
ties the run to WebAssembly but reading it. This script makes it something an engine can
contradict.

A TEST is the whole body of a function of a shipped module, byte for byte, in a module written
around it:

  - every function the body calls is a STAND-IN at the same index with the same signature. It
    does what the kernel's oracle says of call number k (proofs/GuardWasmRefDiff.v, `stub`): it
    leaves fixed small numbers, sets every global to a fixed small number, and writes all of
    memory with a fixed pattern of small 32-bit words;
  - the globals the body names are there with their own types, zero at first, and memory is one
    page whose first 4096 bytes are the image (image.txt) and whose every other byte is zero;
  - a state is the body's arguments and two numbers more (GuardWasmRefDiff.v's `first_state`;
    in tests.tsv under the names -1 and -2): the number of the first call, so that what the
    stand-ins leave differs from state to state, and the memory the body starts in, the image
    or the words the stand-in of some call writes. The first state of a test has both 0;
  - one exported function per state (`s0`, `s1`, ...) sets those two, calls the body with that
    state's arguments and returns ONE number folded from everything the run leaves that the body can
    reach: the values the function returns, every global, the number of calls made, every
    call in order (the function called and the arguments given it, which each stand-in folds
    into a log), and every byte of memory (the one page).

The statement put to the kernel is that its run of the same bytes from the same state folds to
the same number (`ref_sum`). A float is its bits on both sides.

An integer instruction outside the kernel's table (the kernel's run takes it as SOME function
of its operands) is given the engine's meaning in GuardWasmRefDiff.v (`uo_real`, `bo_real`).

Not taken: a body with a `br_table` (GuardWasmRef.v's reader does not read one into a tree: no
body of the corpus holds one), with an indirect call (the stand-in would need the table), with `memory.size`
or `memory.grow` (the oracle's answer is not the engine's), with a float instruction that
computes (no meaning is given for those), with a block that has a type index, or with a value
that is not a number.

  diff_ref.py gen <out dir> <seed> <max tests, 0 for all> <states per test> <list.tsv> <modules dir>
      <list.tsv>: program, name; the modules are <modules dir>/<name>.wasm.
      writes <out>/t/w<id>.wasm, <out>/tests.tsv (id, `ref`, kind, first module, function,
      results, occurrences, globals, the opcodes in the body, the body's bytes, then one state a
      column as `local>value,...`), <out>/calls.tsv (id, `index:operands:results ...`),
      <out>/wrong.tsv (the control's bodies) and <out>/image.txt.
      With `wrong` after <modules dir>: besides <out>/w/t/w<j>.wasm, the same module around each
      wrong body, with <out>/w/tests.tsv and <out>/w/of.tsv (j, id, byte, what was made wrong).
  diff_ref.py select <pool dir> <out dir> <states> <pool's answers.tsv> <the wrong bodies' answers.tsv>
                     <answers to write> [<another engine's pool answers> <where to write them> ...]
      <pool dir> is a `gen ... wrong` with MORE states a test than wanted. Keeps <states> of
      them a test: first those from which the ENGINE leaves one number for the body as it is and
      another for a wrong body, then the pool's first. The kernel is not asked. Writes <out dir>
      as `gen` would (tests.tsv with the states kept, calls.tsv, wrong.tsv, image.txt), the
      answers for the states kept, <out>/chosen.tsv, and <out>/w: the wrong bodies as tests of
      their own, with the engine's numbers for THEM (<out>/w/answers.tsv).
  diff_ref.py wasmtime <out dir> <wasmtime> <jobs> <answers.tsv> [<pool dir>]
      runs every function with `wasmtime run --invoke`; one line a state: id, state, and the
      number returned (unsigned 64-bit), `trap`, or `error:<text>`. With <pool dir>: the states
      are the ones `select` kept, run in the pool's modules.
  diff_ref.py goals <out dir> <answers.tsv> <goals dir> <per file> <fuel> [<answers already asked>]
      writes <goals dir>/X_<n>.v, <goals dir>/index.tsv (file, position, id, state, engine) and
      the control <goals dir>/C_<n>.v with <goals dir>/wrong.tsv. With a second engine's
      answers after a first's: only the states it answers with a number of its own.
  diff_ref.py verdict <out dir> <goals dir> <engine name>
      reads each .rc / .log and prints the totals and every disagreement.
  diff_ref.py engines <answers.tsv> <answers.tsv>
      the two engines against each other, state by state.

The control (cut by `gen`, written by `goals`, read by `verdict`): bodies made WRONG on purpose
(the condition of a `br_if` or of an `if` turned round, a loop read as a block, a `br` that
leaves one block more, a `br_table` with its first target and its default exchanged), each put
to the kernel with the engine's numbers for the body as it is. The test is worth what it notices:
a wrong instruction the states do not come to, or come to with the same end either way, leaves
the same number.

A run that traps in the engine has nothing to compare (the kernel's run goes on where the
specification traps on an address or a division) and is counted apart; so is one the engine did
not finish in time.
"""
import collections
import concurrent.futures
import os
import random
import re
import subprocess
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import wasm_read as W
import diff_windows as D

I32, I64, F32, F64 = 0x7F, 0x7E, 0x7D, 0x7C
NUM = (I32, I64, F32, F64)
CONTROL = {0x02, 0x03, 0x04, 0x0C, 0x0D, 0x0E}
# The numeric instructions with a meaning: the kernel's table (GuardPath.v) and the ones
# GuardWasmRefDiff.v gives the engine's meaning (`uo_real`, `bo_real`): every integer
# instruction, and the reinterpretations (the same bits).
INT_OPS = set(range(69, 91)) | set(range(103, 139)) | {167, 172, 173} | set(range(188, 197))
LONGEST = 1500          # bytes of body
IMAGE = 4096
CK = 65536              # GuardWasmRefDiff.v's CK: the whole page
P = 65537               # GuardWasmRefDiff.v's fold1
WRONG_PER = 40


def refused(x):
    """Why an instruction keeps its body out, or None."""
    op = x.op
    if op in (0x00, 0x01, 0x05, 0x0B, 0x0C, 0x0D, 0x0F, 0x10, 0x12, 0x1A, 0x1B,
              0x20, 0x21, 0x22, 0x23, 0x24, 0x41, 0x42, 0x43, 0x44):
        return None
    if op == 0x0E:
        return "a br_table (the tree reader does not read one)"
    if op in (0x02, 0x03, 0x04):
        return None if x.imm == 0x40 or x.imm in NUM else "a block with a type index"
    if 0x28 <= op <= 0x3E or op in INT_OPS:
        return None
    if op == 0xFC and x.sub in (10, 11):
        return None
    if op in (0x11, 0x13):
        return "an indirect call"
    if op in (0x3F, 0x40):
        return "memory.size or memory.grow"
    if 0x45 <= op <= 0xC4 or (op == 0xFC and x.sub is not None and x.sub <= 7):
        return "a float instruction that computes"
    return "another instruction the kernel's run gives no meaning"


def global_types(b):
    """The value type of every global of a module: the imported ones, then its own."""
    out, p = [], 8
    while p < len(b):
        sid = b[p]
        size, p = W.uleb(b, p + 1)
        end = p + size
        if sid == 2:
            n, q = W.uleb(b, p)
            for _ in range(n):
                ln, q = W.uleb(b, q); q += ln
                ln, q = W.uleb(b, q); q += ln
                kind = b[q]; q += 1
                if kind == 0:
                    _, q = W.uleb(b, q)
                elif kind == 1:
                    q += 1
                    fl = b[q]; _, q = W.uleb(b, q + 1)
                    if fl & 1:
                        _, q = W.uleb(b, q)
                elif kind == 2:
                    fl = b[q]; _, q = W.uleb(b, q + 1)
                    if fl & 1:
                        _, q = W.uleb(b, q)
                elif kind == 3:
                    out.append(b[q]); q += 2
                elif kind == 4:
                    _, q = W.uleb(b, q + 1)
                else:
                    raise W.Unread(f"an import of kind {kind}")
        elif sid == 6:
            n, q = W.uleb(b, p)
            for _ in range(n):
                out.append(b[q]); q += 2
                while b[q] != 0x0B:                     # the initial value: a constant expression
                    op = b[q]
                    if op in (0x41, 0x42):
                        _, q = W.sleb(b, q + 1)
                    elif op == 0x43:
                        q += 5
                    elif op == 0x44:
                        q += 9
                    elif op in (0x23, 0xD2):
                        _, q = W.uleb(b, q + 1)
                    elif op == 0xD0:
                        q += 2
                    elif op in (0x6A, 0x6B, 0x6C, 0x7C, 0x7D, 0x7E):
                        q += 1
                    else:
                        raise W.Unread("a global's initial value")
                q += 1
        p = end
    return out


def bits_const(t, v):
    """A constant of type t whose bits are v."""
    if t == I32:
        return b"\x41" + D.sleb(v - (1 << 32) if v >= 1 << 31 else v)
    if t == I64:
        return b"\x42" + D.sleb(v - (1 << 64) if v >= 1 << 63 else v)
    if t == F32:
        return b"\x43" + v.to_bytes(4, "little")
    return b"\x44" + v.to_bytes(8, "little")


# An i32 on the stack as a value of type t with the same bits; a value of type t as the i64 of
# its bits.
FROM_I32 = {I32: b"", I64: b"\xAD", F32: b"\xBE", F64: b"\xAD\xBF"}
TO_I64 = {I32: b"\xAD", I64: b"", F32: b"\xBC\xAD", F64: b"\xBD"}


def i32c(v):
    return b"\x41" + D.sleb(v)


def decl(types):
    run = []
    for t in types:
        if run and run[-1][1] == t:
            run[-1][0] += 1
        else:
            run.append([1, t])
    return D.vec([D.uleb(c) + bytes([t]) for c, t in run])


def module(sig, ltypes, body, callees, gtypes, states, image, starts=None, real=None):
    """The module around one body. sig: (parameter types, result types) of the function;
    ltypes: the locals it declares; callees: {function index: (parameters, results)};
    gtypes: the types of globals 0..; states: a list of lists of values, one a parameter;
    starts: per state, (the number of the first call, the memory: 0 the image, m + 1 the words
    the stand-in of call m writes). real: {function index: (the locals it declares, its body)}
    -- a function the body calls that is NOT a stand-in but those bytes (it then keeps no log
    and no count: scripts/probe-yardstick/bal_follow.py)."""
    params, results = sig
    types = []

    def tix(ps, rs):
        key = (tuple(ps), tuple(rs))
        if key not in types:
            types.append(key)
        return types.index(key)

    t_void, t_wrap = tix([], []), tix([], [I64])
    nstub = max(callees) + 1 if callees else 0
    smash, inner, kg = nstub, nstub + 1, len(gtypes)
    getk = b"\x23" + D.uleb(kg)
    geth, seth = b"\x23" + D.uleb(kg + 1), b"\x24" + D.uleb(kg + 1)
    more = geth + b"\x42" + D.sleb(P) + b"\x7E"          # the log so far, times P
    ftypes, codes = [], []
    # The stand-ins. Each folds into the log (a global of its own) its own index and the
    # arguments it was given, from the last: the kernel's `call_log`. Call number k leaves
    # (k * 11 + j * 29 + 3) mod 64, j values from the top.
    for x in range(nstub):
        if x not in callees:
            ftypes.append(t_void)
            codes.append(b"\x00\x0B")
            continue
        ps, rs = callees[x]
        if real and x in real:
            ftypes.append(tix(ps, rs))
            codes.append(decl(real[x][0]) + real[x][1])
            continue
        ftypes.append(tix(ps, rs))
        code = b"\x00" + more + b"\x42" + D.sleb(x) + b"\x7C" + seth
        for a in reversed(range(len(ps))):
            code += more + b"\x20" + D.uleb(a) + TO_I64[ps[a]] + b"\x7C" + seth
        for j, t in enumerate(rs):
            code += getk + i32c(11) + b"\x6C" + i32c((len(rs) - 1 - j) * 29 + 3) + b"\x6A" + i32c(63) + b"\x71" + FROM_I32[t]
        codes.append(code + b"\x10" + D.uleb(smash) + b"\x0B")
    # What every call does besides: word w of memory becomes (w * 13 + k * 7) mod 64, global g
    # becomes (k * 5 + g * 3 + 1) mod 1024, and k goes up.
    code = b"\x01\x01\x7F" + b"\x03\x40"
    code += b"\x20\x00" + i32c(2) + b"\x74"
    code += b"\x20\x00" + i32c(13) + b"\x6C" + getk + i32c(7) + b"\x6C" + b"\x6A" + i32c(63) + b"\x71"
    code += b"\x36\x02\x00"
    code += b"\x20\x00" + i32c(1) + b"\x6A" + b"\x22\x00" + i32c(16384) + b"\x49" + b"\x0D\x00" + b"\x0B"
    for g, t in enumerate(gtypes):
        code += getk + i32c(5) + b"\x6C" + i32c(g * 3 + 1) + b"\x6A" + i32c(1023) + b"\x71" + FROM_I32[t] + b"\x24" + D.uleb(g)
    code += getk + i32c(1) + b"\x6A" + b"\x24" + D.uleb(kg) + b"\x0B"
    ftypes.append(t_void)
    codes.append(code)
    # The body itself.
    ftypes.append(tix(params, results))
    codes.append(decl(ltypes) + body)
    # One function a state: the arguments, the body, and the fold (local 0: the number so far,
    # local 1: the address).
    fold = b"\x20\x00" + b"\x42" + D.sleb(P) + b"\x7E" + b"\x7C" + b"\x21\x00"
    tail = b""
    for t in reversed(results):
        tail += TO_I64[t] + fold
    for g, t in enumerate(gtypes):
        tail += b"\x23" + D.uleb(g) + TO_I64[t] + fold
    tail += getk + b"\xAD" + fold
    tail += geth + fold
    # Memory, every byte of the page, folded apart in 63 bits (local 2; GuardWasmRefDiff.v's
    # `foldm`: the kernel does it in machine numbers), and that number folded in last.
    tail += b"\x03\x40" + b"\x20\x02" + b"\x42" + D.sleb(P) + b"\x7E" + b"\x20\x01" + b"\x31\x00\x00" + b"\x7C"
    tail += b"\x42" + D.sleb((1 << 63) - 1) + b"\x83" + b"\x21\x02"
    tail += b"\x20\x01" + i32c(1) + b"\x6A" + b"\x22\x01" + i32c(CK) + b"\x49" + b"\x0D\x00" + b"\x0B"
    tail += b"\x20\x02" + fold
    tail += b"\x20\x00" + b"\x0B"
    for n, st in enumerate(states):
        z, m = starts[n] if starts else (0, 0)
        # Where the state starts (GuardWasmRefDiff.v's `first_state`): the calls are numbered
        # from z, and with m > 0 every word w of memory is (w * 13 + (m - 1) * 7) mod 64, what
        # the stand-in of call m - 1 writes (local 1 counts the words and is 0 again after).
        first = i32c(z) + b"\x24" + D.uleb(kg) if z else b""
        if m:
            first += b"\x03\x40"
            first += b"\x20\x01" + i32c(2) + b"\x74"
            first += b"\x20\x01" + i32c(13) + b"\x6C" + i32c(7 * (m - 1)) + b"\x6A" + i32c(63) + b"\x71"
            first += b"\x36\x02\x00"
            first += b"\x20\x01" + i32c(1) + b"\x6A" + b"\x22\x01" + i32c(16384) + b"\x49" + b"\x0D\x00" + b"\x0B"
            first += i32c(0) + b"\x21\x01"
        ftypes.append(t_wrap)
        codes.append(b"\x03\x01\x7E\x01\x7F\x01\x7E" + first + b"".join(bits_const(t, v) for t, v in zip(params, st))
                     + b"\x10" + D.uleb(inner) + tail)
    mod = b"\x00asm\x01\x00\x00\x00"
    mod += D.section(1, D.vec([b"\x60" + D.vec([bytes([t]) for t in ps]) + D.vec([bytes([t]) for t in rs])
                               for ps, rs in types]))
    mod += D.section(3, D.vec([D.uleb(t) for t in ftypes]))
    mod += D.section(5, D.vec([b"\x01\x01\x01"]))
    # The body's globals, then the number of calls made and the log of them.
    mod += D.section(6, D.vec([bytes([t, 1]) + bits_const(t, 0) + b"\x0B" for t in list(gtypes) + [I32, I64]]))
    mod += D.section(7, D.vec([D.uleb(len(n)) + n + b"\x00" + D.uleb(inner + 1 + i)
                               for i, n in ((i, f"s{i}".encode()) for i in range(len(states)))]))
    mod += D.section(10, D.vec([D.uleb(len(c)) + c for c in codes]))
    mod += D.section(11, D.vec([b"\x00\x41\x00\x0b" + D.uleb(len(image)) + image]))
    return mod


def value(rng, t):
    """A value for a parameter: mostly an address in the image or a small number."""
    r = rng.random()
    if t in (I32, I64):
        if r < 0.45:
            return rng.randrange(IMAGE) & ~3
        if r < 0.75:
            return rng.randrange(64)
        if r < 0.9:
            return rng.randrange(65536)
        top = 1 << (32 if t == I32 else 64)
        return rng.choice([0, 1, 255, 256, IMAGE - 1, IMAGE, 65535, 65536, top - 1, top >> 1, rng.randrange(top)])
    top = 1 << (32 if t == F32 else 64)
    return rng.choice([0, 1, rng.randrange(IMAGE), rng.randrange(top)])


def wrong_bodies(body, ins):
    """Bodies made wrong on purpose, one of each kind: (what, byte of the instruction, how often
    a run must come to it for the change to show, bytes). `ins` are the body's instructions as
    the module reader cut them."""
    base = ins[0].at
    out, done = [], set()
    open_blocks = 0
    for x in ins:
        at = x.at - base
        if x.op in (0x02, 0x03, 0x04):
            open_blocks += 1
        elif x.op == 0x0B:
            open_blocks -= 1
        if x.op == 0x0D and "branch" not in done:
            out.append((f"the condition of the br_if at byte {at} turned round", at, 1, body[:at] + b"\x45" + body[at:]))
            done.add("branch")
        if x.op == 0x03 and "loop" not in done:
            # shows only when the loop starts again: its head twice
            out.append((f"the loop at byte {at} read as a block", at, 2, body[:at] + b"\x02" + body[at + 1:]))
            done.add("loop")
        if x.op == 0x04 and "if" not in done:
            out.append((f"the condition of the if at byte {at} turned round", at, 1, body[:at] + b"\x45" + body[at:]))
            done.add("if")
        # A branch by depth that leaves one block MORE (a block of the body, not the
        # function): shows whenever a run comes to it, unless both labels lead to the same
        # end. (One block fewer was tried first: a `br` out of a loop then restarts it, the
        # run does not end, and the kernel gives no number -- noticed, but not by a number.)
        if x.op == 0x0C and "br" not in done and x.imm + 1 < open_blocks and x.imm + 1 < 128 and x.end - x.at == 2:
            out.append((f"the depth of the br at byte {at} one more", at, 1,
                        body[:at + 1] + bytes([x.imm + 1]) + body[at + 2:]))
            done.add("br")
        # A `br_table` whose first target and default are exchanged: shows when the index is 0
        # or past the table.
        if x.op == 0x0E and "br_table" not in done and len(x.imm) >= 2 and len(x.imm) - 1 < 128 \
                and all(d < 128 for d in x.imm) and x.imm[0] != x.imm[-1] and x.end - x.at == 2 + len(x.imm):
            first, last = at + 2, at + 1 + len(x.imm)
            wb = bytearray(body)
            wb[first], wb[last] = wb[last], wb[first]
            out.append((f"the first target and the default of the br_table at byte {at} exchanged", at, 1, bytes(wb)))
            done.add("br_table")
    return out


def gen(out, seed, cap, nstates, listing, mdir, with_wrong=False):
    rng = random.Random(seed)
    os.makedirs(f"{out}/t", exist_ok=True)
    if with_wrong:
        os.makedirs(f"{out}/w/t", exist_ok=True)
    # The image: 1024 words, most of them a small number (a count a loop ends on within the
    # fuel) or an address in the image.
    words = []
    for _ in range(IMAGE // 4):
        r = rng.random()
        words.append(rng.randrange(16) if r < 0.5 else rng.randrange(IMAGE) & ~3 if r < 0.88 else rng.randrange(1 << 32))
    image = b"".join(w.to_bytes(4, "little") for w in words)
    with open(f"{out}/image.txt", "w", encoding="utf-8") as f:
        f.write(" ".join(str(b) for b in image) + "\n")
    seen = collections.OrderedDict()
    modules, bodies, why = 0, 0, collections.Counter()
    for line in open(listing, encoding="utf-8"):
        name = line.rstrip("\n").split("\t")[1]
        path = f"{mdir}/{name}.wasm"
        if not os.path.exists(path):
            continue
        try:
            m = W.Module(path)
            gall = global_types(m.bytes)
        except Exception:
            continue
        modules += 1
        for k in range(len(m.bodies)):
            bodies += 1
            try:
                ins = W.instructions(m, k)
            except W.Unread:
                why["an instruction the reader does not read"] += 1
                continue
            bad = next((r for r in (refused(x) for x in ins) if r), None)
            if bad:
                why[bad] += 1
                continue
            params, results = m.sig(k + m.nimp)
            types = D.local_types(m, k)
            callees = {x.imm: m.sig(x.imm) for x in ins if x.op in (0x10, 0x12)}
            used = [x.imm for x in ins if x.op in (0x23, 0x24)]
            ng = max(used) + 1 if used else 0
            if ng > len(gall):
                why["a global the reader does not find"] += 1
                continue
            every = list(types) + list(results) + gall[:ng] + [t for ps, rs in callees.values() for t in list(ps) + list(rs)]
            if any(t not in NUM for t in every):
                why["a value that is not a number"] += 1
                continue
            body = m.bytes[ins[0].at:ins[-1].end]
            if len(body) > LONGEST:
                why["longer than the cap"] += 1
                continue
            sigs = tuple(sorted((x, tuple(ps), tuple(rs)) for x, (ps, rs) in callees.items()))
            key = (body, tuple(types), len(params), tuple(results), tuple(gall[:ng]), sigs)
            if key in seen:
                seen[key][0] += 1
                continue
            kind = ("control" if any(x.op in CONTROL for x in ins) else "straight") + (" with calls" if callees else "")
            seen[key] = [1, kind, (name, k + m.nimp), sorted({x.op for x in ins}),
                         wrong_bodies(body, ins) if kind.startswith("control") else []]
    keys = list(seen)
    if cap and len(keys) > cap:
        rng.shuffle(keys)
        keys = keys[:cap]
    # DIFF_SHARD=<i>/<n>: this job's part of the bodies taken, every n-th from the i-th (the
    # parts of the n jobs are apart and together are all of them).
    part = os.environ.get("DIFF_SHARD", "")
    if part:
        si, sn = (int(v) for v in part.split("/"))
        every = len(keys)
        keys = [k for i, k in enumerate(keys) if i % sn == si]
        print(f"part {si} of {sn}: {len(keys)} of the {every} bodies taken")
    rows, wrong, calls = [], [], []
    wrows, wof = [], []
    for nid, key in enumerate(keys):
        body, types, nparams, results, gtypes, sigs = key
        occ, kind, where, ops, wr = seen[key]
        states = [[value(rng, t) for t in types[:nparams]] for _ in range(nstates)]
        # Where each state starts: the first as before (calls from 0, the image); the others
        # with the calls numbered from some z < 64, and one in two in the words some call writes.
        starts = [(0, 0)] + [(rng.randrange(64), rng.randrange(1, 65) if rng.random() < 0.5 else 0)
                             for _ in range(nstates - 1)]
        callees = {x: (ps, rs) for x, ps, rs in sigs}
        with open(f"{out}/t/w{nid}.wasm", "wb") as f:
            f.write(module((types[:nparams], results), types[nparams:], body, callees, gtypes, states, image, starts))
        cols = [",".join([f"{x}>{v}" for x, v in enumerate(st)]
                         + ([f"-1>{z}"] if z else []) + ([f"-2>{m}"] if m else [])) or "-"
                for st, (z, m) in zip(states, starts)]
        rows.append([str(nid), "ref", kind, where[0], str(where[1]), str(len(results)), str(occ), str(len(gtypes)),
                     " ".join(str(o) for o in ops), " ".join(str(b) for b in body)] + cols)
        calls.append((str(nid), " ".join(f"{x}:{len(ps)}:{len(rs)}" for x, ps, rs in sigs)))
        wrong += [(str(nid), what, str(at), str(need), " ".join(str(b) for b in wb)) for what, at, need, wb in wr]
        if with_wrong:
            # The same module around each wrong body, for the engine: `select` keeps the states
            # from which the engine itself tells a wrong body from the body as it is.
            for what, at, _need, wb in wr:
                j = len(wrows)
                with open(f"{out}/w/t/w{j}.wasm", "wb") as f:
                    f.write(module((types[:nparams], results), types[nparams:], wb, callees, gtypes, states, image, starts))
                wrows.append([str(j), "wrong", kind, where[0], str(where[1]), str(len(results)), str(occ), str(len(gtypes)),
                              " ".join(str(o) for o in ops), " ".join(str(b) for b in wb)] + cols)
                wof.append((str(j), str(nid), str(at), what))
    for name, table in (("tests", rows), ("calls", calls), ("wrong", wrong)):
        with open(f"{out}/{name}.tsv", "w", encoding="utf-8") as f:
            for r in table:
                f.write("\t".join(r) + "\n")
    if with_wrong:
        for name, table in (("tests", wrows), ("of", wof)):
            with open(f"{out}/w/{name}.tsv", "w", encoding="utf-8") as f:
                for r in table:
                    f.write("\t".join(r) + "\n")
    print(f"{modules} module(s), {bodies} function body(ies); {sum(v[0] for v in seen.values())} an engine can run "
          f"in a module of stand-ins, {len(seen)} distinct; {len(keys)} taken, {nstates} states each")
    kinds = collections.Counter(seen[k][1] for k in keys)
    print("  taken: " + "; ".join(f"{k} {n}" for k, n in sorted(kinds.items()))
          + f"; with a loop {sum(1 for k in keys if 3 in seen[k][3])}; with a br {sum(1 for k in keys if 0x0C in seen[k][3])}"
          + f"; with a br_table {sum(1 for k in keys if 0x0E in seen[k][3])}; bodies made wrong for the control {len(wrong)}")
    print("  not taken: " + "; ".join(f"{k} {n}" for k, n in why.most_common()))


def kind_of(what):
    return ("br_if" if "of the br_if" in what else "loop" if "the loop at" in what
            else "br_table" if "of the br_table" in what else "br" if "of the br at" in what else "if")


def select(pool, out, nstates, answers, wanswers, written, others):
    """From a pool of states a test (`gen ... wrong` wrote the pool and, in <pool>/w, the same
    module around each wrong body), keep `nstates`: first the states from which the ENGINE
    leaves one number for the body as it is and ANOTHER number for a wrong body -- a state that
    goes round the loop again, takes the branch, comes to the `br` -- as few as show every
    wrong body some state shows; then the pool's first states. Nothing of the kernel is read
    here. Writes <out>/tests.tsv with the states kept (numbered anew), the engine's answers for
    them (`written`; and each of `others`, pairs of a pool's answers and where to write them),
    <out>/chosen.tsv (id, state, its number in the pool, the wrong bodies it shows), and copies
    calls.tsv, wrong.tsv and image.txt."""
    os.makedirs(out, exist_ok=True)

    def read(path):
        got = collections.defaultdict(dict)
        for line in open(path, encoding="utf-8"):
            i, s, a = line.rstrip("\n").split("\t", 2)
            got[i][int(s)] = a
        return got

    ans, wans = read(answers), read(wanswers)
    of = collections.defaultdict(list)
    for line in open(f"{pool}/w/of.tsv", encoding="utf-8"):
        j, nid, _at, what = line.rstrip("\n").split("\t", 3)
        of[nid].append((j, kind_of(what)))
    keep, rows, chosen_rows = {}, [], []
    tot = collections.Counter()
    for line in open(f"{pool}/tests.tsv", encoding="utf-8"):
        cols = line.rstrip("\n").split("\t")
        nid, states = cols[0], cols[10:]
        a = ans.get(nid, {})
        shows = collections.defaultdict(set)
        for j, kind in of[nid]:
            tot[f"{kind}: wrong bodies"] += 1
            w = wans.get(j, {})
            apart = [s for s in range(len(states)) if a.get(s, "").isdigit() and w.get(s, "").isdigit() and w[s] != a[s]]
            if apart:
                tot[f"{kind}: with a state in the pool from which the engine leaves another number"] += 1
            elif any(a.get(s, "").isdigit() and s in w and w[s] != a[s] for s in range(len(states))):
                tot[f"{kind}: told apart only by a run that traps or does not end"] += 1
            for s in apart:
                shows[s].add(j)
        left = set().union(*shows.values()) if shows else set()
        picked = []
        while left and len(picked) < nstates:
            s = max((s for s in shows if s not in picked), key=lambda s: (len(shows[s] & left), -s))
            picked.append(s)
            left -= shows[s]
        tot["wrong bodies some state shows, with no state kept for them"] += len(left)
        tot["states kept because they show a wrong body"] += len(picked)
        for s in range(len(states)):
            if len(picked) >= nstates:
                break
            if s not in picked:
                picked.append(s)
        tot["states kept"] += len(picked)
        keep[nid] = picked
        rows.append(cols[:10] + [states[s] for s in picked])
        for new, s in enumerate(picked):
            chosen_rows.append((nid, str(new), str(s), " ".join(sorted(shows.get(s, ()), key=int)) or "-"))
    for name, table in (("tests", rows), ("chosen", chosen_rows)):
        with open(f"{out}/{name}.tsv", "w", encoding="utf-8") as f:
            for r in table:
                f.write("\t".join(r) + "\n")
    for name in ("calls.tsv", "wrong.tsv", "image.txt"):
        with open(f"{pool}/{name}", encoding="utf-8") as src, open(f"{out}/{name}", "w", encoding="utf-8") as dst:
            dst.write(src.read())
    for src, dst in [(answers, written)] + others:
        got = read(src)
        with open(dst, "w", encoding="utf-8") as f:
            for nid, picked in keep.items():
                for new, s in enumerate(picked):
                    if s in got.get(nid, {}):
                        f.write(f"{nid}\t{new}\t{got[nid][s]}\n")
    # The wrong bodies as bodies of their own (<out>/w): each with the states kept for its test
    # and the engine's numbers for IT. The kernel's run of a body whose loop is a block, whose
    # branch is turned round, has to leave those too. At most WRONG_TESTS (1500) of them, evenly
    # spaced.
    os.makedirs(f"{out}/w", exist_ok=True)
    calls = {}
    for line in open(f"{pool}/calls.tsv", encoding="utf-8"):
        i, _, text = line.rstrip("\n").partition("\t")
        calls[i] = text
    wrows = [line.rstrip("\n").split("\t") for line in open(f"{pool}/w/tests.tsv", encoding="utf-8") if line.strip()]
    test_of = {j: nid for nid, js in of.items() for j, _kind in js}
    cap = int(os.environ.get("WRONG_TESTS", "1500"))
    if cap and len(wrows) > cap:
        wrows = [wrows[k * len(wrows) // cap] for k in range(cap)]
    with open(f"{out}/w/tests.tsv", "w", encoding="utf-8") as ft, open(f"{out}/w/calls.tsv", "w", encoding="utf-8") as fc, \
            open(f"{out}/w/answers.tsv", "w", encoding="utf-8") as fa:
        for cols in wrows:
            j = cols[0]
            picked = keep.get(test_of.get(j, ""), [])
            ft.write("\t".join(cols[:10] + [cols[10 + s] for s in picked]) + "\n")
            fc.write(f"{j}\t{calls.get(test_of.get(j, ''), '')}\n")
            for new, s in enumerate(picked):
                if s in wans.get(j, {}):
                    fa.write(f"{j}\t{new}\t{wans[j][s]}\n")
    with open(f"{pool}/image.txt", encoding="utf-8") as src, open(f"{out}/w/image.txt", "w", encoding="utf-8") as dst:
        dst.write(src.read())
    open(f"{out}/w/wrong.tsv", "w", encoding="utf-8").close()
    print(f"   {len(wrows)} wrong body(ies) written as tests of their own, with the engine's numbers for them (<out>/w)")
    print(f"{len(rows)} test(s), {tot['states kept']} state(s) kept of the pool's, "
          f"{tot['states kept because they show a wrong body']} of them because the engine leaves another number for a "
          f"wrong body from it; {tot['wrong bodies some state shows, with no state kept for them']} wrong body(ies) "
          f"shown only by states not kept")
    for kind in ("br_if", "loop", "if", "br", "br_table"):
        n = tot[f"{kind}: wrong bodies"]
        print(f"   a wrong {kind}: {n} body(ies); with a state in the pool from which the engine leaves another number "
              f"{tot[f'{kind}: with a state in the pool from which the engine leaves another number']}; told apart only by "
              f"a run that traps or does not end {tot[f'{kind}: told apart only by a run that traps or does not end']}")


def wasmtime(out, exe, jobs, answers, pool=None):
    """`pool`: the states of <out> were kept by `select` from that pool, whose modules hold
    them: state s of test i is the pool's state <out>/chosen.tsv names."""
    tests = D.read_tests(out)
    work = [(i, s) for i, c in tests.items() for s in range(len(c) - 10)]
    name = {}
    if pool:
        for line in open(f"{out}/chosen.tsv", encoding="utf-8"):
            i, new, s, _ = line.rstrip("\n").split("\t", 3)
            name[(i, int(new))] = int(s)

    places = []

    def one(job):
        i, s = job
        try:
            r = subprocess.run([exe, "run", "--invoke", f"s{name.get((i, s), s)}", f"{pool or out}/t/w{i}.wasm"],
                               capture_output=True, text=True, timeout=5)
        except subprocess.TimeoutExpired:
            return (i, s, "error:out of time")
        got = r.stdout.strip()
        if r.returncode == 0 and re.fullmatch(r"-?\d+", got):
            return (i, s, str(int(got) % (1 << 64)))
        err = " ".join(r.stderr.split())
        if "wasm trap" in err:
            # where, of the engine's own report (written when TRAP_PLACES names a file): the reason, and the
            # function of the first frame of its backtrace (`<wasm function N>`; -1 when none is read)
            fn = re.search(r"<wasm function (\d+)>", err)
            why = "unreachable" if "unreachable" in err else "bounds" if "out of bounds" in err else "other"
            places.append((i, s, why, fn.group(1) if fn else "-1", err[-80:]))
            return (i, s, "trap")
        return (i, s, "error:" + err[-200:])

    with concurrent.futures.ThreadPoolExecutor(max_workers=jobs) as ex:
        res = list(ex.map(one, work))
    with open(answers, "w", encoding="utf-8") as f:
        for i, s, a in res:
            f.write(f"{i}\t{s}\t{a}\n")
    if os.environ.get("TRAP_PLACES"):
        with open(os.environ["TRAP_PLACES"], "w", encoding="utf-8") as f:
            for row in places:
                f.write("\t".join(str(v) for v in row) + "\n")
    c = collections.Counter("number" if a.isdigit() else a.split(":")[0] for _, _, a in res)
    print(f"{len(res)} run(s): " + ", ".join(f"{k} {n}" for k, n in sorted(c.items())))


HEAD = ("From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardWasmRef GuardWasmRefDiff.\n"
        "From Stdlib Require Import ZArith List.\nImport ListNotations.\nOpen Scope Z_scope.\n\n")


def locs_of(state):
    return "; ".join(f"({p.split('>')[0]}, {p.split('>')[1]})" for p in state.split(",")) if state != "-" else ""


def sigs_of(text):
    return "; ".join("({}, {}, {})".format(*p.split(":")) for p in text.split())


def goals(out, answers, gdir, per, fuel, known=None):
    tests = D.read_tests(out)
    image = open(f"{out}/image.txt", encoding="utf-8").read().split()
    calls = {}
    for line in open(f"{out}/calls.tsv", encoding="utf-8"):
        i, _, text = line.rstrip("\n").partition("\t")
        calls[i] = text
    os.makedirs(gdir, exist_ok=True)
    # `known`: another engine's answers, already put to the kernel. A state this engine answers
    # with the same number is the same statement, and is not written again.
    before = {}
    if known:
        for line in open(known, encoding="utf-8"):
            i, s, a = line.rstrip("\n").split("\t", 2)
            before[(i, int(s))] = a
    got, again = [], 0
    for line in open(answers, encoding="utf-8"):
        i, s, a = line.rstrip("\n").split("\t", 2)
        if a.isdigit():
            if before.get((i, int(s))) == a:
                again += 1
            else:
                got.append((i, int(s), int(a)))
    if known:
        print(f"{again} state(s) with the number the other engine returned (the statements already asked); "
              f"{len(got)} with a number of this engine's own")
    top = HEAD + "Definition img : list Z :=\n  [" + "; ".join(image) + "].\n\n" + f"Definition fuel : nat := Z.to_nat {fuel}.\n\n"

    def case(c, body, s, a):
        return f"({body}, [{sigs_of(calls[c[0]])}], ({c[5]}, {c[7]}), [{locs_of(c[10 + s])}], {a})"

    index, nfile = [], 0
    for at in range(0, len(got), per):
        name = f"X_{nfile:05d}"
        nfile += 1
        part = got[at:at + per]
        with open(f"{gdir}/{name}.v", "w", encoding="utf-8") as f:
            f.write(top)
            for i in sorted({i for i, _, _ in part}, key=int):
                f.write(f"Definition b{i} : list Z := [{'; '.join(tests[i][9].split())}].\n")
            f.write("\nDefinition cases : list tcase := [\n"
                    + ";\n".join("  " + case(tests[i], f"b{i}", s, a) for i, s, a in part) + "\n].\n\n")
            # `REF agree` is printed only after the kernel's tactic proved the equation, and the
            # `Qed` checks that proof again. Otherwise: what the run leaves, state by state.
            f.write("Goal True.\n"
                    "  tryif (assert (ref_all fuel img cases = engine_all cases) by (vm_compute; reflexivity))\n"
                    "  then idtac \"REF\" \"agree\"\n"
                    "  else (let d := eval vm_compute in (ref_all fuel img cases) in\n"
                    "        let w := eval vm_compute in (ref_whys fuel img cases) in\n"
                    "        idtac \"REFVALS\" d; idtac \"REFWHYS\" w).\n"
                    "  exact I.\nQed.\n")
        for pos, (i, s, a) in enumerate(part):
            index.append((name, str(pos), i, str(s), str(a)))
    with open(f"{gdir}/index.tsv", "w", encoding="utf-8") as f:
        for r in index:
            f.write("\t".join(r) + "\n")
    by_test = collections.defaultdict(list)
    for i, s, a in got:
        by_test[i].append((s, a))
    # The control: each wrong body with the states of the body as it is and the engine's numbers
    # for them, a file of WRONG_PER bodies at a time. A wrong body often does not end, so the
    # control has a fuel of its own (CONTROL_FUEL, 1500) and the kernel compares only the states
    # the body as it is ends in within it (`noticed_how`). At most MAX_WRONG bodies (3000),
    # evenly spaced through the tests.
    wrong = []
    for line in open(f"{out}/wrong.tsv", encoding="utf-8"):
        i, what, at, need, wbytes = line.rstrip("\n").split("\t")
        if i in by_test:
            wrong.append((i, f"test {i}: {what}", f"[{'; '.join(wbytes.split())}], ({at}, {need})",
                          [case(tests[i], f"b{i}", s, a) for s, a in by_test[i]]))
    cap, cut = int(os.environ.get("MAX_WRONG", "3000")), len(wrong)
    if cap and cut > cap:
        wrong = [wrong[j * cut // cap] for j in range(cap)]
    cfuel = int(os.environ.get("CONTROL_FUEL", "1500"))
    cfile = 0
    with open(f"{gdir}/wrong.tsv", "w", encoding="utf-8") as idx:
        for at in range(0, len(wrong), WRONG_PER):
            name = f"C_{cfile:05d}"
            cfile += 1
            part = wrong[at:at + WRONG_PER]
            with open(f"{gdir}/{name}.v", "w", encoding="utf-8") as f:
                f.write(HEAD + "Definition img : list Z :=\n  [" + "; ".join(image) + "].\n\n"
                        + f"Definition fuel : nat := Z.to_nat {cfuel}.\n\n")
                for i in sorted({i for i, *_ in part}, key=int):
                    f.write(f"Definition b{i} : list Z := [{'; '.join(tests[i][9].split())}].\n")
                f.write("\nDefinition wrong : list (list Z * (Z * Z) * list tcase) := [\n"
                        + ";\n".join(f"  ({wb},\n   [" + ";\n    ".join(cs) + "])" for _, _, wb, cs in part) + "\n].\n\n")
                f.write("Eval vm_compute in (noticed_how fuel img wrong).\n")
            for pos, (_, what, _, cs) in enumerate(part):
                idx.write(f"{name}\t{pos}\t{what}\t{len(cs)}\n")
    print(f"{len(got)} number(s) the engine returned, written as {nfile} file(s) of statements; "
          f"the control: {len(wrong)} body(ies) made wrong on purpose (of {cut} cut), in {cfile} file(s), fuel {cfuel}")


WHY = {"0": "a number", "1": "fewer values than the function returns", "2": "a trap", "3": "out of fuel",
       "4": "not read as a tree"}
PRINTED = re.compile(r"(REFVALS|REFWHYS|=)\s*\[([^\]]*)\]")


def printed(path):
    """What the kernel printed in a log: `agree` (the equation was proved), and the first list
    under each of `REFVALS`, `REFWHYS` and `=` (an `Eval`)."""
    log = open(path, encoding="utf-8").read() if os.path.exists(path) else ""
    out = {}
    if re.search(r"^REF agree$", log, re.M):
        out["agree"] = ""
    for m in PRINTED.finditer(log):
        out.setdefault(m.group(1), m.group(2))
    return out


def verdict(out, gdir, engine):
    tests = D.read_tests(out)
    index = collections.defaultdict(list)
    for line in open(f"{gdir}/index.tsv", encoding="utf-8"):
        name, pos, i, s, want = line.rstrip("\n").split("\t")
        index[name].append((int(pos), i, int(s), int(want)))
    agree = collections.Counter()
    agreed_tests, asked_tests = set(), set()
    differ, novalue, late = [], collections.Counter(), 0
    shown = []
    for name, cases in sorted(index.items()):
        rc = open(f"{gdir}/{name}.rc", encoding="utf-8").read().split()[0] if os.path.exists(f"{gdir}/{name}.rc") else "?"
        got = printed(f"{gdir}/{name}.log")
        if rc != "0":
            late += len(cases)
            continue
        if "agree" in got:
            vals = [(str(wn), "") for _, _, _, wn in cases]          # the kernel proved the equation
            whys = ["0"] * len(cases)
        else:
            vals = re.findall(r"Some (\d+)|(None)", got.get("REFVALS", ""))
            whys = re.findall(r"\d+", got.get("REFWHYS", ""))
            if len(vals) != len(cases) or len(whys) != len(cases):
                print(f"!! {name}: compiled, neither agreeing nor with one line a state (the script's reading of the log is wrong)")
                late += len(cases)
                continue
        for (pos, i, s, want), (some, none), wy in zip(cases, vals, whys):
            c = tests[i]
            asked_tests.add(i)
            if some != "" and int(some) == want:
                agree[c[2]] += 1
                agreed_tests.add(i)
            elif some != "":
                differ.append((c, s, want, int(some)))
            else:
                novalue[WHY.get(wy, "no reason printed")] += 1
                if len(shown) < 20:
                    shown.append((c, s, want, WHY.get(wy, "?")))
    n = sum(len(v) for v in index.values())
    print(f"== the reference run against {engine}: {n} state(s) with a number from the engine, of {len(asked_tests)} "
          f"body(ies) (of {len(tests)} taken)")
    print(f"   the kernel's run leaves the same number: {sum(agree.values())} ("
          + "; ".join(f"{k} {v}" for k, v in sorted(agree.items())) + ")")
    print(f"   a different number: {len(differ)}")
    print(f"   no number from the kernel's run: {sum(novalue.values())}"
          + (" (" + "; ".join(f"{k} {v}" for k, v in novalue.most_common()) + ")" if novalue else ""))
    print(f"   no answer from the kernel in time: {late}")
    for c, s, want, got in differ[:40]:
        print(f"   DIFFERENT test {c[0]} ({c[2]}; first in {c[3]} function {c[4]}), state {c[10 + s]}: "
              f"the engine {want}, the run {got}; bytes {c[9][:400]}")
    for c, s, want, wy in shown:
        print(f"   NO NUMBER test {c[0]} ({c[2]}; first in {c[3]} function {c[4]}), state {c[10 + s]}: "
              f"the engine {want}, the run: {wy}")
    # The control, in a fuel of its own, over the states the body as it is ends in within it.
    # 1: some state leaves a different number; 2: none does, but some leaves none; 0: every
    # state leaves the engine's number although one comes to the wrong instruction (twice, for a
    # loop); 4: the same, and no state comes to it; 3: no state to compare.
    files = collections.OrderedDict()
    for line in open(f"{gdir}/wrong.tsv", encoding="utf-8"):
        name, pos, what, _n = line.rstrip("\n").split("\t")
        files.setdefault(name, []).append(what)
    how = collections.Counter()
    kinds = collections.defaultdict(collections.Counter)
    missed = []
    labels = ("a different number", "no number", "not noticed though come to", "not come to by any state",
              "nothing to compare in the control's fuel", "no answer in time")
    # With a pool (`select`): the wrong bodies the ENGINE itself tells from the body as it is by
    # a number, from a state that was kept. What the control can be held to is those: a wrong
    # body no kept state shows in the engine cannot show in the kernel's run of the same states.
    shown_by_engine = None
    if os.path.exists(f"{out}/chosen.tsv") and os.path.exists(f"{out}/../pool/w/of.tsv"):
        key_of = {}
        for line in open(f"{out}/../pool/w/of.tsv", encoding="utf-8"):
            j, nid, _at, what = line.rstrip("\n").split("\t", 3)
            key_of[j] = f"test {nid}: {what}"
        shown_by_engine = set()
        for line in open(f"{out}/chosen.tsv", encoding="utf-8"):
            js = line.rstrip("\n").split("\t")[3]
            if js != "-":
                shown_by_engine |= {key_of[j] for j in js.split() if j in key_of}
    engine_kinds = collections.defaultdict(collections.Counter)
    for name, whats in files.items():
        codes = re.findall(r"\d+", printed(f"{gdir}/{name}.log").get("=", ""))
        if len(codes) != len(whats):
            codes = ["?"] * len(whats)
        for what, code in zip(whats, codes):
            label = {"1": labels[0], "2": labels[1], "0": labels[2], "4": labels[3], "3": labels[4]}.get(code, labels[5])
            how[label] += 1
            kind = ("br_if" if "of the br_if" in what else "loop" if ": the loop" in what
                    else "br_table" if "of the br_table" in what else "br" if "of the br at" in what else "if")
            kinds[kind][label] += 1
            if shown_by_engine is not None and what in shown_by_engine:
                engine_kinds[kind][label] += 1
            if code == "0":
                missed.append(what)
    total = sum(how.values())
    tried = how[labels[0]] + how[labels[1]] + how[labels[2]]
    print(f"   the control: {total} body(ies) made wrong on purpose, each put to the kernel with the engine's "
          f"numbers for the body as it is: " + "; ".join(f"{k} {how[k]}" for k in labels))
    for kind in ("br_if", "loop", "if", "br", "br_table"):
        print(f"     a wrong {kind}: " + "; ".join(f"{k} {kinds[kind][k]}" for k in labels))
    if shown_by_engine is not None:
        ne = sum(sum(c.values()) for c in engine_kinds.values())
        nd = sum(c[labels[0]] for c in engine_kinds.values())
        print(f"   of the wrong bodies put to the kernel, the ENGINE tells {ne} from the body as it is by a number, from a "
              f"state that was kept; the kernel's run leaves a different number for {nd} of those"
              + (f" ({100.0 * nd / ne:.1f}%)" if ne else ""))
        for kind in ("br_if", "loop", "if", "br", "br_table"):
            c = engine_kinds[kind]
            print(f"     a wrong {kind} the engine tells apart: {sum(c.values())}: " + "; ".join(f"{k} {c[k]}" for k in labels))
    for nm in missed[:30]:
        print(f"   NOT NOTICED {nm}")
    print(f"VERDICT {engine}: {sum(agree.values())} of {n} agree, {len(differ)} differ, {sum(novalue.values())} no number, "
          f"{late} out of time; bodies with every compared state the same {len(agreed_tests - {c[0] for c, *_ in differ})} "
          f"of {len(asked_tests)}; the control: of {tried} wrong bodies a state comes to, "
          f"{how[labels[0]] + how[labels[1]]} are noticed ({how[labels[0]]} by a different number), "
          f"{how[labels[2]]} are not; {how[labels[3]]} more no state comes to")


if __name__ == "__main__":
    cmd = sys.argv[1]
    if cmd == "engines":
        D.engines(sys.argv[2], sys.argv[3])
    elif cmd == "gen":
        gen(sys.argv[2], int(sys.argv[3]), int(sys.argv[4]), int(sys.argv[5]), sys.argv[6], sys.argv[7],
            len(sys.argv) > 8 and sys.argv[8] == "wrong")
    elif cmd == "select":
        rest = sys.argv[8:]
        select(sys.argv[2], sys.argv[3], int(sys.argv[4]), sys.argv[5], sys.argv[6], sys.argv[7],
               [(rest[k], rest[k + 1]) for k in range(0, len(rest) - 1, 2)])
    elif cmd == "wasmtime":
        wasmtime(sys.argv[2], sys.argv[3], int(sys.argv[4]), sys.argv[5], sys.argv[6] if len(sys.argv) > 6 else None)
    elif cmd == "goals":
        goals(sys.argv[2], sys.argv[3], sys.argv[4], int(sys.argv[5]), int(sys.argv[6]),
              sys.argv[7] if len(sys.argv) > 7 else None)
    elif cmd == "verdict":
        verdict(sys.argv[2], sys.argv[3], sys.argv[4])
    else:
        sys.exit(__doc__)
