#!/usr/bin/env python3
"""Cross-check the kernel's READING of straight-line code against a real engine.

GuardPath.v gives an instruction a meaning (`usem`, `bsem`, a load reads memory, `select` picks
by its third operand, a local holds what was last set). That table is trusted: no theorem ties
it to WebAssembly. This script makes it something an engine can contradict. A TEST is a run of
straight-line code that ends where the kernel uses a value: the address of a load or a store,
or the condition of an `if` / `br_if` (a test on the path). For each test and each of several
states it writes

  - a small module with one function per state (`s0`, `s1`, ...): the locals the code reads set
    to that state's values, the code's own bytes, and `return` of the value at that point (the
    address operand; the condition); the memory is 4 GiB whose first 4096 bytes are random and
    whose every other byte is zero, so that a load at any address reads something known;
  - the statement that the kernel's reading of the same bytes in the same state comes to what
    the engine returned (proofs/GuardPathDiff.v, `diff_addr`). A condition is put to the kernel
    as the address of an `i32.load` appended after it.

Two populations:
  table   one test per entry of the kernel's own meaning table (every operator `uop_of` and
          `bop_of` name, every integer load, `select`, a local set and read back), 24 states
          each; a 64-bit result is observed twice, its low half and its high half;
  corpus  every DISTINCT run of such code that ends in an access or a test in the modules
          given (distinct by its bytes and the types of the locals it reads), 3 states each.

  diff_windows.py gen <out dir> <seed> <max corpus tests, 0 for all> <list.tsv> <modules dir>
      <list.tsv>: program, name; the modules are <modules dir>/<name>.wasm.
      writes <out>/t/w<id>.wasm, <out>/tests.tsv (id, population, kind, first module, function,
      instruction, occurrences, offset, the instructions' opcodes, the bytes put to the kernel,
      then one state a column as `local>value,...`) and <out>/image.txt.
  diff_windows.py wasmtime <out dir> <wasmtime> <jobs> <answers.tsv>
      runs every function with `wasmtime run --invoke`; one line a state: id, state, and the
      number returned, `trap`, or `error:<text>`.
  diff_windows.py goals <out dir> <answers.tsv> <goals dir> <per file>
      writes <goals dir>/X_<n>.v and <goals dir>/index.tsv (file, position, id, state, engine).
  diff_windows.py verdict <out dir> <goals dir> <engine name>
      reads each X_<n>.rc / .log and prints the totals and every disagreement.
  diff_windows.py engines <answers.tsv> <answers.tsv>
      the two engines against each other, state by state.

The control (written by `goals`, read by `verdict`): every table entry is also put to the kernel
as a WRONG reading of the same code (an operator read as its neighbour of the same type, operands
the other way round, an offset one too large), with the engine's answers for the code as it is.
The test is worth what it notices: each wrong reading must come out different in some state.

A run that traps in the engine (an address at the very top of the memory, a division by zero)
has no value to compare and is counted apart.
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

UN = {69, 80, 167, 172, 173}
BIN = set(range(70, 80)) | set(range(81, 91)) | {106, 107, 108, 110, 113, 114, 116, 118, 124, 125, 126, 127, 128}
LOADS = {0x28, 0x29, 0x2C, 0x2D, 0x2E, 0x2F, 0x30, 0x31, 0x32, 0x33, 0x34, 0x35}      # integer loads
I32, I64 = 0x7F, 0x7E
IMAGE = 4096
LONGEST = 48
NAMES = {
    69: "i32.eqz", 80: "i64.eqz", 167: "i32.wrap_i64", 172: "i64.extend_i32_s", 173: "i64.extend_i32_u",
    70: "i32.eq", 71: "i32.ne", 72: "i32.lt_s", 73: "i32.lt_u", 74: "i32.gt_s", 75: "i32.gt_u",
    76: "i32.le_s", 77: "i32.le_u", 78: "i32.ge_s", 79: "i32.ge_u",
    81: "i64.eq", 82: "i64.ne", 83: "i64.lt_s", 84: "i64.lt_u", 85: "i64.gt_s", 86: "i64.gt_u",
    87: "i64.le_s", 88: "i64.le_u", 89: "i64.ge_s", 90: "i64.ge_u",
    106: "i32.add", 107: "i32.sub", 108: "i32.mul", 110: "i32.div_u", 113: "i32.and", 114: "i32.or",
    116: "i32.shl", 118: "i32.shr_u", 124: "i64.add", 125: "i64.sub", 126: "i64.mul", 127: "i64.div_s",
    128: "i64.div_u",
    0x28: "i32.load", 0x29: "i64.load", 0x2C: "i32.load8_s", 0x2D: "i32.load8_u", 0x2E: "i32.load16_s",
    0x2F: "i32.load16_u", 0x30: "i64.load8_s", 0x31: "i64.load8_u", 0x32: "i64.load16_s",
    0x33: "i64.load16_u", 0x34: "i64.load32_s", 0x35: "i64.load32_u",
    0x20: "local.get", 0x21: "local.set", 0x22: "local.tee", 0x41: "i32.const", 0x42: "i64.const",
    0x1A: "drop", 0x1B: "select",
}


def uleb(n):
    out = bytearray()
    while True:
        b = n & 0x7F
        n >>= 7
        if n:
            out.append(b | 0x80)
        else:
            out.append(b)
            return bytes(out)


def sleb(n):
    out = bytearray()
    while True:
        b = n & 0x7F
        n >>= 7
        if (n == 0 and not b & 0x40) or (n == -1 and b & 0x40):
            out.append(b)
            return bytes(out)
        out.append(b | 0x80)


def vec(items):
    return uleb(len(items)) + b"".join(items)


def section(sid, body):
    return bytes([sid]) + uleb(len(body)) + body


def const(t, v):
    """`t.const v` for the unsigned value v."""
    if t == I32:
        return b"\x41" + sleb(v - (1 << 32) if v >= 1 << 31 else v)
    return b"\x42" + sleb(v - (1 << 64) if v >= 1 << 63 else v)


def local_types(m, k):
    """The value type of every local of defined function k: its parameters, then what it declares."""
    b = m.bytes
    types = list(m.types[m.ftype[k + m.nimp]][0])
    i = 8
    while i < len(b):
        sid = b[i]
        size, p = W.uleb(b, i + 1)
        if sid == 10:
            n, q = W.uleb(b, p)
            for j in range(n):
                sz, q = W.uleb(b, q)
                if j == k:
                    nl, r = W.uleb(b, q)
                    for _ in range(nl):
                        c, r = W.uleb(b, r)
                        types += [b[r]] * c
                        r += 1
                    return types
                q += sz
        i = p + size
    return types


def straight(ins, j, need):
    """The longest run of instructions before j, of at most LONGEST, that the kernel reads by a
    table entry of its own and that, started on an empty stack, never takes more than it has and
    leaves at least `need` values. Returns the first instruction, or None."""
    best, k = None, j - 1
    effs = []
    while k >= 0 and j - k <= LONGEST:
        op = ins[k].op
        if op in (0x20, 0x41, 0x42):
            effs.append((1, 0))
        elif op in (0x21, 0x1A):
            effs.append((-1, 1))
        elif op == 0x22:
            effs.append((0, 1))
        elif op == 0x1B:
            effs.append((-2, 3))
        elif op in LOADS or op in UN:
            effs.append((0, 1))
        elif op in BIN:
            effs.append((-1, 2))
        else:
            break
        depth, ok = 0, True
        for eff, nd in reversed(effs):
            if depth < nd:
                ok = False
                break
            depth += eff
        if ok and depth >= need:
            best = k
        k -= 1
    return best


def reads(ins, a, j):
    """The locals the run a..j-1 reads before it writes them."""
    written, out = set(), []
    for x in ins[a:j]:
        if x.op == 0x20 and x.imm not in written and x.imm not in out:
            out.append(x.imm)
        elif x.op in (0x21, 0x22):
            written.add(x.imm)
    return out


def pick(rng, t):
    top = 1 << (32 if t == I32 else 64)
    r = rng.random()
    if r < 0.4:
        return rng.randrange(IMAGE)
    if r < 0.7:
        return rng.choice([0, 1, 2, 3, 4, 7, 8, 12, 16, 31, 32, 33, 63, 64, 255, 256, 65535, 65536,
                           IMAGE - 9, IMAGE - 5, IMAGE - 3, IMAGE - 2, IMAGE - 1, IMAGE,
                           (1 << 31) - 1, 1 << 31, (1 << 31) + 1, (1 << 32) - 1,
                           top - 1, top - 2, top >> 1, (top >> 1) - 1, (top >> 1) + 1]) % top
    return rng.randrange(top)


def module(types, code, tail, states, image):
    """One function per state: the locals set, `code`, `tail`."""
    run = []
    for t in types:
        if run and run[-1][1] == t:
            run[-1][0] += 1
        else:
            run.append([1, t])
    decl = vec([uleb(c) + bytes([t]) for c, t in run])
    funcs = []
    for st in states:
        pre = b"".join(const(types[x], v) + b"\x21" + uleb(x) for x, v in st)
        body = decl + pre + code + tail
        funcs.append(uleb(len(body)) + body)
    mod = b"\x00asm\x01\x00\x00\x00"
    mod += section(1, vec([b"\x60\x00\x01\x7f"]))
    mod += section(3, vec([b"\x00"] * len(funcs)))
    mod += section(5, vec([b"\x00" + uleb(65536)]))
    mod += section(7, vec([uleb(len(n)) + n + b"\x00" + uleb(i) for i, n in ((i, f"s{i}".encode()) for i in range(len(funcs)))]))
    mod += section(10, vec(funcs))
    mod += section(11, vec([b"\x00\x41\x00\x0b" + uleb(len(image)) + image]))
    return mod


# A WRONG reading of each table entry, for the control: the entry read as a neighbour of the same
# type (None: the instruction not read at all).
NEIGHBOUR = {
    69: None, 80: 167, 167: 80, 172: 173, 173: 172,
    70: 71, 71: 70, 72: 73, 73: 72, 74: 75, 75: 74, 76: 77, 77: 76, 78: 79, 79: 78,
    81: 82, 82: 81, 83: 84, 84: 83, 85: 86, 86: 85, 87: 88, 88: 87, 89: 90, 90: 89,
    106: 107, 107: 106, 108: 106, 110: 118, 113: 114, 114: 113, 116: 118, 118: 116,
    124: 125, 125: 124, 126: 124, 127: 128, 128: 127,
    0x28: 0x2F, 0x29: 0x35, 0x2C: 0x2D, 0x2D: 0x2C, 0x2E: 0x2F, 0x2F: 0x2E,
    0x30: 0x31, 0x31: 0x30, 0x32: 0x33, 0x33: 0x32, 0x34: 0x35, 0x35: 0x34,
}
ORDERED = {72, 73, 74, 75, 76, 77, 78, 79, 83, 84, 85, 86, 87, 88, 89, 90, 107, 110, 116, 118, 125, 127, 128}


def table_tests():
    """Every entry of the table: (what, types, code, tail, kernel bytes, offset, opcodes, wrong),
    where `wrong` lists (the name of a wrong reading, the bytes the kernel would be put) for the
    control."""
    out = []
    lo = b"\xa7"                                                # i32.wrap_i64
    hi = b"\x42" + sleb(1 << 32) + b"\x80\xa7"                  # i64.const 2^32 ; i64.div_u ; i32.wrap_i64
    obs = bytes([0x28, 2, 0])                                   # read as the address of an i32.load

    def add(what, types, code, ops, wide, wrong=()):
        for half, tailc in ((("low half", lo), ("high half", hi)) if wide else (("", b""),)):
            c = code + tailc
            out.append((f"{what} {half}".strip(), types, c, b"\x0f\x0b", c + obs, 0, ops,
                        [(w, wc + tailc + obs) for w, wc in wrong]))

    def neighbour(op, before, after):
        nb = NEIGHBOUR[op]
        if nb is None:
            return (f"{NAMES[op]} not read", before + after)
        return (f"{NAMES[op]} read as {NAMES[nb]}", before + bytes([nb]) + after)

    g0, g1, g2 = b"\x20\x00", b"\x20\x01", b"\x20\x02"
    for op in sorted(UN):
        src = I32 if op in (69, 172, 173) else I64
        add(NAMES[op], [src], g0 + bytes([op]), [op], op in (172, 173), [neighbour(op, g0, b"")])
    for op in sorted(BIN):
        src = I32 if op < 81 or 106 <= op <= 118 else I64
        wrong = [neighbour(op, g0 + g1, b"")]
        if op in ORDERED:
            wrong.append((f"{NAMES[op]} with its operands the other way round", g1 + g0 + bytes([op])))
        add(NAMES[op], [src, src], g0 + g1 + bytes([op]), [op], op >= 124, wrong)
    for op in sorted(LOADS):
        for off in (0, 1, 3, 200):
            memarg = bytes([0]) + uleb(off)
            add(f"{NAMES[op]} offset={off}", [I32], g0 + bytes([op]) + memarg, [op],
                op in (0x29, 0x30, 0x31, 0x32, 0x33, 0x34, 0x35),
                [neighbour(op, g0, memarg), (f"{NAMES[op]} offset={off} read with offset {off + 1}",
                                             g0 + bytes([op, 0]) + uleb(off + 1))])
    add("select of i32", [I32, I32, I32], g0 + g1 + g2 + b"\x1b", [0x1B], False,
        [("select with its first two operands the other way round", g1 + g0 + g2 + b"\x1b")])
    add("select of i64", [I64, I64, I32], g0 + g1 + g2 + b"\x1b", [0x1B], True,
        [("select of i64 with its first two operands the other way round", g1 + g0 + g2 + b"\x1b")])
    add("local.tee then local.get", [I32, I32], g0 + b"\x22\x01" + g1 + b"\x6a", [0x22, 0x20], False,
        [("local.tee read as leaving nothing in the local", g0 + g1 + b"\x6a")])
    add("local.set then local.get", [I32, I32, I32], g0 + b"\x21\x02" + g1 + g2 + b"\x6a", [0x21, 0x20], False,
        [("local.set read as leaving nothing in the local", g0 + b"\x1a" + g1 + g2 + b"\x6a")])
    add("drop", [I32, I32], g0 + g1 + b"\x1a", [0x1A], False,
        [("drop read as dropping the value under the top", g1 + g0 + b"\x1a")])
    add("i32.const of a negative number", [I32], g0 + b"\x41" + sleb(-5) + b"\x6a", [0x41], False,
        [("i32.const -5 read as 123 (its byte without the sign)", g0 + b"\x41" + sleb(123) + b"\x6a")])
    add("i64.const of a negative number", [I64], g0 + b"\x42" + sleb(-5) + b"\x7c", [0x42], True,
        [("i64.const -5 read as 123 (its byte without the sign)", g0 + b"\x42" + sleb(123) + b"\x7c")])
    return out


def gen(out, seed, cap, listing, mdir):
    rng = random.Random(seed)
    os.makedirs(f"{out}/t", exist_ok=True)
    image = bytes(rng.randrange(256) for _ in range(IMAGE))
    with open(f"{out}/image.txt", "w", encoding="utf-8") as f:
        f.write(" ".join(str(b) for b in image) + "\n")
    rows, nid = [], 0

    def emit(pop, kind, where, occ, off, ops, types, rd, code, tail, kbytes, nstates):
        nonlocal nid
        states = [[(x, pick(rng, types[x])) for x in rd] for _ in range(nstates)]
        with open(f"{out}/t/w{nid}.wasm", "wb") as f:
            f.write(module(types, code, tail, states, image))
        rows.append([str(nid), pop, kind, where[0], str(where[1]), str(where[2]), str(occ), str(off),
                     " ".join(str(o) for o in ops), " ".join(str(b) for b in kbytes)]
                    + [",".join(f"{x}>{v}" for x, v in st) or "-" for st in states])
        nid += 1

    for what, types, code, tail, kbytes, off, ops, _ in table_tests():
        emit("table", what, ("-", "-", "-"), 1, off, ops, types, list(range(len(types))), code, tail, kbytes, 24)
    ntable = nid

    seen = collections.OrderedDict()
    modules = 0
    for line in open(listing, encoding="utf-8"):
        name = line.rstrip("\n").split("\t")[1]
        path = f"{mdir}/{name}.wasm"
        if not os.path.exists(path):
            continue
        try:
            m = W.Module(path)
        except Exception:
            continue
        modules += 1
        for k in range(len(m.bodies)):
            try:
                ins = W.instructions(m, k)
            except W.Unread:
                continue
            types = None
            for j, x in enumerate(ins):
                if W.is_load(x.op):
                    kind, need = "load", 1
                elif W.is_store(x.op):
                    kind, need = "store", 2
                elif x.op in (0x04, 0x0D):
                    kind, need = "test", 1
                else:
                    continue
                a = straight(ins, j, need)
                if a is None or j - a < 2:
                    continue
                if types is None:
                    types = local_types(m, k)
                rd = reads(ins, a, j)
                if any(v >= len(types) or types[v] not in (I32, I64) for v in rd):
                    continue
                code = m.bytes[ins[a].at:ins[j].at]
                key = (kind, code, x.op if kind != "test" else 0, x.imm if kind != "test" else 0,
                       tuple(types[v] for v in rd))
                if key in seen:
                    seen[key][0] += 1
                    continue
                if kind == "test":
                    kbytes, off, tail = code + bytes([0x28, 2, 0]), 0, b"\x0f\x0b"
                else:
                    kbytes, off = m.bytes[ins[a].at:ins[j].end], x.imm
                    tail = (b"\x1a" if kind == "store" else b"") + b"\x0f\x0b"
                seen[key] = [1, kind, (name, k + m.nimp, j), off, [y.op for y in ins[a:j]], list(types), rd, code, tail, kbytes]
    keys = list(seen)
    if cap and len(keys) > cap:
        rng.shuffle(keys)
        keys = keys[:cap]
    for key in keys:
        occ, kind, where, off, ops, types, rd, code, tail, kbytes = seen[key]
        emit("corpus", kind, where, occ, off, ops, types, rd, code, tail, kbytes, 3)
    with open(f"{out}/tests.tsv", "w", encoding="utf-8") as f:
        for r in rows:
            f.write("\t".join(r) + "\n")
    total = sum(v[0] for v in seen.values())
    print(f"table: {ntable} test(s), 24 states each")
    print(f"corpus: {modules} module(s); {total} run(s) of straight-line code that end in an access or a test, "
          f"{len(seen)} distinct; {len(keys)} taken, 3 states each")
    kinds = collections.Counter(seen[k][1] for k in keys)
    print("  taken, by where the run ends: " + ", ".join(f"{k} {n}" for k, n in sorted(kinds.items())))


def read_tests(out):
    tests = {}
    for line in open(f"{out}/tests.tsv", encoding="utf-8"):
        c = line.rstrip("\n").split("\t")
        tests[c[0]] = c
    return tests


def wasmtime(out, exe, jobs, answers):
    tests = read_tests(out)
    work = [(i, s) for i, c in tests.items() for s in range(len(c) - 10)]

    def one(job):
        i, s = job
        try:
            r = subprocess.run([exe, "run", "--invoke", f"s{s}", f"{out}/t/w{i}.wasm"],
                               capture_output=True, text=True, timeout=120)
        except subprocess.TimeoutExpired:
            return (i, s, "error:out of time")
        got = r.stdout.strip()
        if r.returncode == 0 and re.fullmatch(r"-?\d+", got):
            return (i, s, str(int(got) % (1 << 32)))
        err = " ".join(r.stderr.split())
        if "wasm trap" in err:
            return (i, s, "trap")
        return (i, s, "error:" + err[-200:])

    with concurrent.futures.ThreadPoolExecutor(max_workers=jobs) as ex:
        res = list(ex.map(one, work))
    with open(answers, "w", encoding="utf-8") as f:
        for i, s, a in res:
            f.write(f"{i}\t{s}\t{a}\n")
    c = collections.Counter("number" if a.isdigit() else a.split(":")[0] for _, _, a in res)
    print(f"{len(res)} run(s): " + ", ".join(f"{k} {n}" for k, n in sorted(c.items())))


HEAD = ("From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardPathDiff.\n"
        "From Stdlib Require Import ZArith List.\nImport ListNotations.\nOpen Scope Z_scope.\n\n")


def goals(out, answers, gdir, per):
    tests = read_tests(out)
    image = open(f"{out}/image.txt", encoding="utf-8").read().split()
    os.makedirs(gdir, exist_ok=True)
    got = []
    for line in open(answers, encoding="utf-8"):
        i, s, a = line.rstrip("\n").split("\t", 2)
        if a.isdigit():
            got.append((i, int(s), int(a)))
    index, nfile = [], 0
    for at in range(0, len(got), per):
        name = f"X_{nfile:05d}"
        nfile += 1
        cases = []
        for pos, (i, s, a) in enumerate(got[at:at + per]):
            c = tests[i]
            state = c[10 + s]
            locs = "; ".join(f"({p.split('>')[0]}, {p.split('>')[1]})" for p in state.split(",")) if state != "-" else ""
            want = a + int(c[7])
            cases.append(f"  ([{'; '.join(c[9].split())}], [{locs}], {want})")
            index.append((name, str(pos), i, str(s), str(want)))
        with open(f"{gdir}/{name}.v", "w", encoding="utf-8") as f:
            f.write(HEAD + "Definition img : list Z :=\n  [" + "; ".join(image) + "].\n\n")
            f.write("Definition cases : list (list Z * list (Z * Z) * Z) := [\n" + ";\n".join(cases) + "\n].\n\n")
            f.write("Eval vm_compute in (diff_all img cases).\n\n")
            f.write("Example the_reading_and_the_engine_agree : diff_all img cases = engine_all cases.\n"
                    "Proof. vm_compute. reflexivity. Qed.\n")
    with open(f"{gdir}/index.tsv", "w", encoding="utf-8") as f:
        for r in index:
            f.write("\t".join(r) + "\n")
    # The control: every table entry put to the kernel as a WRONG reading of the same code, with
    # the engine's answers for the right one. Each must come out different in some state.
    by_test = collections.defaultdict(list)
    for i, s, a in got:
        by_test[i].append((s, a))
    wrong = collections.OrderedDict()
    for i, t in enumerate(table_tests()):
        c = tests[str(i)]
        for name, wbytes in t[7]:
            for s, a in by_test.get(str(i), []):
                state = c[10 + s]
                locs = "; ".join(f"({p.split('>')[0]}, {p.split('>')[1]})" for p in state.split(",")) if state != "-" else ""
                wrong.setdefault(name, []).append(f"([{'; '.join(str(b) for b in wbytes)}], [{locs}], {a + int(c[7])})")
    with open(f"{gdir}/C_wrong.v", "w", encoding="utf-8") as f:
        f.write(HEAD + "Definition img : list Z :=\n  [" + "; ".join(image) + "].\n\n")
        f.write("Definition wrong : list (list (list Z * list (Z * Z) * Z)) := [\n"
                + ";\n".join("  [" + ";\n   ".join(cs) + "]" for cs in wrong.values()) + "\n].\n\n")
        f.write("Eval vm_compute in (noticed img wrong).\n\n")
        f.write("Example every_wrong_reading_is_noticed : forallb (fun b => b) (noticed img wrong) = true.\n"
                "Proof. vm_compute. reflexivity. Qed.\n")
    with open(f"{gdir}/wrong.tsv", "w", encoding="utf-8") as f:
        for name, cs in wrong.items():
            f.write(f"{name}\t{len(cs)}\n")
    print(f"{len(got)} value(s) the engine returned, written as {nfile} file(s) of statements; "
          f"the control: {len(wrong)} wrong reading(s) of a table entry")


def verdict(out, gdir, engine):
    tests = read_tests(out)
    index = collections.defaultdict(list)
    for line in open(f"{gdir}/index.tsv", encoding="utf-8"):
        name, pos, i, s, want = line.rstrip("\n").split("\t")
        index[name].append((int(pos), i, int(s), int(want)))
    agree = collections.Counter()
    differ, unread, late = [], [], 0
    perop = collections.defaultdict(lambda: [0, 0])
    for name, cases in sorted(index.items()):
        rc = open(f"{gdir}/{name}.rc", encoding="utf-8").read().split()[0] if os.path.exists(f"{gdir}/{name}.rc") else "?"
        log = open(f"{gdir}/{name}.log", encoding="utf-8").read() if os.path.exists(f"{gdir}/{name}.log") else ""
        m = re.search(r"=\s*\[(.*?)\]\s*:\s*list \(option Z\)", log, re.S)
        vals = re.findall(r"Some (\d+)|(None)", m.group(1)) if m else None
        if vals is None or len(vals) != len(cases):
            if rc == "0":
                vals = [(str(w), "") for _, _, _, w in cases]      # the kernel checked the equation itself
            else:
                late += len(cases)
                continue
        for (pos, i, s, want), (some, none) in zip(cases, vals):
            c = tests[i]
            ok = some != "" and int(some) == want
            for o in set(c[8].split()):
                perop[int(o)][0] += 1
                perop[int(o)][1] += ok
            if ok:
                agree[c[1]] += 1
            elif none:
                unread.append((c, s))
            else:
                differ.append((c, s, want, int(some)))
        if rc == "0" and any(not (some != "" and int(some) == w) for (_, _, _, w), (some, none) in zip(cases, vals)):
            print(f"!! {name}: the file compiled but the printed values differ from the engine's (the script's reading of the log is wrong)")
    n = sum(len(v) for v in index.values())
    print(f"== the reading against {engine}: {n} state(s) with a value from the engine")
    print(f"   the kernel's reading computes the same value: {sum(agree.values())} "
          f"(table {agree['table']}, corpus {agree['corpus']})")
    print(f"   a different value: {len(differ)}")
    print(f"   the kernel does not read the run: {len(unread)}")
    print(f"   no answer from the kernel in time: {late}")
    ids = collections.Counter()
    seen_ids = set()
    for line in open(f"{gdir}/index.tsv", encoding="utf-8"):
        i = line.split("\t")[2]
        if i not in seen_ids:
            seen_ids.add(i)
            ids[tests[i][1]] += 1
    print(f"   tests with at least one such state: table {ids['table']}, corpus {ids['corpus']} "
          f"(of {sum(1 for c in tests.values() if c[1] == 'table')} and {sum(1 for c in tests.values() if c[1] == 'corpus')})")
    print("   by instruction (states in which a run with it was compared / agreed):")
    for o in sorted(perop):
        print(f"     {NAMES.get(o, str(o)):<22} {perop[o][0]:>7} {perop[o][1]:>7}")
    for c, s, want, got in differ[:40]:
        print(f"   DIFFERENT {c[1]} test {c[0]} ({c[2]}; first in {c[3]} function {c[4]} instruction {c[5]}), state {c[10 + s]}: "
              f"the engine {want}, the reading {got}; bytes {c[9]}")
    for c, s in unread[:20]:
        print(f"   NOT READ {c[1]} test {c[0]} ({c[2]}; first in {c[3]} function {c[4]} instruction {c[5]}); bytes {c[9]}")
    names = [line.split("\t")[0] for line in open(f"{gdir}/wrong.tsv", encoding="utf-8")]
    log = open(f"{gdir}/C_wrong.log", encoding="utf-8").read() if os.path.exists(f"{gdir}/C_wrong.log") else ""
    m = re.search(r"=\s*\[(.*?)\]\s*:\s*list bool", log, re.S)
    flags = re.findall(r"true|false", m.group(1)) if m else []
    if len(flags) != len(names):
        print(f"   the control: no answer from the kernel ({len(flags)} value(s) printed for {len(names)} wrong reading(s))")
        ctl = "no answer"
    else:
        missed = [nm for nm, fl in zip(names, flags) if fl != "true"]
        print(f"   the control: {len(names)} wrong reading(s) of a table entry, each put to the kernel with the engine's "
              f"answers for the right one; noticed (a different value in some state): {len(names) - len(missed)}")
        for nm in missed:
            print(f"   NOT NOTICED {nm}")
        ctl = f"{len(names) - len(missed)} of {len(names)} wrong readings noticed"
    print(f"VERDICT {engine}: {sum(agree.values())} of {n} agree, {len(differ)} differ, {len(unread)} not read, "
          f"{late} out of time; the control: {ctl}")


def engines(first, second):
    """The two engines against each other, state by state."""
    def read(path):
        out = {}
        for line in open(path, encoding="utf-8"):
            i, s, a = line.rstrip("\n").split("\t", 2)
            out[(i, s)] = a
        return out

    def kind(a):
        """What an engine answered: a number, a trap, no answer in ITS time (the two engines
        are given different limits: a state one finishes and the other does not is no
        disagreement about the instruction), or another error."""
        if a.isdigit():
            return "number"
        if a == "trap":
            return "trap"
        if a.startswith("error:") and "out of time" in a:
            return "out of time"
        return "missing" if a == "missing" else "error"

    a, b = read(first), read(second)
    c = collections.Counter()
    how = collections.Counter()
    shown = 0
    for k in sorted(a.keys() | b.keys(), key=lambda q: (int(q[0]), int(q[1]))):
        x, y = a.get(k, "missing"), b.get(k, "missing")
        kx, ky = kind(x), kind(y)
        if kx == ky and (kx != "number" or x == y):
            c["the same number" if kx == "number" else f"both {kx}"] += 1
        else:
            c["DIFFERENT"] += 1
            how["two numbers" if kx == ky == "number" else f"{kx} against {ky}"] += 1
            if shown < 20:
                shown += 1
                print(f"   the engines differ on test {k[0]} state {k[1]}: {x[:60]} against {y[:60]}")
    print("== the two engines against each other: " + ", ".join(f"{k} {n}" for k, n in sorted(c.items())))
    if how:
        print("   the states they differ on, by what the first engine answered against the second: "
              + ", ".join(f"{k} {n}" for k, n in sorted(how.items())))
        real = sum(n for k, n in how.items() if "out of time" not in k and "missing" not in k)
        print(f"   of those, neither engine out of its time: {real} (two numbers, a number against a trap, an error)")


if __name__ == "__main__":
    cmd = sys.argv[1]
    if cmd == "engines":
        engines(sys.argv[2], sys.argv[3])
    elif cmd == "gen":
        gen(sys.argv[2], int(sys.argv[3]), int(sys.argv[4]), sys.argv[5], sys.argv[6])
    elif cmd == "wasmtime":
        wasmtime(sys.argv[2], sys.argv[3], int(sys.argv[4]), sys.argv[5])
    elif cmd == "goals":
        goals(sys.argv[2], sys.argv[3], sys.argv[4], int(sys.argv[5]))
    elif cmd == "verdict":
        verdict(sys.argv[2], sys.argv[3], sys.argv[4])
    else:
        sys.exit(__doc__)
