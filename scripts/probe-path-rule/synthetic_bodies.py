#!/usr/bin/env python3
"""Function bodies MADE to work the control instructions, for diff_ref.py.

The bodies of the corpus are what the compiler writes. Set against an engine they try the
reference run where the states happen to lead: most states leave a loop after one turn, and a
loop read as a block then ends with the same number. This script writes bodies whose every
state goes round: a loop that turns twice or more whatever the arguments, loops in loops, a
branch that carries a value out of one block or of two, a loop and an `if` that leave a
value, a `return` from inside a loop, a store and a call in every turn, a counter in a global.
No `br_table` (the tree reader does not read one). No division, and every address is masked
into memory: the engine does not trap.

  synthetic_bodies.py <out dir>

writes <out>/m/synthetic_control.wasm (a module of these bodies, the functions they call, two
globals and one page of memory) and <out>/list.tsv (`synthetic/control`, `synthetic_control`):
what `scripts/probe-diff-ref.sh <its out dir> <out>` takes as a corpus. diff_ref.py puts each
body in a module of stand-ins of its own, as it does a corpus body, and makes it wrong for the
control the same way (a loop read as a block, a `br` that leaves one block more, a condition
turned round).
"""
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import diff_windows as D

I32, I64 = 0x7F, 0x7E
VOID, R32, R64 = b"\x40", b"\x7F", b"\x7E"


def get(x):
    return b"\x20" + D.uleb(x)


def put(x):
    return b"\x21" + D.uleb(x)


def tee(x):
    return b"\x22" + D.uleb(x)


def gget(x):
    return b"\x23" + D.uleb(x)


def gput(x):
    return b"\x24" + D.uleb(x)


def c(v):
    return b"\x41" + D.sleb(v)


def c64(v):
    return b"\x42" + D.sleb(v)


def block(bt, *body):
    return b"\x02" + bt + b"".join(body) + b"\x0B"


def loop(bt, *body):
    return b"\x03" + bt + b"".join(body) + b"\x0B"


def if_(bt, then, els=None):
    return b"\x04" + bt + b"".join(then) + (b"\x05" + b"".join(els) if els is not None else b"") + b"\x0B"


def br(l):
    return b"\x0C" + D.uleb(l)


def br_if(l):
    return b"\x0D" + D.uleb(l)


def call(x):
    return b"\x10" + D.uleb(x)


RET, DROP, SELECT, NOP, UNREACHABLE = b"\x0F", b"\x1A", b"\x1B", b"\x01", b"\x00"
EQZ, EQ, NE, LT_S, LT_U, GT_S, GT_U, LE_U, GE_U = b"\x45", b"\x46", b"\x47", b"\x48", b"\x49", b"\x4A", b"\x4B", b"\x4D", b"\x4F"
ADD, SUB, MUL, AND, OR, XOR, SHL, SHR_U, ROTL = b"\x6A", b"\x6B", b"\x6C", b"\x71", b"\x72", b"\x73", b"\x74", b"\x76", b"\x77"
EQZ64, LT_U64, ADD64, MUL64, XOR64, SHL64, SHR_U64 = b"\x50", b"\x54", b"\x7C", b"\x7E", b"\x85", b"\x86", b"\x88"
WRAP, EXT_U = b"\xA7", b"\xAD"
LOAD, STORE, LOAD8, STORE8, LOAD64, STORE64 = b"\x28\x02\x00", b"\x36\x02\x00", b"\x2D\x00\x00", b"\x3A\x00\x00", b"\x29\x03\x00", b"\x37\x03\x00"

# The functions a body may call: (i32) -> i32 and (i32, i32) -> (), after the bodies.
CALLEES = (([I32], [I32]), ([I32, I32], []))


def turns(arg, mask, least):
    """`(arg & mask) + least`: how many turns, twice or more whatever the argument."""
    return get(arg) + c(mask) + AND + c(least) + ADD


def addr(*value, top=8188):
    """An address inside memory, a multiple of four."""
    return b"".join(value) + c(top) + AND


