#!/usr/bin/env python3
"""A control of proofs/GuardProv.v's listing: push accesses the kernel listed past what their
sources allow, and see that it lists them no more.

An access is listed when it reaches no further than EVERY one of its sources allows
(`reach_of`: twelve bytes past a parameter or an allocation of unknown size, twelve and n past
an allocation of the constant size n, the heap's start past nothing for a constant below it).
With the offset 127 an access of any width reaches 128 bytes at least: it must be listed no
more whenever one of its sources allows less than 128.

  prov_control.py tail <PV file>                  append the listings the control reads
  prov_control.py read <PV log>                   -> (reach: {(f, byte): the least any source
                                                     allows}, sized: {(f, byte)}, all: {(f, byte)})
  prov_control.py mutate <tools dir> <module.wasm> <PV log> <out.wasm>
        every OTHER listed access one of whose sources allows less than 128 bytes, and whose
        offset is one byte, gets the offset 127 (the rest are left, and must stay listed).
        Prints the targets (`TARGET f byte least-reach offset S|O`: S when every source is an
        allocation of a known size, O otherwise).
  prov_control.py judge <PV log before> <targets file> <PV log after>
"""
import re, sys

ALL, REACH = 999999999, 1000000000
TAIL = """
Definition ctl_least (l : list src) : Z :=
  fold_right (fun r a => match reach_of %(hp)s r with Some z => Z.min z a | None => a end) 99999999 l.
Definition ctl_reach (asks : list ask) : list (Z * Z * Z) :=
  flat_map (fun a : ask => map (fun w => (fst (fst a), fst (fst w), 1000000000 + ctl_least (snd w)))
                               (filter (fun w => negb (none_of w)) (snd a))) asks.
Definition ctl_sized (asks : list ask) : list (Z * Z * Z) :=
  flat_map (fun a : ask => map (fun w => (fst (fst a), fst (fst w), 0))
                               (filter (fun w => negb (none_of w) && forallb is_sized (snd w)) (snd a))) asks.
Definition ctl_all (asks : list ask) : list (Z * Z * Z) :=
  flat_map (fun a : ask => map (fun w => (fst (fst a), fst (fst w), 999999999)) (snd a)) asks.
Eval vm_compute in (ctl_reach ASKS).
Eval vm_compute in (ctl_sized ASKS).
Eval vm_compute in (ctl_all ASKS).
"""
TRIPLE = re.compile(r"\((\d+),(\d+),(\d+)\)")
# the heap's start the statement was checked with: `all_ok wasm <alloc> <loop bound> <hp> Sm ASKS`
CHECKED = re.compile(r"all_ok\s+wasm\s+\(?(-?\d+)\)?\s+\(?(\d+)\)?\s+\(?(-?\d+)\)?\s+Sm\s+ASKS")


def read(log):
    text = "".join(open(log, encoding="utf-8", errors="replace").read().split())
    reach, sized, every = {}, set(), set()
    for f, p, n in TRIPLE.findall(text):
        key, n = (int(f), int(p)), int(n)
        if n == ALL:
            every.add(key)
        elif n >= REACH:
            reach[key] = n - REACH
        elif n == 0:
            sized.add(key)
    return reach, sized, every


def main():
    mode = sys.argv[1]
    if mode == "tail":
        text = open(sys.argv[2], encoding="utf-8").read()
        m = CHECKED.search(text)
        if m is None:
            sys.exit("no checked statement in " + sys.argv[2])
        hp = int(m.group(3))
        open(sys.argv[2], "a", encoding="utf-8").write(TAIL % {"hp": "(%d)" % hp})
    elif mode == "read":
        reach, sized, every = read(sys.argv[2])
        print(len(reach), len(sized), len(every))
    elif mode == "mutate":
        sys.path.insert(0, sys.argv[2])
        import wasm_read as W
        wasm, log, out = sys.argv[3:6]
        m = W.Module(wasm)
        reach, sized, _ = read(log)
        b = bytearray(m.bytes)
        done = []
        for (f, p), least in sorted(reach.items()):
            k = f - m.nimp
            if least >= 128 or not (0 <= k < len(m.bodies)):
                continue
            # every other one: the rest stay as they were, and must stay listed (a listing that
            # dropped everything of a changed module would otherwise pass)
            if (f * 31 + p) % 2:
                continue
            ins = W.instructions(m, k)
            base = ins[0].at
            x = next((x for x in ins if x.at == base + p), None)
            if x is None or not isinstance(x.imm, int) or x.imm >= 127:
                continue
            # opcode, alignment (one byte under 128), offset (one byte under 128)
            at = x.at + 1
            if b[at] >= 0x80 or b[at + 1] >= 0x80 or b[at + 1] != x.imm or x.end != at + 2:
                continue
            b[at + 1] = 127
            done.append((f, p, least, x.imm, "S" if (f, p) in sized else "O"))
        open(out, "wb").write(bytes(b))
        for t in done:
            print("TARGET %d %d %d %d %s" % t)
    elif mode == "judge":
        _, _, before_all = read(sys.argv[2])
        lines = [l.split() for l in open(sys.argv[3], encoding="utf-8") if l.startswith("TARGET ")]
        targets = [(int(t[1]), int(t[2])) for t in lines]
        kind = {(int(t[1]), int(t[2])): (t[5] if len(t) > 5 else "S") for t in lines}
        _, _, after_all = read(sys.argv[4])
        still = [t for t in targets if t in after_all]
        others_before = before_all - set(targets)
        lost = others_before - after_all
        ns = sum(1 for t in targets if kind[t] == "S")
        print(f"CONTROL targets {len(targets)} still-listed {len(still)} others-before {len(others_before)} "
              f"others-lost {len(lost)} listed-after {len(after_all)} sized-targets {ns} other-targets {len(targets) - ns}")
        for t in still[:5]:
            print("   STILL LISTED", t, kind[t])


if __name__ == "__main__":
    main()
