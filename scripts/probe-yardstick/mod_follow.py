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

  mod_follow.py gen <tools dir> <out dir> <max tests> <label>=<module.wasm> ...
      writes <out>/t/w<id>.wasm, <out>/tests.tsv, <out>/image-<id>.txt, <out>/cases-<id>.txt and
      <out>/meta-<id>.txt, and the control <out>/x/t/w<id>.wasm with <out>/x/tests.tsv (the layout
      scripts/probe-path-rule/diff_ref_node.js runs).
  mod_follow.py goals <tools dir> <out dir> <answers.tsv> <the control's answers.tsv> <goals dir>
      writes <goals dir>/MF_<id>.v, one a test.
  mod_follow.py verdict <tools dir> <out dir> <goals dir> <engine name>
      reads each .rc / .log and prints the totals; exit 1 on a disagreement.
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


def build(R, D, parts, ng, image, cases, swap=None):
    """The module: every function of `parts` at its own index, one exported function a case."""
    I32, I64 = R.I32, R.I64
    types = []

    def tix(ps, rs):
        key = (tuple(ps), tuple(rs))
        if key not in types:
            types.append(key)
        return types.index(key)

    t_void, t_wrap = tix([], []), tix([], [I64])
    nfun = max(parts) + 1
    ftypes, codes = [], []
    for x in range(nfun):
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

    for steps in cases:
        nres = sum(1 for s in steps if s[0] == "call" and s[3])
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
            else:
                _c, g, v = s
                code += arg(v, I32) + b"\x24" + D.uleb(g)
        for i in range(nres):
            code += b"\x20" + D.uleb(3 + i) + b"\xAD" + fold
        for g in range(ng):
            code += b"\x23" + D.uleb(g) + b"\xAD" + fold
        # every byte of the page, folded apart in 63 bits (GuardWasmRefDiff.v's `foldm`), and that folded in last
        code += b"\x03\x40" + b"\x20\x02" + b"\x42" + D.sleb(R.P) + b"\x7E" + b"\x20\x01" + b"\x31\x00\x00" + b"\x7C"
        code += b"\x42" + D.sleb((1 << 63) - 1) + b"\x83" + b"\x21\x02"
        code += b"\x20\x01" + R.i32c(1) + b"\x6A" + b"\x22\x01" + R.i32c(R.CK) + b"\x49" + b"\x0D\x00" + b"\x0B"
        code += b"\x20\x02" + fold + b"\x20\x00" + b"\x0B"
        ftypes.append(t_wrap)
        codes.append(R.decl([I64, I32, I64] + [I32] * nres) + code)
    mod = b"\x00asm\x01\x00\x00\x00"
    mod += D.section(1, D.vec([b"\x60" + D.vec([bytes([t]) for t in ps]) + D.vec([bytes([t]) for t in rs])
                               for ps, rs in types]))
    mod += D.section(3, D.vec([D.uleb(t) for t in ftypes]))
    mod += D.section(5, D.vec([b"\x01\x01\x01"]))
    mod += D.section(6, D.vec([bytes([I32, 1]) + D.const(I32, BASE) + b"\x0B" for _ in range(ng)]))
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


def coq_steps(steps):
    out = []
    for s in steps:
        if s[0] == "call":
            args = "; ".join(f"AConst {v}" if kind == "c" else f"ARes {v}" for kind, v in s[2])
            out.append(f"SCall {s[1]} [{args}] {1 if s[3] else 0}")
        elif s[0] == "store":
            a, v = (f"AConst {x[1]}" if x[0] == "c" else f"ARes {x[1]}" for x in (s[1], s[3]))
            out.append(f"SStore ({a}) {s[2]} ({v})")
        else:
            v = f"AConst {s[2][1]}" if s[2][0] == "c" else f"ARes {s[2][1]}"
            out.append(f"SGlo {s[1]} ({v})")
    return "[" + "; ".join(out) + "]"