def bodies(f1, f2):
    """(name, parameter types, result types, local types, instructions). f1, f2: the indices
    of the two functions a body may call."""
    out = []

    # A loop left at its foot: local 1 counts, local 2 gathers.
    for k1, k2, mask, least in ((3, 1, 3, 2), (5, 7, 7, 2), (31, 0, 1, 3), (2, 11, 3, 4)):
        out.append((f"count_up_{k1}_{k2}_{mask}_{least}", [I32], [I32], [I32, I32],
                    loop(VOID,
                         get(2), c(k1), MUL, get(1), ADD, c(k2), ADD, put(2),
                         get(1), c(1), ADD, tee(1), turns(0, mask, least), LT_U, br_if(0)) + get(2)))

    # A loop left at its head, by a branch out of the block around it.
    for k1, mask, least in ((7, 3, 2), (13, 7, 3), (3, 1, 2)):
        out.append((f"while_{k1}_{mask}_{least}", [I32], [I32], [I32, I32],
                    block(VOID, loop(VOID,
                                     get(1), turns(0, mask, least), GE_U, br_if(1),
                                     get(2), get(1), c(k1), MUL, XOR, c(1), ROTL, put(2),
                                     get(1), c(1), ADD, put(1), br(0))) + get(2)))

    # A loop in a loop: the inner one's turns follow the outer one's counter.
    for k, m1, m2 in ((3, 3, 1), (5, 1, 3), (9, 3, 3)):
        out.append((f"nested_{k}_{m1}_{m2}", [I32, I32], [I32], [I32, I32, I32],
                    loop(VOID,
                         c(0), put(3),
                         loop(VOID,
                              get(4), c(k), MUL, get(2), ADD, get(3), XOR, put(4),
                              get(3), c(1), ADD, tee(3), get(2), c(m2), AND, c(2), ADD, LT_U, br_if(0)),
                         get(2), c(1), ADD, tee(2), turns(0, m1, 2), LT_U, br_if(0)) + get(4) + get(1) + ADD))

    # An `if` with two arms in every turn.
    for k in (1, 2, 3):
        out.append((f"if_else_in_loop_{k}", [I32], [I32], [I32, I32],
                    loop(VOID,
                         get(1), c(k), AND,
                         if_(VOID, [get(2), get(1), c(k), ADD, ADD, put(2)], [get(2), get(1), c(5), SHL, XOR, put(2)]),
                         get(1), c(1), ADD, tee(1), turns(0, 7, 3), LT_U, br_if(0)) + get(2)))

    # A `return` from inside a loop, in a turn the argument picks.
    for mask in (1, 3):
        out.append((f"return_in_loop_{mask}", [I32], [I32], [I32, I32],
                    loop(VOID,
                         get(1), get(0), c(mask), AND, c(1), ADD, EQ,
                         if_(VOID, [get(2), c(1000), ADD, RET]),
                         get(2), get(1), ADD, c(3), MUL, put(2),
                         get(1), c(1), ADD, tee(1), c(9), LT_U, br_if(0)) + get(2)))

    # A branch that carries a value out of a block: taken or not by the argument.
    for k1, k2 in ((7, 3), (100, 1)):
        out.append((f"value_out_of_block_{k1}_{k2}", [I32, I32], [I32], [],
                    block(R32, get(0), c(k1), ADD, get(1), c(k2), AND, br_if(0), DROP, get(1), c(k1), XOR) + c(2) + MUL))

    # Out of two blocks and out of three, with a value.
    out.append(("value_out_of_two_blocks", [I32, I32], [I32], [I32],
                block(R32,
                      block(R32, get(0), c(1), AND, if_(VOID, [get(1), c(17), ADD, br(2)]), get(0), c(3), MUL, get(1), c(2), AND,
                            br_if(0), c(5), ADD),
                      c(11), XOR) + get(0) + ADD))
    out.append(("value_out_of_three_blocks", [I32, I32], [I32], [],
                block(R32, block(R32, block(R32,
                                            get(0), get(0), c(3), AND, c(1), EQ, br_if(2),
                                            get(1), ADD, get(0), c(3), AND, c(2), EQ, br_if(1),
                                            c(9), MUL, get(0), c(3), AND, EQZ, br_if(0), c(1), ADD),
                                 c(64), XOR), c(7), ADD)))

    # A loop that leaves a value, and an `if` that leaves one in every turn.
    out.append(("loop_with_a_value", [I32], [I32], [I32, I32],
                loop(R32,
                     get(2), get(1), ADD, put(2),
                     get(1), c(1), ADD, tee(1), turns(0, 3, 2), LT_U, br_if(0),
                     get(2), c(21), MUL) + get(1) + ADD))
    out.append(("if_with_a_value_in_loop", [I32], [I32], [I32, I32],
                loop(VOID,
                     get(1), c(1), AND, if_(R32, [get(2), c(3), ADD], [get(2), c(2), MUL, c(1), ADD]), put(2),
                     get(1), c(1), ADD, tee(1), turns(0, 7, 2), LT_U, br_if(0)) + get(2)))

    # Out of a loop and the block around it at once, with a value, from an inner block.
    out.append(("out_of_loop_and_block_with_a_value", [I32], [I32], [I32, I32],
                block(R32, loop(VOID,
                                block(VOID,
                                      get(1), turns(0, 3, 2), LT_U, br_if(0),
                                      get(2), c(77), ADD, br(2)),
                                get(2), get(1), c(1), SHL, ADD, put(2),
                                get(1), c(1), ADD, put(1), br(0)), UNREACHABLE)))

    # `br 0` inside a block inside a loop goes on after the block; `br 1` round the loop.
    out.append(("skip_and_again", [I32], [I32], [I32, I32],
                block(VOID, loop(VOID,
                                 get(1), c(1), ADD, tee(1), turns(0, 7, 4), GT_U, br_if(1),
                                 block(VOID, get(1), c(1), AND, br_if(0), get(2), c(100), ADD, put(2), br(1)),
                                 get(2), get(1), ADD, put(2), br(0))) + get(2)))

    # A store in every turn, then the same words read back.
    for top in (8188, 65532):
        out.append((f"store_then_load_{top}", [I32, I32], [I32], [I32, I32],
                    loop(VOID,
                         addr(get(1), get(2), c(2), SHL, ADD, top=top), get(2), get(2), MUL, get(0), ADD, STORE,
                         get(2), c(1), ADD, tee(2), turns(0, 7, 2), LT_U, br_if(0))
                    + c(0) + put(2)
                    + loop(VOID,
                           get(3), c(31), MUL, addr(get(1), get(2), c(2), SHL, ADD, top=top), LOAD, ADD, put(3),
                           get(2), c(1), ADD, tee(2), turns(0, 7, 2), LT_U, br_if(0))
                    + get(3)))
    out.append(("bytes_in_loop", [I32, I32], [I32], [I32, I32],
                loop(VOID,
                     addr(get(1), get(2), ADD, top=8191), get(2), c(37), MUL, get(0), XOR, STORE8,
                     get(3), addr(get(0), get(2), c(3), MUL, ADD, top=8191), LOAD8, ADD, put(3),
                     get(2), c(1), ADD, tee(2), turns(1, 15, 2), LT_U, br_if(0)) + get(3)))

    # A call in every turn: what it leaves gathered, and a call for its effect alone.
    out.append(("call_in_loop", [I32], [I32], [I32, I32],
                loop(VOID,
                     get(2), get(1), get(0), ADD, call(f1), ADD, put(2),
                     get(1), c(1), ADD, tee(1), turns(0, 3, 2), LT_U, br_if(0)) + get(2)))
    out.append(("calls_in_nested_loops", [I32, I32], [I32], [I32, I32, I32],
                loop(VOID,
                     c(0), put(3),
                     loop(VOID,
                          get(2), get(3), call(f2),
                          get(4), addr(get(3), c(2), SHL), LOAD, ADD, put(4),
                          get(3), c(1), ADD, tee(3), turns(1, 1, 2), LT_U, br_if(0)),
                     get(4), get(2), call(f1), XOR, put(4),
                     get(2), c(1), ADD, tee(2), turns(0, 1, 2), LT_U, br_if(0)) + get(4)))

    # A counter in a global, and a global read after the loop.
    out.append(("global_in_loop", [I32], [I32], [I32],
                loop(VOID,
                     gget(0), get(1), ADD, c(3), MUL, gput(0),
                     gget(1), c(1), ADD, gput(1),
                     get(1), c(1), ADD, tee(1), turns(0, 7, 2), LT_U, br_if(0)) + gget(0) + gget(1) + XOR))

    # 64-bit counters.
    out.append(("count_up_64", [I64], [I64], [I64, I64],
                loop(VOID,
                     get(2), c64(6364136223846793005), MUL64, get(1), ADD64, put(2),
                     get(1), c64(1), ADD64, tee(1), get(0), c64(3), b"\x83", c64(2), ADD64, LT_U64, br_if(0)) + get(2)))

    # A countdown with `select`, and a loop whose every turn is the same number of turns.
    out.append(("countdown_select", [I32, I32], [I32], [I32, I32],
                turns(0, 7, 2) + put(2)
                + loop(VOID,
                       get(3), get(2), get(1), get(2), c(1), AND, SELECT, ADD, put(3),
                       get(2), c(1), SUB, tee(2), br_if(0)) + get(3)))
    for n in (2, 3, 5):
        out.append((f"exactly_{n}_turns", [I32], [I32], [I32, I32],
                    loop(VOID,
                         get(2), get(0), ADD, c(1), ROTL, get(1), XOR, put(2),
                         get(1), c(1), ADD, tee(1), c(n), NE, br_if(0)) + get(2)))

    # What follows a branch that is always taken is not run.
    out.append(("after_a_branch_taken", [I32], [I32], [I32],
                block(VOID, loop(VOID,
                                 get(1), c(1), ADD, tee(1), turns(0, 3, 2), GE_U, br_if(1),
                                 br(0), UNREACHABLE)) + get(1) + c(5) + ADD))
    assert all(isinstance(x[4], bytes) for x in out)
    return out


