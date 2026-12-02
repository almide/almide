#!/usr/bin/env python3
"""Count, over kept modules, the shapes the theorems of the heap's chain ask of a module's code.

Numbers to plan with, and no statement: the kernel's lists are what the theorems stand on, and
these are this script's own reading of the bytes. They answer questions the chain's theorem
(proofs/GuardPartHeapWorld.v) leaves to the modules:

  the start       how many modules have a start section, or import their memory (the theorem of the
                  heap's start is of modules with neither: proofs/GuardPartHeapStart.v's `start_ok`).
  the allocator   in how many modules the reader names an allocator (through the routines that call
                  it); and in the others, whether a function has the instructions of an allocator
                  some other module's routines name (so: an allocator nobody asked the kernel about).
  the reference   functions whose instructions are the thirteen of the routine that takes a
                  reference (proofs/GuardPartInc.v's `inc_tree`, whatever its global), the modules
                  that hold one, and the calls of them.
  the floor       the global the routine that gives a block up tests first (its floor), against the
                  global the allocator reads first (the frontier): the same global or another, the
                  same initial value or another, whether any body sets the floor's global, and whether
                  every data segment ends at or under the floor's initial value (then what lies in a
                  segment is under the floor, and what the allocator hands out is not).
  the room asked  what is handed to the routine that keeps room as the room asked: the constant of
                  an `i32.const` just before the call, or something else.
  the stores      of the functions that are none of the routines the reader names: the stores of four
                  bytes by their offset (0: where a block's count word is; 4: its length word; 8: its
                  capacity word, which the chain's steps of code may not write; 12 and more).

  step_shapes.py <tools dir> <label>=<module.wasm> ...
"""
import collections
import os
import sys

TOOLS = sys.argv[1]
SPECS = sys.argv[2:]
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, TOOLS)
sys.path.insert(0, HERE)
sys.argv = [sys.argv[0], TOOLS]
import part_goals as G      # noqa: E402

W = G.W

# The routine that takes a reference: (opcode, immediate or None for "any").
INC = [(0x20, 0), (0x23, None), (0x49, None), (0x04, 0x40), (0x0F, None), (0x0B, None), (0x20, 0), (0x20, 0),
       (0x28, 0), (0x41, 1), (0x6A, None), (0x36, 0), (0x0B, None)]


def is_inc(ins):
    if len(ins) != len(INC):
        return None
    for x, (op, imm) in zip(ins, INC):
        if x.op != op or (imm is not None and x.imm != imm):
            return None
    return ins[1].imm


def sections(b):
    out = collections.Counter()
    p = 8
    while p < len(b):
        sid = b[p]
        size, p = W.uleb(b, p + 1)
        out[sid] += 1
        p += size
    return out


def imports_memory(b):
    p = 8
    while p < len(b):
        sid = b[p]
        size, p = W.uleb(b, p + 1)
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
                    return True
                elif kind == 3:
                    q += 2
                elif kind == 4:
                    _, q = W.uleb(b, q + 1)
            return False
        p += size
    return False


def global_init(m, g):
    """The constant a defined i32 global starts as; None when it is imported or not so started."""
    span = G.global_init_span(m.bytes, g - m.globals_imported)
    if span is None:
        return None
    return W.sleb(m.bytes, span[0])[0] & 0xFFFFFFFF


def segments_end(b):
    """The largest end of the module's data segments, each an active one of memory 0 at a constant offset;
    None when the data section holds another kind (or there is none)."""
    p = 8
    while p < len(b):
        sid = b[p]
        size, p = W.uleb(b, p + 1)
        if sid == 11:
            n, q = W.uleb(b, p)
            top = 0
            for _ in range(n):
                if b[q] != 0x00 or b[q + 1] != 0x41:
                    return None
                off, q = W.sleb(b, q + 2)
                if b[q] != 0x0B:
                    return None
                ln, q = W.uleb(b, q + 1)
                q += ln
                top = max(top, (off & 0xFFFFFFFF) + ln)
            return top
        p += size
    return None


