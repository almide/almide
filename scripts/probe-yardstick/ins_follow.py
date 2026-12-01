#!/usr/bin/env python3
"""Put the function the insertion is said to be against a real engine.

proofs/GuardPartInsState.v says every execution of the keyed table's insert routine that follows
its calls ends in the memory, and with the slot, that `ins_fun` computes from the state it was
entered in. This script makes `ins_fun` something an engine can contradict.

A TEST is the insert routine of a shipped module, byte for byte, in a module written around it
(scripts/probe-path-rule/diff_ref.py's `module`), with THE OWN BYTES, from the same shipped module,
of every function it reaches -- the comparison, itself (at its own index: the body calls itself),
the balancing routine and that routine's two rotations -- no stand-in. Its memory is an IMAGE made
here (<out>/image-<id>.txt), the same for every state of the test:

  a table at 64 with a count of 3 to 12 and a room of 16; its nodes 1 .. count each with an entry
  number, two child words that hold 0 or a LOWER slot (so no walk down comes back; a slot may be
  the child of several -- the routine is not asked to be handed a tree) and a height of 0 to 4
  drawn at random (so the balancing routine goes every way: no rotation, one, two, either side);
  a keys block at 512 whose entry words point at strings; 24 strings from 1024, each of 0 to 7
  bytes over a two-letter alphabet (so ties and prefixes are common).

An insert routine whose comparison is not the strings' order (GuardPartCmp.v) is left out and
counted: GuardPartInsState.v says nothing of it.

A state is the routine's seven operands: the table, a node (every slot 0 .. count), the keys
block, its stride and offset, the entry number count + 1, and a key (the address of one of six
strings). One exported function a state calls the routine and returns ONE number folded from the
slot it returns and every byte of the page.

The statement put to the kernel (proofs/GuardPartInsDiff.v): the five bodies read as the five
trees the theorems are about, and `ins_fun` from the same state folds to the same number. It is
stated of the computation (`same (ins_all ...) ENGINE = true`), so the kernel computes it again
when the statement is closed; the lists printed before it are for the totals.

The control: the same test module with the two rotations' bodies EXCHANGED. Where the insertion
rotates the engine should then leave another number.

  ins_follow.py gen <tools dir> <out dir> <max bodies> <label>=<module.wasm> ...
      writes <out>/t/w<id>.wasm, <out>/tests.tsv, <out>/parts.tsv and <out>/image-<id>.txt, and the
      control <out>/x/t/w<id>.wasm with <out>/x/tests.tsv (the layout
      scripts/probe-path-rule/diff_ref_node.js runs). Two images a body.
  ins_follow.py goals <tools dir> <out dir> <answers.tsv> <the control's answers.tsv> <goals dir>
      writes <goals dir>/IF_<id>.v, one a test.
  ins_follow.py verdict <tools dir> <out dir> <goals dir> <engine name>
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

TABLE, ROOM = 64, 16            # where the table stands; its room
KEYS = 512                      # the keys block
STRINGS, CELL, NSTR = 1024, 32, 24      # the strings: where, how far apart, how many
IMAGES = 2                      # images (so tests) a body
FUEL = 40                       # `ins_fun`'s steps: more than any walk down the 12 slots


def put(buf, at, v):
    buf[at:at + 4] = (v & 0xFFFFFFFF).to_bytes(4, "little")


def an_image(size, seed):
    """The memory of a test and its states: (bytes, [(t, x, keys, stride, off, entry, key)])."""
    rng = random.Random(seed)
    buf = bytearray(size)
    count = rng.randrange(3, 13)
    stride = rng.choice((4, 8, 12))
    off = rng.choice([o for o in (0, 4, 8) if o + 4 <= stride])
    # the strings
    for j in range(NSTR):
        at = STRINGS + CELL * j
        n = rng.randrange(8)
        put(buf, at + 4, n)
        put(buf, at + 8, n)
        for i in range(n):
            buf[at + 12 + i] = rng.choice(b"ab")
    # the keys block: entry e (from 1) is the string e - 1
    for e in range(1, ROOM + 1):
        put(buf, KEYS + 12 + (e - 1) * stride + off, STRINGS + CELL * (e - 1))
    # the table: slot 0 all zero; slots 1 .. count
    put(buf, TABLE + 24, rng.randrange(count + 1))
    put(buf, TABLE + 28, count)
    put(buf, TABLE + 32, ROOM)
    for i in range(1, count + 1):
        at = TABLE + 36 + 16 * i
        put(buf, at, rng.randrange(1, count + 1))
        put(buf, at + 4, rng.choice([0, 0] + list(range(1, i))) if i > 1 else 0)
        put(buf, at + 8, rng.choice([0, 0] + list(range(1, i))) if i > 1 else 0)
        put(buf, at + 12, rng.randrange(5))
    keys = [STRINGS + CELL * j for j in rng.sample(range(NSTR), 6)]
    sts = [(TABLE, x, KEYS, stride, off, count + 1, k) for x in range(count + 1) for k in keys]
    return bytes(buf), sts


def gen(out, cap, specs):
    sys.argv = [sys.argv[0], TOOLS]          # part_goals.py reads its tools dir from there
    import part_goals as G
    import diff_ref as R
    W, D = G.W, R.D
    two, seven = ((R.I32, R.I32), (R.I32,)), ((R.I32,) * 7, (R.I32,))
    seen = collections.OrderedDict()
    read, with_ins, other = 0, 0, 0
    for spec in specs:
        label, path = spec.split("=", 1)
        try:
            m = W.Module(path)
        except Exception:
            continue
        read += 1
        cands = G.candidates(m)
        ins = [c for c in cands if c[0] == "ins"]
        if not ins:
            continue
        with_ins += 1
        _kind, k, f, _ins, (cmp_, bal_), (ra, rb) = ins[0]
        # GuardPartInsState.v is about the insertion whose comparison is the strings' order: an insert
        # routine that calls another comparison is counted and left out (the kernel is still asked, of
        # every test written, whether the comparison's bytes are that tree: `parts_are`).
        if cmp_ not in {c[2] for c in cands if c[0] == "cmp"}:
            other += 1
            continue
        parts = []
        for g in (f, cmp_, bal_, ra, rb):
            j = g - m.nimp
            if not 0 <= j < len(m.bodies):
                parts = None
                break
            gi = W.instructions(m, j)
            ps, rs = m.sig(g)
            types = D.local_types(m, j)
            parts.append((bytes(m.bytes[gi[0].at:gi[-1].end]), tuple(types[len(ps):]), (tuple(ps), tuple(rs))))
        if not parts or parts[0][2] != seven or any(p[2] != two for p in parts[1:]):
            continue
        if len({f, cmp_, bal_, ra, rb}) != 5:
            continue
        key = tuple(p[0] for p in parts) + (f, cmp_, bal_, ra, rb)
        if key not in seen:
            seen[key] = [0, label, parts]
        seen[key][0] += 1
    keys = list(seen)
    # of the distinct sets of five bodies, some: every (n / cap)-th by the length of the insert routine's
    # body, the longest (a call index of two bytes) among them
    keys.sort(key=lambda k: (len(k[0]), k[5:]))
    if cap and len(keys) > cap:
        step = (len(keys) - 1) / (cap - 1) if cap > 1 else 0
        keys = [keys[round(i * step)] for i in range(cap)]
    for d in (f"{out}/t", f"{out}/x/t"):
        os.makedirs(d, exist_ok=True)
    rows, prow, nstates = [], [], 0
    for bi, key in enumerate(keys):
        occ, label, parts = seen[key]
        f, cmp_, bal_, ra, rb = key[5:]
        (ib, il, isig), (cb, cl, csig), (bb, bl, bsig), (rab, ral, rasig), (rbb, rbl, rbsig) = parts
        callees = {cmp_: csig, f: isig, bal_: bsig, ra: rasig, rb: rbsig}
        for s in range(IMAGES):
            nid = bi * IMAGES + s
            image, sts = an_image(R.IMAGE, 1000 * bi + s + 1)
            nstates += len(sts)
            with open(f"{out}/image-{nid}.txt", "w", encoding="utf-8") as o:
                o.write(" ".join(str(b) for b in image) + "\n")
            vals = [list(st) for st in sts]
            starts = [(0, 0)] * len(sts)
            for d, real in ((f"{out}/t", {cmp_: (cl, cb), f: (il, ib), bal_: (bl, bb), ra: (ral, rab), rb: (rbl, rbb)}),
                            (f"{out}/x/t", {cmp_: (cl, cb), f: (il, ib), bal_: (bl, bb), ra: (rbl, rbb), rb: (ral, rab)})):
                with open(f"{d}/w{nid}.wasm", "wb") as o:
                    o.write(R.module(isig, il, ib, callees, [], vals, image, starts, real=real))
            rows.append([str(nid), "ins", label, str(f), str(cmp_), str(bal_), "1", str(occ), str(len(ib)),
                         " ".join(str(b) for b in ib)]
                        + [",".join(f"{i}>{v}" for i, v in enumerate(st)) for st in sts])
            prow.append([str(nid), str(ra), str(rb)] + [" ".join(str(b) for b in body) for body in (cb, bb, rab, rbb)])
    for d in (out, f"{out}/x"):
        with open(f"{d}/tests.tsv", "w", encoding="utf-8") as o:
            o.write("".join("\t".join(r) + "\n" for r in rows))
    with open(f"{out}/parts.tsv", "w", encoding="utf-8") as o:
        o.write("".join("\t".join(r) + "\n" for r in prow))
    print(f"modules read: {read}; with an insert routine the tool's reader guesses: {with_ins}; of those, with a "
          f"comparison the reader does not guess to be the strings' order (not what the theorem is about; left "
          f"out): {other}; distinct (the five bodies' bytes and their indices): {len(seen)}; tests written: {len(rows)} ({IMAGES} image(s) a set of "
          f"bodies), {nstates} state(s) in all (every slot 0 .. count of the image's table, six keys each)")
    for r in rows:
        print(f"   test {r[0]}: {r[2]} function {r[3]} (comparison {r[4]}, balancing routine {r[5]}); its body "
              f"{r[8]} byte(s); those five bodies ship in {r[7]} module(s) of those read; {len(r) - 10} state(s)")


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
    more = {}
    for line in open(f"{out}/parts.tsv", encoding="utf-8"):
        t = line.rstrip("\n").split("\t")
        more[t[0]] = t[1:]
    with open(f"{gdir}/index.tsv", "w", encoding="utf-8") as idx:
        for line in open(f"{out}/tests.tsv", encoding="utf-8"):
            t = line.rstrip("\n").split("\t")
            nid, label, f, cmp_, bal_, body, sts = t[0], t[2], t[3], t[4], t[5], t[9], t[10:]
            ra, rb, cb, bb, rab, rbb = more[nid]
            img = open(f"{out}/image-{nid}.txt", encoding="utf-8").read().split()
            cases, eng, swp, left = [], [], [], collections.Counter()
            for i, st in enumerate(sts):
                a = ans.get((nid, i), "error:no answer")
                if not a.isdigit():
                    left["trap" if a == "trap" else "error"] += 1
                    continue
                x = xans.get((nid, i), "error:no answer")
                locs = [v.split(">") for v in st.split(",")]
                cases.append("[" + "; ".join(f"({n}, {v})" for n, v in locs) + "]")
                eng.append(f"Some {a}")
                swp.append(f"Some {x}" if x.isdigit() else "None")
            idx.write(f"IF_{nid}\t{label}\t{f}\t{cmp_}\t{bal_}\t{len(cases)}\t{left['trap']}\t{left['error']}\n")

            def lst(name, text):
                return f"Definition {name} : list Z := [{'; '.join(text.split())}].\n"
            with open(f"{gdir}/IF_{nid}.v", "w", encoding="utf-8") as o:
                o.write("From Stdlib Require Import ZArith List Bool.\n"
                        "From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardWasmRef GuardWasmRefDiff "
                        "GuardPartBalDiff GuardPartInsDiff.\nImport ListNotations.\nOpen Scope Z_scope.\n")
                o.write(lst("IMG", " ".join(img)))
                o.write(lst("IB", body) + lst("CB", cb) + lst("BB", bb) + lst("RAB", rab) + lst("RBB", rbb))
                o.write("Definition CASES : list (list (Z * Z)) := "
                        + ("[" + ";\n  ".join(cases) + "]" if cases else "(@nil (list (Z * Z)))") + ".\n")
                o.write("Definition ENGINE : list (option Z) := "
                        + ("[" + "; ".join(eng) + "]" if eng else "(@nil (option Z))") + ".\n")
                o.write("Definition SWAPPED : list (option Z) := "
                        + ("[" + "; ".join(swp) + "]" if swp else "(@nil (option Z))") + ".\n")
                o.write(f"Definition GOT : list (option Z) := Eval vm_compute in (ins_all {FUEL} IMG CASES).\n")
                o.write(f"Definition DEPTHS : list Z := Eval vm_compute in (depths_all {FUEL} IMG CASES).\n")
                o.write(f"Eval vm_compute in (3101, parts_are IB CB BB RAB RBB {cmp_} {f} {bal_} {ra} {rb}).\n")
                o.write("Eval vm_compute in (3102, differ GOT ENGINE).\n")
                o.write("Eval vm_compute in (3103, [count_way 0 DEPTHS; count_way 1 DEPTHS; count_way 2 DEPTHS; "
                        "count_from 3 DEPTHS]).\n")
                o.write("Eval vm_compute in (3104, differ GOT SWAPPED).\n")
                o.write(f"Definition WAYS : list Z := Eval vm_compute in (ways_all {FUEL} IMG CASES).\n")
                o.write("Eval vm_compute in (3105, [count_way 0 WAYS; count_way 1 WAYS; count_way 2 WAYS; "
                        "count_way 3 WAYS; count_way 4 WAYS]).\n")
                # The statement names the computation itself, not the list printed above: closing it, the
                # kernel computes `ins_all` from the image and the states again and compares.
                o.write("Example the_function_ends_as_the_engines : "
                        f"parts_are IB CB BB RAB RBB {cmp_} {f} {bal_} {ra} {rb} "
                        f"&& same (ins_all {FUEL} IMG CASES) ENGINE = true.\n"
                        "Proof. vm_cast_no_check (@eq_refl bool true). Qed.\n")
    print(f"statements written: {sum(1 for _ in open(f'{gdir}/index.tsv', encoding='utf-8'))}")


def verdict(out, gdir, engine):
    tot = collections.Counter()
    bad = 0
    for line in open(f"{gdir}/index.tsv", encoding="utf-8"):
        goal, label, f, cmp_, bal_, n, traps, errors = line.rstrip("\n").split("\t")
        tot["tests"] += 1
        tot["states"] += int(n)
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
        is_ = re.search(r"=\(3101,(true|false)\)", text)
        dif = re.search(r"=\(3102,(-?\d+)\)", text)
        deep = re.search(r"=\(3103,\[([^\]]*)\]\)", text)
        swp = re.search(r"=\(3104,(-?\d+)\)", text)
        ways = re.search(r"=\(3105,\[([^\]]*)\]\)", text)
        w = [int(v) for v in deep.group(1).split(";")] if deep else []
        wy = [int(v) for v in ways.group(1).split(";")] if ways else []
        ok = rc == "0" and is_ and is_.group(1) == "true" and dif and dif.group(1) == "0" and int(n) > 0
        print(f"   {goal}: {label} function {f} (comparison {cmp_}, balancing routine {bal_}): "
              + ("the statement compiles" if rc == "0" else f"THE STATEMENT DOES NOT COMPILE (exit {rc})")
              + f"; the five bodies are the five trees: {is_.group(1) if is_ else '?'}; states {n}, differing from "
              f"the engine {dif.group(1) if dif else '?'}; nodes gone down (0, 1, 2, 3 or more): {w}; the balancing "
              f"routine's calls by the way each goes (none, left one, left two, right one, right two): {wy}; with "
              f"the rotations exchanged the engine's number is another in {swp.group(1) if swp else '?'}")
        if ok:
            tot["agree"] += 1
            for i, v in enumerate(w):
                tot[("deep", i)] += v
            for i, v in enumerate(wy):
                tot[("way", i)] += v
            tot["swap"] += int(swp.group(1)) if swp else 0
        else:
            bad += 1
            # why: the kernel does not read the bodies as the five trees; or it does and a number is not the
            # engine's; or the engine answered for no state; or the statement has no answer
            if is_ and is_.group(1) == "false":
                tot["not the trees"] += 1
            elif is_ and dif and dif.group(1) != "0":
                tot["a number differs"] += 1
            elif int(n) == 0:
                tot["no state answered"] += 1
            else:
                tot["no answer"] += 1
    print(f"== {engine}: `ins_fun` of the state, against the engine's run of the insert routine with the own bytes "
          f"of the comparison, itself, the balancing routine and the two rotations")
    print(f"   tests {tot['tests']}; in agreement (every state's number the engine's) {tot['agree']}; states compared "
          f"{tot['states']}; states the engine trapped in {tot['trap']}, did not answer {tot['error']}")
    print(f"   nodes the insertion goes down in the states compared: none (a node of 0) {tot[('deep', 0)]}; one "
          f"{tot[('deep', 1)]}; two {tot[('deep', 2)]}; three or more {tot[('deep', 3)]}")
    print(f"   the balancing routine's calls in the states compared (one for every node gone down), by the way each "
          f"goes: no rotation {tot[('way', 0)]}; left, one {tot[('way', 1)]}; left, two {tot[('way', 2)]}; right, one "
          f"{tot[('way', 3)]}; right, two {tot[('way', 4)]}")
    print(f"   the control (the two rotations exchanged in the engine's module): the engine's number is another in "
          f"{tot['swap']} of the {tot['states']} state(s) -- those in which a rotation ran and the two rotations "
          f"leave different memories")
    if bad or tot["tests"] == 0 or tot["states"] == 0:
        print(f"   NOT IN AGREEMENT: {bad} test(s) -- the kernel does not read the five bodies as the five trees: "
              f"{tot['not the trees']}; it does and a number is not the engine's: {tot['a number differs']}; the "
              f"engine answered for no state: {tot['no state answered']}; the statement has no answer: "
              f"{tot['no answer']}")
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