def decl(types):
    run = []
    for t in types:
        if run and run[-1][1] == t:
            run[-1][0] += 1
        else:
            run.append([1, t])
    return D.vec([D.uleb(n) + bytes([t]) for n, t in run])


def main():
    out = sys.argv[1]
    os.makedirs(f"{out}/m", exist_ok=True)
    made = bodies(0, 0)
    f1, f2 = len(made), len(made) + 1
    made = bodies(f1, f2)
    types = []

    def tix(ps, rs):
        key = (tuple(ps), tuple(rs))
        if key not in types:
            types.append(key)
        return types.index(key)

    ftypes, codes = [], []
    for _name, ps, rs, ls, ins in made:
        ftypes.append(tix(ps, rs))
        codes.append(decl(ls) + ins + b"\x0B")
    for ps, rs in CALLEES:
        ftypes.append(tix(ps, rs))
        codes.append(b"\x00" + b"".join(c(0) for _ in rs) + b"\x0B")
    mod = b"\x00asm\x01\x00\x00\x00"
    mod += D.section(1, D.vec([b"\x60" + D.vec([bytes([t]) for t in ps]) + D.vec([bytes([t]) for t in rs]) for ps, rs in types]))
    mod += D.section(3, D.vec([D.uleb(t) for t in ftypes]))
    mod += D.section(5, D.vec([b"\x01\x01\x01"]))
    mod += D.section(6, D.vec([bytes([I32, 1]) + c(0) + b"\x0B", bytes([I32, 1]) + c(0) + b"\x0B"]))
    mod += D.section(10, D.vec([D.uleb(len(x)) + x for x in codes]))
    with open(f"{out}/m/synthetic_control.wasm", "wb") as f:
        f.write(mod)
    with open(f"{out}/list.tsv", "w", encoding="utf-8") as f:
        f.write("synthetic/control\tsynthetic_control\n")
    with open(f"{out}/names.tsv", "w", encoding="utf-8") as f:
        for k, (name, ps, rs, ls, ins) in enumerate(made):
            f.write(f"{k}\t{name}\t{len(ins) + 1}\n")
    print(f"{len(made)} bodies made to work the control instructions ({sum(len(x[4]) + 1 for x in made)} bytes), "
          f"in {out}/m/synthetic_control.wasm")


if __name__ == "__main__":
    main()