def gen(out, cap, specs):
    sys.argv = [sys.argv[0], TOOLS]          # part_goals.py reads its tools dir from there
    import part_goals as G
    import diff_ref as R
    W, D = G.W, R.D
    I32, I64 = R.I32, R.I64
    seen = collections.OrderedDict()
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
        key = tuple(sorted((f, p[3]) for f, p in parts.items())) + tuple(sorted(fs.items()))
        if key not in seen:
            seen[key] = [0, label, parts, fs, ng, gl, rots]
        seen[key][0] += 1
    keys = list(seen)
    keys.sort(key=lambda k: (-len(seen[k][3]), sum(len(b) for _f, b in k if isinstance(b, bytes)), seen[k][1]))
    if cap and len(keys) > cap:
        step = (len(keys) - 1) / (cap - 1) if cap > 1 else 0
        keys = [keys[round(i * step)] for i in range(cap)]
    for d in (f"{out}/t", f"{out}/x/t"):
        os.makedirs(d, exist_ok=True)
    rows, ncases = [], 0
    for nid, key in enumerate(keys):
        occ, label, parts, fs, ng, gl, rots = seen[key]
        image = an_image(1000 + nid)
        cases, names = the_cases(random.Random(7000 + nid), fs, gl)
        ncases += len(cases)
        swap = {rots[0]: rots[1], rots[1]: rots[0]} if len(rots) == 2 and rots[0] in parts and rots[1] in parts else {}
        wasm = build(R, D, parts, ng, image, cases)
        with open(f"{out}/t/w{nid}.wasm", "wb") as o:
            o.write(wasm)
        with open(f"{out}/x/t/w{nid}.wasm", "wb") as o:
            o.write(build(R, D, parts, ng, image, cases, swap))
        with open(f"{out}/image-{nid}.txt", "w", encoding="utf-8") as o:
            o.write(" ".join(str(b) for b in image) + "\n")
        with open(f"{out}/cases-{nid}.txt", "w", encoding="utf-8") as o:
            o.write("".join(f"{n}\t{coq_steps(c)}\n" for n, c in zip(names, cases)))
        with open(f"{out}/meta-{nid}.txt", "w", encoding="utf-8") as o:
            o.write(f"{ng}\n{' '.join(str(f) for f in sorted(parts))}\n"
                    f"{' '.join(f'{k}={f}' for k, f in sorted(fs.items()))}\n{1 if swap else 0}\n")
        rows.append([str(nid), "mod", label, str(fs.get("mset", "-")), str(fs.get("alloc", "-")), str(len(parts)),
                     "1", str(occ), str(len(wasm)), " ".join(sorted(fs))] + [n for n in names])
    for d in (out, f"{out}/x"):
        with open(f"{d}/tests.tsv", "w", encoding="utf-8") as o:
            o.write("".join("\t".join(r) + "\n" for r in rows))
    print(f"modules read: {read}; with a routine the tool's reader guesses: {with_any}; left out: "
          + ("; ".join(f"{k} {v}" for k, v in sorted(left.items())) or "none")
          + f"; distinct (the bytes of every function reached, and which are the routines): {len(seen)}; tests written: "
          f"{len(rows)}, {ncases} case(s) in all")
    for r in rows:
        print(f"   test {r[0]}: {r[2]} (routines: {r[9]}; {r[5]} function(s) reached, each its own bytes; the module "
              f"{r[8]} byte(s)); those bytes ship in {r[7]} module(s) of those read; {len(r) - 10} case(s)")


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
    with open(f"{gdir}/index.tsv", "w", encoding="utf-8") as idx:
        for line in open(f"{out}/tests.tsv", encoding="utf-8"):
            t = line.rstrip("\n").split("\t")
            nid, label = t[0], t[2]
            ng, fs, _kinds, swapped = open(f"{out}/meta-{nid}.txt", encoding="utf-8").read().split("\n")[:4]
            img = open(f"{out}/image-{nid}.txt", encoding="utf-8").read().split()
            wasm = open(f"{out}/t/w{nid}.wasm", "rb").read()
            cases = [c.rstrip("\n").split("\t")[1] for c in open(f"{out}/cases-{nid}.txt", encoding="utf-8")]
            eng, swp, left = [], [], collections.Counter()
            for i in range(len(cases)):
                a = ans.get((nid, i), "error:no answer")
                x = xans.get((nid, i), "error:no answer")
                if a.isdigit():
                    eng.append(f"Some {a}")
                elif a == "trap":
                    eng.append("None")
                    left["trap"] += 1
                else:
                    eng.append("Some (-1)")          # no number the fold gives: the statement does not compile
                    left["error"] += 1
                swp.append(f"Some {x}" if x.isdigit() else "None")
            idx.write(f"MF_{nid}\t{label}\t{t[9]}\t{len(cases)}\t{left['trap']}\t{left['error']}\t{swapped}\n")

            def lst(name, items):
                return f"Definition {name} : list Z := [{'; '.join(items)}].\n"
            glos = "; ".join(f"({g}, {BASE})" for g in range(int(ng)))
            call = f"{DEPTH} (Z.to_nat {FUEL})"
            with open(f"{gdir}/MF_{nid}.v", "w", encoding="utf-8") as o:
                o.write("From Stdlib Require Import ZArith List Bool.\n"
                        "From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardWasmRef GuardWasmRefDiff "
                        "GuardPartModDiff.\nImport ListNotations.\nOpen Scope Z_scope.\n")
                o.write(lst("WASM", [str(b) for b in wasm]))
                o.write(lst("IMG", img))
                o.write(lst("FS", fs.split()))
                o.write(f"Definition GLOS : list (Z * Z) := [{glos}].\n" if glos
                        else "Definition GLOS : list (Z * Z) := [].\n")
                o.write("Definition CASES : list (list sstep) :=\n  [" + ";\n   ".join(cases) + "].\n")
                o.write("Definition ENGINE : list (option Z) := [" + "; ".join(eng) + "].\n")
                o.write("Definition SWAPPED : list (option Z) := [" + "; ".join(swp) + "].\n")
                o.write(f"Definition GOT : list (option Z) := Eval vm_compute in (mod_all {call} {ng} WASM IMG GLOS CASES).\n")
                o.write(f"Definition WHYS : list Z := Eval vm_compute in (mod_whys {call} WASM IMG GLOS CASES).\n")
                o.write("Eval vm_compute in (3201, mod_reads WASM IMG GLOS FS).\n")
                o.write("Eval vm_compute in (3202, differ_t GOT ENGINE).\n")
                o.write("Eval vm_compute in (3203, [count_why 0 WHYS; count_why 1 WHYS; count_why 2 WHYS; "
                        "count_why 3 WHYS]).\n")
                o.write("Eval vm_compute in (3204, differ_t GOT SWAPPED).\n")
                o.write("Eval vm_compute in (3205, WHYS).\n")
                # The statement names the computation itself, not the list printed above: closing it, the
                # kernel reads the module's bytes and computes `mfun` through every case again.
                o.write("Example the_module_ends_as_the_engines : "
                        f"mod_reads WASM IMG GLOS FS && same_t (mod_all {call} {ng} WASM IMG GLOS CASES) ENGINE = true.\n"
                        "Proof. vm_cast_no_check (@eq_refl bool true). Qed.\n")
    print(f"statements written: {sum(1 for _ in open(f'{gdir}/index.tsv', encoding='utf-8'))}")


