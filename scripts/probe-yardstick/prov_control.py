#!/usr/bin/env python3
"""Drafting control for proofs/GuardProv.v's sized listing (local kernel): push accesses the
kernel listed as inside an allocation of a known size past that size, and see that it lists them
no more.

  prov_control.py tail <PV file>                  append the two listings the control reads
  prov_control.py read <PV log>                   -> (sized: {(f, byte): largest size}, all: {(f, byte)})
  prov_control.py mutate <tools dir> <module.wasm> <PV log> <out.wasm>
        every access listed as sized, whose offset is one byte and whose sizes are all under 100,
        gets the offset 127 (past twelve and the size, whatever its width). Prints the targets.
  prov_control.py judge <PV log before> <targets file> <PV log after>
"""
import re, sys

TAIL = """
Definition smax (l : list src) : Z := fold_right (fun r a => match r with SSized n => Z.max n a | _ => a end) 0 l.
Definition flat_sized (asks : list ask) : list (Z * Z * Z) :=
  flat_map (fun a : ask => map (fun w => (fst (fst a), fst (fst w), smax (snd w)))
                               (filter (fun w => negb (none_of w) && forallb is_sized (snd w)) (snd a))) asks.
Definition flat_all (asks : list ask) : list (Z * Z * Z) :=
  flat_map (fun a : ask => map (fun w => (fst (fst a), fst (fst w), 999999999)) (snd a)) asks.
Eval vm_compute in (flat_sized ASKS).
Eval vm_compute in (flat_all ASKS).
"""
TRIPLE = re.compile(r"\((\d+),(\d+),(\d+)\)")


def read(log):
    text = "".join(open(log, encoding="utf-8", errors="replace").read().split())
    sized, every = {}, set()
    for f, p, n in TRIPLE.findall(text):
        if n == "999999999":
            every.add((int(f), int(p)))
        else:
            sized[(int(f), int(p))] = int(n)
    return sized, every


def main():
    mode = sys.argv[1]
    if mode == "tail":
        open(sys.argv[2], "a", encoding="utf-8").write(TAIL)
    elif mode == "mutate":
        sys.path.insert(0, sys.argv[2])
        import wasm_read as W
        wasm, log, out = sys.argv[3:6]
        m = W.Module(wasm)
        sized, _ = read(log)
        b = bytearray(m.bytes)
        done = []
        for (f, p), n in sorted(sized.items()):
            k = f - m.nimp
            if n >= 100 or not (0 <= k < len(m.bodies)):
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
            done.append((f, p, n, x.imm))
        open(out, "wb").write(bytes(b))
        for t in done:
            print("TARGET %d %d %d %d" % t)
    elif mode == "judge":
        before_s, before_all = read(sys.argv[2])
        targets = [tuple(int(x) for x in l.split()[1:3]) for l in open(sys.argv[3], encoding="utf-8") if l.startswith("TARGET ")]
        after_s, after_all = read(sys.argv[4])
        still = [t for t in targets if t in after_all]
        others_before = before_all - set(targets)
        lost = others_before - after_all
        print(f"CONTROL targets {len(targets)} still-listed {len(still)} others-before {len(others_before)} others-lost {len(lost)} listed-after {len(after_all)}")
        for t in still[:5]:
            print("   STILL LISTED", t, "sized" if t in after_s else "not sized")


if __name__ == "__main__":
    main()
