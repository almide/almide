#!/usr/bin/env python3
"""Put an execution that FOLLOWS ITS CALLS against a real engine.

proofs/GuardPartBalExec.v and GuardPartBalRuns.v are about executions in which a call is a run of
the function called (GuardCalleeExec.v's `exec_r`). Nothing ties `exec_r` to WebAssembly but
reading it. GuardPartBalRuns.v's `bal_orc_run_followed` says the run of the balancing routine's
tree with the oracle `bal_orc` IS such an execution, the two rotations followed into their own
runs. This script makes that run something an engine can contradict.

A TEST is the balancing routine of a shipped module, byte for byte, in a module written around it
(scripts/probe-path-rule/diff_ref.py's `module`), with THE TWO ROTATIONS' OWN BYTES, from the same
shipped module, as the two functions it calls -- no stand-in. A state is the routine's two
arguments (the table, the node) and a memory, of two kinds, both of small words so that the
children and heights the routine reads are small and what it reads and writes stays in the page:
every 32-bit word of the page a number below 64 by a fixed pattern (GuardWasmRefDiff.v's
`stub_mem`: there nearly every node is far out of balance, and the routine rotates); or the IMAGE
(<out>/image.txt), 1024 words each below 8 drawn once from a fixed seed and 0 after them (there
about one node in three is in balance, and the routine does not rotate). One exported function a state calls the routine
and returns ONE number folded from the value it returns and every byte of the page.

The statement put to the kernel (proofs/GuardPartBalDiff.v): its run of the routine's bytes with
`bal_orc`, from the same state, folds to the same number.

The control: the same test module with the two rotations' bodies EXCHANGED. From a state in which
the routine rotates, the engine should then leave another number; from one in which it does not,
the same.

  bal_follow.py gen <tools dir> <out dir> <max tests> <label>=<module.wasm> ...
      writes <out>/t/w<id>.wasm and <out>/tests.tsv, and the control <out>/x/t/w<id>.wasm with
      <out>/x/tests.tsv (the layout scripts/probe-path-rule/diff_ref_node.js runs).
  bal_follow.py goals <tools dir> <out dir> <answers.tsv> <the control's answers.tsv> <goals dir>
      writes <goals dir>/BF_<id>.v, one a test.
  bal_follow.py verdict <tools dir> <out dir> <goals dir> <engine name>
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

TABLES = (0, 256, 1024, 4000)       # the first argument, in the patterned memories
NODES = tuple(range(1, 9))          # the second
MEMS = tuple(range(1, 9))           # the memory: `stub_mem (m - 1)`
ITABLES = tuple(range(0, 2048, 128))    # the first argument, in the image
INODES = tuple(range(1, 17))            # the second
FUEL = 200


def states():
    """(table, node, memory): memory 0 is the image."""
    return ([(t, x, m) for t in TABLES for x in NODES for m in MEMS]
            + [(t, x, 0) for t in ITABLES for x in INODES])


def the_image(R):
    rng = random.Random(1)
    return b"".join(rng.randrange(8).to_bytes(4, "little") for _ in range(R.IMAGE // 4))


def gen(out, cap, specs):
    sys.argv = [sys.argv[0], TOOLS]          # part_goals.py reads its tools dir from there
    import part_goals as G
    import diff_ref as R
    W, D = G.W, R.D
    seen = collections.OrderedDict()
    read, with_bal = 0, 0
    for spec in specs:
        label, path = spec.split("=", 1)
        try:
            m = W.Module(path)
        except Exception:
            continue
        read += 1
        bal = [c for c in G.candidates(m) if c[0] == "bal"]
        if not bal:
            continue
        with_bal += 1
        _kind, k, f, ins, ra, rb = bal[0]
        parts = []
        for g in (f, ra, rb):
            j = g - m.nimp
            if not 0 <= j < len(m.bodies):
                parts = None
                break
            gi = W.instructions(m, j)
            ps, rs = m.sig(g)
            types = D.local_types(m, j)
            parts.append((bytes(m.bytes[gi[0].at:gi[-1].end]), tuple(types[len(ps):]), (tuple(ps), tuple(rs))))
        if not parts or any(sig != ((R.I32, R.I32), (R.I32,)) for _b, _l, sig in parts):
            continue
        key = (parts[0][0], parts[1][0], parts[2][0], ra, rb)
        if key not in seen:
            seen[key] = [0, label, f, parts]
        seen[key][0] += 1
    keys = list(seen)
    # of the distinct routines, some: every (n / cap)-th by the length of the body, the longest
    # (a call index of two bytes) among them
    keys.sort(key=lambda k: (len(k[0]), k[3], k[4]))
    if cap and len(keys) > cap:
        step = (len(keys) - 1) / (cap - 1) if cap > 1 else 0
        keys = [keys[round(i * step)] for i in range(cap)]
    for d in (f"{out}/t", f"{out}/x/t"):
        os.makedirs(d, exist_ok=True)
    sts = states()
    image = the_image(R)
    with open(f"{out}/image.txt", "w", encoding="utf-8") as o:
        o.write(" ".join(str(b) for b in image) + "\n")
    rows = []
    for nid, key in enumerate(keys):
        occ, label, f, parts = seen[key]
        (body, ltypes, sig), (abody, altypes, asig), (bbody, bltypes, bsig) = parts
        ra, rb = key[3], key[4]
        callees = {ra: asig, rb: bsig}
        vals = [[t, x] for t, x, _m in sts]
        starts = [(0, m) for _t, _x, m in sts]
        for d, real in ((f"{out}/t", {ra: (altypes, abody), rb: (bltypes, bbody)}),
                        (f"{out}/x/t", {ra: (bltypes, bbody), rb: (altypes, abody)})):
            with open(f"{d}/w{nid}.wasm", "wb") as o:
                o.write(R.module(sig, ltypes, body, callees, [], vals, image, starts, real=real))
        rows.append([str(nid), "bal", label, str(f), str(ra), str(rb), "1", str(occ), str(len(body)),
                     " ".join(str(b) for b in body)]
                    + [f"0>{t},1>{x}" + (f",-2>{m}" if m else "") for t, x, m in sts])
    for d in (out, f"{out}/x"):
        with open(f"{d}/tests.tsv", "w", encoding="utf-8") as o:
            o.write("".join("\t".join(r) + "\n" for r in rows))
    print(f"modules read: {read}; with a balancing routine the tool's reader guesses: {with_bal}; distinct "
          f"(its bytes, the two rotations' bytes, their indices): {len(seen)}; tests written: {len(rows)}, "
          f"{len(sts)} state(s) each ({len(TABLES) * len(NODES) * len(MEMS)} in the patterned memories: tables "
          f"{list(TABLES)}, nodes {NODES[0]}..{NODES[-1]}, memories {MEMS[0]}..{MEMS[-1]}; "
          f"{len(ITABLES) * len(INODES)} in the image: tables {ITABLES[0]}..{ITABLES[-1]} by 128, nodes "
          f"{INODES[0]}..{INODES[-1]})")
    for r in rows:
        print(f"   test {r[0]}: {r[2]} function {r[3]} (rotations {r[4]} and {r[5]}); its body {r[8]} byte(s); "
              f"that body ships in {r[7]} module(s) of those read")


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
    img = open(f"{out}/image.txt", encoding="utf-8").read().split()
    with open(f"{gdir}/index.tsv", "w", encoding="utf-8") as idx:
        for line in open(f"{out}/tests.tsv", encoding="utf-8"):
            t = line.rstrip("\n").split("\t")
            nid, label, f, ra, rb, body, sts = t[0], t[2], t[3], t[4], t[5], t[9], t[10:]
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
            idx.write(f"BF_{nid}\t{label}\t{f}\t{ra}\t{rb}\t{len(cases)}\t{left['trap']}\t{left['error']}\n")
            with open(f"{gdir}/BF_{nid}.v", "w", encoding="utf-8") as o:
                o.write("From Stdlib Require Import ZArith List Bool.\n"
                        "From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardWasmRef GuardWasmRefDiff "
                        "GuardPartBalDiff.\nImport ListNotations.\nOpen Scope Z_scope.\n")
                o.write(f"Definition IMG : list Z := [{'; '.join(img)}].\n")
                o.write(f"Definition BODY : list Z := [{'; '.join(body.split())}].\n")
                o.write("Definition CASES : list (list (Z * Z)) := "
                        + ("[" + ";\n  ".join(cases) + "]" if cases else "(@nil (list (Z * Z)))") + ".\n")
                o.write("Definition ENGINE : list (option Z) := "
                        + ("[" + "; ".join(eng) + "]" if eng else "(@nil (option Z))") + ".\n")
                o.write("Definition SWAPPED : list (option Z) := "
                        + ("[" + "; ".join(swp) + "]" if swp else "(@nil (option Z))") + ".\n")
                o.write(f"Definition GOT : list (option Z) := Eval vm_compute in (followed_all {FUEL} IMG BODY {ra} {rb} CASES).\n")
                o.write("Definition WAYS : list Z := Eval vm_compute in (paths_all IMG CASES).\n")
                o.write(f"Eval vm_compute in (3001, bal_is BODY {ra} {rb}).\n")
                o.write("Eval vm_compute in (3002, differ GOT ENGINE).\n")
                o.write("Eval vm_compute in (3003, [count_way 0 WAYS; count_way 1 WAYS; count_way 2 WAYS; "
                        "count_way 3 WAYS; count_way 4 WAYS]).\n")
                o.write("Eval vm_compute in (3004, [differ_on [0] WAYS GOT SWAPPED; "
                        "differ_on [1; 2; 3; 4] WAYS GOT SWAPPED]).\n")
                # The statement names the computation itself, not the list printed above: closing it, the
                # kernel runs the routine from every state again and compares.
                o.write(f"Example the_followed_run_ends_as_the_engines : bal_is BODY {ra} {rb} "
                        f"&& same (followed_all {FUEL} IMG BODY {ra} {rb} CASES) ENGINE = true.\n"
                        "Proof. vm_cast_no_check (@eq_refl bool true). Qed.\n")
    print(f"statements written: {sum(1 for _ in open(f'{gdir}/index.tsv', encoding='utf-8'))}")


def verdict(out, gdir, engine):
    tot = collections.Counter()
    bad = 0
    for line in open(f"{gdir}/index.tsv", encoding="utf-8"):
        goal, label, f, ra, rb, n, traps, errors = line.rstrip("\n").split("\t")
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
        is_ = re.search(r"=\(3001,(true|false)\)", text)
        dif = re.search(r"=\(3002,(-?\d+)\)", text)
        ways = re.search(r"=\(3003,\[([^\]]*)\]\)", text)
        swp = re.search(r"=\(3004,\[([^\]]*)\]\)", text)
        w = [int(v) for v in ways.group(1).split(";")] if ways else []
        sw = [int(v) for v in swp.group(1).split(";")] if swp else []
        ok = rc == "0" and is_ and is_.group(1) == "true" and dif and dif.group(1) == "0" and int(n) > 0
        print(f"   {goal}: {label} function {f} (rotations {ra}, {rb}): "
              + ("the statement compiles" if rc == "0" else f"THE STATEMENT DOES NOT COMPILE (exit {rc})")
              + f"; the routine up to start bytes: {is_.group(1) if is_ else '?'}; states {n}, differing from the "
              f"engine {dif.group(1) if dif else '?'}; ways (none, left one, left two, right one, right two): {w}; "
              f"with the rotations exchanged the engine differs in {sw[0] if sw else '?'} of the states that do "
              f"not rotate and {sw[1] if len(sw) > 1 else '?'} of those that do")
        if ok:
            tot["agree"] += 1
            for i, v in enumerate(w):
                tot[("way", i)] += v
            tot["swap still"] += sw[0] if sw else 0
            tot["swap turn"] += sw[1] if len(sw) > 1 else 0
        else:
            bad += 1
    turn = sum(tot[("way", i)] for i in range(1, 5))
    print(f"== {engine}: the run with the oracle written down, against the engine's run of the routine with the "
          f"two rotations' own bytes")
    print(f"   tests {tot['tests']}; in agreement (every state's number the engine's) {tot['agree']}; states compared "
          f"{tot['states']}; states the engine trapped in {tot['trap']}, did not answer {tot['error']}")
    print(f"   the ways the states compared go: no rotation {tot[('way', 0)]}; left, one {tot[('way', 1)]}; left, two "
          f"{tot[('way', 2)]}; right, one {tot[('way', 3)]}; right, two {tot[('way', 4)]}")
    print(f"   the control (the two rotations exchanged in the engine's module): the engine's number is another in "
          f"{tot['swap turn']} of the {turn} state(s) that rotate, and in {tot['swap still']} of the "
          f"{tot[('way', 0)]} that do not")
    if bad or tot["tests"] == 0 or tot["states"] == 0:
        print(f"   NOT IN AGREEMENT: {bad} test(s)")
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