def verdict(out, gdir, engine):
    tot = collections.Counter()
    bad = 0
    for line in open(f"{gdir}/index.tsv", encoding="utf-8"):
        goal, label, kinds, n, traps, errors, swapped = line.rstrip("\n").split("\t")
        tot["tests"] += 1
        tot["cases"] += int(n)
        tot["trap"] += int(traps)
        tot["error"] += int(errors)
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
        w = [int(v) for v in whys.group(1).split(";")] if whys else []
        ok = (rc == "0" and reads and reads.group(1) == "true" and dif and dif.group(1) == "0" and int(n) > 0
              and int(errors) == 0)
        print(f"   {goal}: {label} (routines: {kinds}): "
              + ("the statement compiles" if rc == "0" else f"THE STATEMENT DOES NOT COMPILE (exit {rc})")
              + f"; the kernel reads the engine's module (every function reached a tree, the globals, the image): "
              f"{reads.group(1) if reads else '?'}; cases {n}, differing from the engine {dif.group(1) if dif else '?'}; "
              f"how `mfun` ends them (a state, a trap, out of fuel, no answer): {w}; the engine trapped in {traps}, "
              f"did not answer {errors}; with the rotations exchanged the engine's number is another in "
              f"{swp.group(1) if swp else '?'}")
        if ok:
            tot["agree"] += 1
            for i, v in enumerate(w):
                tot[("why", i)] += v
            tot["swap"] += int(swp.group(1)) if swp and int(swapped) else 0
            tot["swapped"] += int(swapped)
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
    print(f"   how `mfun` ends the cases of the tests in agreement: in a state {tot[('why', 0)]}; in a trap "
          f"{tot[('why', 1)]}; out of fuel {tot[('why', 2)]}; with no answer {tot[('why', 3)]}")
    print(f"   the control (the two rotations exchanged in the engine's module, {tot['swapped']} test(s) with both): "
          f"the engine's number is another in {tot['swap']} case(s) -- those in which a rotation ran and the two "
          f"leave different memories")
    if bad or tot["tests"] == 0 or tot["cases"] == 0:
        print(f"   NOT IN AGREEMENT: {bad} test(s) -- the kernel does not read the engine's module as the script wrote "
              f"it: {tot['not read']}; the engine did not answer a case: {tot['the engine did not answer']}; a number "
              f"is not the engine's, or a trap is on one side only: {tot['a number differs']}; the statement has no "
              f"answer: {tot['no answer']}")
        return 1
    return 0


if __name__ == "__main__":
    if CMD == "gen":
        gen(ARGS[0], int(ARGS[1]), ARGS[2:])
    elif CMD == "goals":
        goals(ARGS[0], ARGS[1], ARGS[2], ARGS[3])
    elif CMD == "verdict":
        sys.exit(verdict(ARGS[0], ARGS[1], ARGS[2]))
    else:
        sys.exit(__doc__)