def exported_globals(b):
    """The indices of the globals the module's export section names."""
    out, p = set(), 8
    while p < len(b):
        sid = b[p]
        size, q = W.uleb(b, p + 1)
        if sid == 7:
            n, r = W.uleb(b, q)
            for _ in range(n):
                ln, r = W.uleb(b, r)
                r += ln
                kind = b[r]
                idx, r = W.uleb(b, r + 1)
                if kind == 3:
                    out.add(idx)
        p = q + size
    return out


def first_global(ins):
    return next((x.imm for x in ins if x.op == 0x23), None)


def sets_of(bodies, g):
    return sum(1 for ins in bodies.values() for x in ins if x.op == 0x24 and x.imm == g)


def main():
    tot = collections.Counter()
    asked = collections.Counter()           # the room asked of the routine that keeps room
    stores = collections.Counter()          # (offset class) of four-byte stores of code
    sigs = set()                            # the opcodes of the allocators the reader names
    later = []                              # modules without one: (opcode tuples of their bodies)
    setters = collections.Counter()         # (instructions, what stands before the `global.set`) of a function
    setsites = collections.Counter()        # every `global.set` of the frontier outside the allocator, by what stands before
    bumps = collections.Counter()           # the constant added, where the frontier is set to `something + a constant`
    setmods = collections.defaultdict(set)  # kind -> the modules with such a place
    closing = []                            # each place the frontier is put back from a block's word at +12
                                            # other than the allocator that sets the frontier's global
    pending = []                            # per function of code: (module, its opcodes, its stores, what stands
                                            # before each four-byte store at offset 8)
    for spec in SPECS:
        _label, path = spec.split("=", 1)
        try:
            m = W.Module(path)
        except Exception:
            tot["modules not read"] += 1
            continue
        tot["modules"] += 1
        sec = sections(m.bytes)
        tot["with a start section"] += 1 if sec[8] else 0
        tot["importing their memory"] += 1 if imports_memory(m.bytes) else 0
        bodies = {}
        for j in range(len(m.bodies)):
            try:
                bodies[m.nimp + j] = W.instructions(m, j)
            except Exception:
                tot["bodies not read"] += 1
        cands = G.candidates(m)
        allocs, gives, routines, resvs = set(), set(), set(), set()
        for c in cands:
            kind, fn, d1 = c[0], c[2], c[4]
            routines.add(fn)
            if kind in ("mnew", "concat") and isinstance(d1, int):
                allocs.add(d1)
            elif kind in ("push8", "resv", "mset") and isinstance(d1, tuple) and d1:
                allocs.add(d1[0])
                for x in d1[1:]:
                    if isinstance(x, int):
                        routines.add(x)
            if kind == "push8" and isinstance(d1, tuple) and len(d1) > 2:
                gives.add(d1[2])
            if kind == "resv":
                resvs.add(fn)
                if isinstance(d1, tuple) and len(d1) > 3:
                    gives.add(d1[3])
        ops = {f: tuple(x.op for x in ins) for f, ins in bodies.items()}
        if len(allocs) == 1:
            al = next(iter(allocs))
            tot["an allocator named"] += 1
            if al in ops:
                sigs.add(ops[al])
            grow = [f for f, o in ops.items() if 0x40 in o]
            tot["an allocator named: it is the one function with `memory.grow`"] += 1 if grow == [al] else 0
        else:
            al = None
            tot["no allocator named (or more than one)"] += 1
            later.append(list(ops.values()))
        # the globals the module EXPORTS: a host may write one that is mutable between two calls
        eg = exported_globals(m.bytes)
        tot["modules that export a global"] += 1 if eg else 0
        # the frontier: is the allocator the only function that sets the global its body reads first?
        if al is not None and al in bodies:
            gf = first_global(bodies[al])
            if gf is not None:
                tot["frontier: exported"] += 1 if gf in eg else 0
                others = [f for f, ins in bodies.items() if f != al and any(x.op == 0x24 and x.imm == gf for x in ins)]
                tot["frontier: n"] += 1
                tot["frontier: set by the allocator alone"] += 1 if not others else 0
                tot["frontier: other functions that set it"] += len(others)
                for f in others:
                    ins = bodies[f]
                    i = next(i for i, x in enumerate(ins) if x.op == 0x24 and x.imm == gf)
                    setters[(len(ins), " ".join(f"{y.op:02x}" + ("" if y.imm is None else f":{y.imm}")
                                                for y in ins[max(0, i - 3):i]))] += 1
                    tot["frontier: setters the reader names"] += 1 if f in routines else 0
                    tot["frontier: setters that also read it"] += 1 if any(x.op == 0x23 and x.imm == gf for x in ins) else 0
                    tot["frontier: setters that call the allocator"] += 1 if any(x.op == 0x10 and x.imm == al for x in ins) else 0
                    # every place: `x; i32.const K; i32.add; global.set` (the frontier moved on by a constant: what
                    # an allocation written into its caller does), `local.get; i32.load offset=12; global.set` (the
                    # frontier put back from the word a block keeps at +12: what the closing of a window of a
                    # region does), or another
                    for i, x in enumerate(ins):
                        if x.op != 0x24 or x.imm != gf:
                            continue
                        if i >= 3 and ins[i - 1].op == 0x6A and ins[i - 2].op == 0x41 and ins[i - 3].op in (0x20, 0x22, 0x23):
                            kind = "moved on by a constant"
                            bumps[ins[i - 2].imm] += 1
                        elif i >= 2 and ins[i - 1].op == 0x28 and ins[i - 1].imm == 12 and ins[i - 2].op == 0x20:
                            kind = "put back from a block's word at +12"
                            # where: the module, the function, and what stands around the place (opcode:immediate)
                            show = lambda ys: " ".join(f"{y.op:02x}" + ("" if y.imm is None else f":{y.imm}") for y in ys)
                            closing.append(f"{_label}: function {f} ({len(ins)} instr), instruction {i}; the sixteen "
                                           f"before: [{show(ins[max(0, i - 16):i])}]; the eight after: "
                                           f"[{show(ins[i + 1:i + 9])}]; in the function: calls of the allocator "
                                           f"{sum(1 for y in ins if y.op == 0x10 and y.imm == al)}, `memory.copy` "
                                           f"{sum(1 for y in ins if y.op == 0xFC and y.sub == 10)}, `memory.fill` "
                                           f"{sum(1 for y in ins if y.op == 0xFC and y.sub == 11)}, calls in all "
                                           f"{sum(1 for y in ins if y.op == 0x10)}, stores "
                                           f"{sum(1 for y in ins if 0x36 <= y.op <= 0x3E)}")
                        else:
                            kind = "another"
                        setsites[kind] += 1
                        setmods[kind].add(path)
        # the routine that takes a reference
        incs = {f: is_inc(ins) for f, ins in bodies.items()}
        incs = {f: g for f, g in incs.items() if g is not None}
        tot["functions that are the routine that takes a reference"] += len(incs)
        tot["modules with one such function"] += 1 if len(incs) == 1 else 0
        tot["modules with more than one"] += 1 if len(incs) > 1 else 0
        for f, ins in bodies.items():
            for x in ins:
                if x.op == 0x10 and x.imm in incs:
                    tot["calls of the routine that takes a reference"] += 1
        # the floor
        gives = {g for g in gives if g in bodies}
        if al is not None and al in bodies and len(gives) == 1:
            dc = next(iter(gives))
            gl, gd = first_global(bodies[al]), first_global(bodies[dc])
            if gl is not None and gd is not None:
                tot["floor: n"] += 1
                tot["floor: exported"] += 1 if gd in eg else 0
                tot["floor: same global"] += 1 if gl == gd else 0
                a, d = global_init(m, gl), global_init(m, gd)
                tot["floor: constants"] += 1 if a is not None and d is not None else 0
                tot["floor: same start"] += 1 if a is not None and a == d else 0
                if a is not None and d is not None:
                    tot["floor: starts below" if d < a else "floor: starts above" if d > a else "floor: starts equal"] += 1
                    top = segments_end(m.bytes)
                    tot["floor: segments read"] += 1 if top is not None else 0
                    tot["floor: every segment ends at or under it"] += 1 if top is not None and top <= d else 0
                    tot["floor: segments under it, it at or under the frontier, never set"] += (
                        1 if top is not None and top <= d <= a and sets_of(bodies, gd) == 0 else 0)
                sets = sum(1 for ins in bodies.values() for x in ins if x.op == 0x24 and x.imm == gd)
                tot["floor: never set"] += 1 if sets == 0 else 0
                tot["floor: same start, never set"] += 1 if (a is not None and a == d and sets == 0) else 0
                if len(incs) == 1:
                    gi = next(iter(incs.values()))
                    tot["floor: inc same"] += 1 if gi == gd else 0
                    tot["floor: inc n"] += 1
        # the room asked
        for f, ins in bodies.items():
            for i, x in enumerate(ins):
                if x.op == 0x10 and x.imm in resvs:
                    tot["calls of the routine that keeps room"] += 1
                    if i and ins[i - 1].op == 0x41:
                        asked[ins[i - 1].imm & 0xFFFFFFFF] += 1
                    else:
                        tot["... handed something that is no constant"] += 1
        # the stores of code
        own = routines | gives | ({al} if al is not None else set())
        for f, ins in bodies.items():
            if f in own or f in incs:
                continue
            rec, before = collections.Counter(), []
            for i, x in enumerate(ins):
                if x.op == 0x36:
                    k = x.imm
                    rec["0" if k == 0 else "4" if k == 4 else "8" if k == 8 else "12 and more" if k >= 12 else "another"] += 1
                    if k == 8:
                        before.append(" ".join(f"{y.op:02x}" + ("" if y.imm is None else f":{y.imm}")
                                               for y in ins[max(0, i - 4):i]))
                elif 0x37 <= x.op <= 0x3E:
                    rec["of another width"] += 1
            # counted at the end: a function with the opcodes of an allocator named in ANOTHER module is that
            # module's allocator (its own routines name none), not code
            pending.append((tot["modules"], ops[f], rec, before))
    shaped, at8, mods8 = collections.Counter(), collections.Counter(), set()
    for mi, o, rec, before in pending:
        if o in sigs:
            shaped.update(rec)
            continue
        stores.update(rec)
        for b in before:
            at8[b] += 1
            mods8.add(mi)
    # the modules no allocator was named in: a body with the opcodes of a named allocator
    found = sum(1 for bs in later if any(o in sigs for o in bs))
    print(f"modules read: {tot['modules']} (not read: {tot['modules not read']}; bodies not read: {tot['bodies not read']})")
    print(f"the start: modules with a start section {tot['with a start section']}; importing their memory "
          f"{tot['importing their memory']}")
    print(f"the allocator: modules in which the reader names one {tot['an allocator named']} (in "
          f"{tot['an allocator named: it is the one function with `memory.grow`']} of them it is the one function with "
          f"`memory.grow`); the others {tot['no allocator named (or more than one)']}, of which {found} hold a body "
          f"with the opcodes of an allocator named in another module ({len(sigs)} such sequence(s) of opcodes)")
    print(f"the frontier: modules with an allocator named whose body reads a global first: {tot['frontier: n']}; no "
          f"OTHER function of the module holds a `global.set` of that global in "
          f"{tot['frontier: set by the allocator alone']} (the chain's steps of code are asked to leave it as it was); "
          f"functions that do, in the rest: {tot['frontier: other functions that set it']} (named by the reader as a "
          f"routine or a routine's callee: {tot['frontier: setters the reader names']}; "
          f"that also read that global: {tot['frontier: setters that also read it']}; that call the allocator: "
          f"{tot['frontier: setters that call the allocator']}); their length in instructions and the three "
          f"instructions before the `global.set`, most frequent first: "
          + ("; ".join(f"[{n} instr: {b}] x{k}" for (n, b), k in setters.most_common(10)) or "none")
          + "; EVERY PLACE such a function sets it, by what stands before the `global.set`: "
          + ("; ".join(f"{k}: {n} place(s) in {len(setmods[k])} module(s)" for k, n in setsites.most_common()) or "none")
          + "; the constants moved on by: "
          + (", ".join(f"{k} x{n}" for k, n in sorted(bumps.items())) or "none"))
    for line in closing:
        print(f"   a place the frontier is put back from a block's word at +12 (the closing of a window): {line}")
    print(f"the globals a host could write: modules that export a global {tot['modules that export a global']}; "
          f"modules whose frontier's global (the one the allocator named reads first) is exported "
          f"{tot['frontier: exported']} of {tot['frontier: n']}; whose floor's global is exported "
          f"{tot['floor: exported']} of {tot['floor: n']}")
    print(f"the reference: functions that are the thirteen instructions of the routine that takes a reference "
          f"{tot['functions that are the routine that takes a reference']}; modules with one {tot['modules with one such function']}, "
          f"with more than one {tot['modules with more than one']}; calls of them "
          f"{tot['calls of the routine that takes a reference']}")
    n = tot["floor: n"]
    print(f"the floor: modules with an allocator and one routine that gives a block up, each reading a global first: {n}; "
          f"the floor's global is the frontier's own in {tot['floor: same global']}; both start as "
          f"constants in {tot['floor: constants']}; the same initial value in "
          f"{tot['floor: same start']}; no body sets the floor's global in "
          f"{tot['floor: never set']}; both of the last two in "
          f"{tot['floor: same start, never set']}; where both start as constants the floor starts below the frontier "
          f"in {tot['floor: starts below']}, equal in {tot['floor: starts equal']}, above in {tot['floor: starts above']}; "
          f"every data segment (read in {tot['floor: segments read']}) ends at or under the floor's start in "
          f"{tot['floor: every segment ends at or under it']}; ALL OF: the segments end at or under the floor's start, "
          f"that is at or under the frontier's, and no body sets the floor's global: "
          f"{tot['floor: segments under it, it at or under the frontier, never set']}; and of the "
          f"{tot['floor: inc n']} with the routine that takes a reference too, it tests the "
          f"same global in {tot['floor: inc same']}")
    print(f"the room asked: calls of the routine that keeps room {tot['calls of the routine that keeps room']}; handed "
          f"something that is no constant {tot['... handed something that is no constant']}; the constants handed: "
          + (", ".join(f"{k} ({v})" for k, v in sorted(asked.items())) or "none")
          + f"; the largest {max(asked) if asked else '-'}")
    alls = sum(stores.values())
    print(f"the stores of the functions that are none of the routines: {alls}; of four bytes at offset 0: {stores['0']}, at 4: "
          f"{stores['4']}, at 8: {stores['8']}, at 12 and more: {stores['12 and more']}, at another offset: "
          f"{stores['another']}; of another width: {stores['of another width']} -- NOT counted among them, the stores of "
          f"functions with the opcodes of an allocator named in another module (their module's routines name none): "
          f"at 0: {shaped['0']}, at 4: {shaped['4']}, at 8: {shaped['8']}, at 12 and more: {shaped['12 and more']}, of "
          f"another width: {shaped['of another width']}")
    print(f"the four-byte stores at offset 8 that are left (the capacity word of a block, where the address is a "
          f"block's): {sum(at8.values())} in {len(mods8)} module(s); the four instructions before each (opcode:immediate), "
          f"most frequent first: "
          + ("; ".join(f"[{b}] x{n}" for b, n in at8.most_common(12)) or "none"))
    return 0


if __name__ == "__main__":
    sys.exit(main())
