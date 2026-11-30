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

Two more controls of the same listing:

  prov_control.py old <PV file of the unchanged module> <PV file of the changed module> <out.v>
        the lists the kernel made of the UNCHANGED module (`Sm`, `ASKS`), checked of the
        CHANGED module's bytes: writes a file that prints `(7777, all_ok <changed> ... Sm ASKS)`.
        It must print `false` whenever an access was pushed out: the check reads the module,
        not the proposer.
  prov_control.py shrink <tools dir> <module.wasm> <PV log> <allocator's index> <out.wasm>
        a listed access EVERY source of which is an allocation of a known size, whose address
        is `local.get x` just before it (before its one-instruction value, for a store), `x`
        being assigned ONCE in the function, by `i32.const n; call <allocator>; local.set|tee x`:
        that `n` gets a smaller constant of the same length in bytes (0 for 1 to 63, 64 for 65
        to 8191) when the access's offset is at or past twelve and the smaller size. Prints the
        targets (`TARGET f byte least-reach offset S`). Each must be listed no more: the block
        it reads or writes now ends before it.
  prov_control.py judge-shrink <targets file> <PV log after>
  prov_control.py swap <tools dir> <module.wasm> <PV log> <allocator's index> <out.wasm>
        the same accesses (every source an allocation of a known size, the address `local.get x`,
        `x` assigned once, by an allocation) get ANOTHER local for their address: an i32
        parameter the function never assigns. What the parameter held allows twelve bytes, so
        an access at offset 12 or more must be listed no more (`TARGET f byte least-reach offset
        OUT`), and one at offset 4 or less must stay listed, with a parameter and no allocation
        for its source (`... IN`).
  prov_control.py judge-swap <targets file> <PV log after>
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
    elif mode == "old":
        ta = open(sys.argv[2], encoding="utf-8").read()
        tb = open(sys.argv[3], encoding="utf-8").read()
        said = re.search(r"Example ok : all_ok wasm (.*?) Sm ASKS = true\.", ta)
        if said is None:
            sys.exit("no checked statement in " + sys.argv[2])
        changed = [l for l in tb.splitlines() if re.match(r"Definition wasm(_\d+)? : list Z :=", l)]
        if not changed:
            sys.exit("no module bytes in " + sys.argv[3])
        with open(sys.argv[4], "w", encoding="utf-8") as o:
            o.write(ta[:said.start()])
            o.write("\n".join(re.sub(r"\bwasm(_\d+)?\b", lambda g: "x" + g.group(0), l) for l in changed) + "\n")
            o.write(f"Eval vm_compute in (7777, all_ok xwasm {said.group(1)} Sm ASKS).\n")
            o.write(f"Eval vm_compute in (7778, all_ok wasm {said.group(1)} Sm ASKS).\n")
    elif mode == "alloc":
        m = CHECKED.search(open(sys.argv[2], encoding="utf-8").read())
        if m is None:
            sys.exit("no checked statement in " + sys.argv[2])
        print(int(m.group(1)))
    elif mode == "shrink":
        sys.path.insert(0, sys.argv[2])
        import wasm_read as W
        wasm, log, alloc, out = sys.argv[3], sys.argv[4], int(sys.argv[5]), sys.argv[6]
        m = W.Module(wasm)
        reach, sized, _ = read(log)
        b = bytearray(m.bytes)
        by_fn = {}
        for (f, p) in sized:
            if (f, p) in reach:
                by_fn.setdefault(f, []).append(p)
        done, sites = [], set()
        for f, ps in sorted(by_fn.items()):
            k = f - m.nimp
            if not (0 <= k < len(m.bodies)):
                continue
            try:
                ins = W.instructions(m, k)
            except (W.Unread, IndexError):
                continue
            writes = {}
            for x in ins:
                if x.op in (0x21, 0x22):
                    writes[x.imm] = writes.get(x.imm, 0) + 1
            # local -> (the constant's instruction, the size after): `i32.const n; call <allocator>;
            # local.set|tee x`, the only assignment of x in the function
            block = {}
            for c, call, st in zip(ins, ins[1:], ins[2:]):
                if not (c.op == 0x41 and call.op == 0x10 and call.imm == alloc and st.op in (0x21, 0x22)
                        and writes.get(st.imm) == 1 and isinstance(c.imm, int)):
                    continue
                width = c.end - c.at - 1
                if width == 1 and 1 <= c.imm <= 63:
                    block[st.imm] = (c, 0)
                elif width == 2 and 65 <= c.imm <= 8191:
                    block[st.imm] = (c, 64)
            at = {x.at - ins[0].at: j for j, x in enumerate(ins)}
            for p in sorted(ps):
                j = at.get(p)
                if j is None or not isinstance(ins[j].imm, int):
                    continue
                x = ins[j]
                if 0x28 <= x.op <= 0x35 and j >= 1:
                    addr = ins[j - 1]
                elif 0x36 <= x.op <= 0x3E and j >= 2 and ins[j - 1].op in (0x20, 0x41, 0x42, 0x43, 0x44):
                    addr = ins[j - 2]
                else:
                    continue
                if addr.op != 0x20 or addr.imm not in block:
                    continue
                c, after = block[addr.imm]
                if x.imm < 12 + after:
                    continue
                sites.add((c.at, after))
                done.append((f, p, reach[(f, p)], x.imm))
        for at_, after in sites:
            if after == 0:
                b[at_ + 1] = 0x00
            else:
                b[at_ + 1], b[at_ + 2] = 0xC0, 0x00
        open(out, "wb").write(bytes(b))
        print(f"SHRUNK {len(sites)}")
        for t in done:
            print("TARGET %d %d %d %d S" % t)
    elif mode == "swap":
        sys.path.insert(0, sys.argv[2])
        import wasm_read as W
        wasm, log, alloc, out = sys.argv[3], sys.argv[4], int(sys.argv[5]), sys.argv[6]
        m = W.Module(wasm)
        reach, sized, _ = read(log)
        b = bytearray(m.bytes)
        by_fn = {}
        for (f, p) in sized:
            if (f, p) in reach:
                by_fn.setdefault(f, []).append(p)
        done = []
        for f, ps in sorted(by_fn.items()):
            k = f - m.nimp
            if not (0 <= k < len(m.bodies)):
                continue
            try:
                ins = W.instructions(m, k)
            except (W.Unread, IndexError):
                continue
            params = list(m.sig(f)[0])
            writes = {}
            for x in ins:
                if x.op in (0x21, 0x22):
                    writes[x.imm] = writes.get(x.imm, 0) + 1
            quiet = [j for j, t in enumerate(params) if t == 0x7F and j not in writes and j < 128]
            if not quiet:
                continue
            block = {st.imm for c, call, st in zip(ins, ins[1:], ins[2:])
                     if c.op == 0x41 and call.op == 0x10 and call.imm == alloc and st.op in (0x21, 0x22)
                     and writes.get(st.imm) == 1 and st.imm >= len(params)}
            at = {x.at - ins[0].at: j for j, x in enumerate(ins)}
            for p in sorted(ps):
                j = at.get(p)
                if j is None or not isinstance(ins[j].imm, int):
                    continue
                x = ins[j]
                if 0x28 <= x.op <= 0x35 and j >= 1:
                    addr = ins[j - 1]
                elif 0x36 <= x.op <= 0x3E and j >= 2 and ins[j - 1].op in (0x20, 0x41, 0x42, 0x43, 0x44):
                    addr = ins[j - 2]
                else:
                    continue
                if addr.op != 0x20 or addr.imm not in block or addr.end - addr.at != 2:
                    continue
                if 5 <= x.imm <= 11:
                    continue
                b[addr.at + 1] = quiet[0]
                done.append((f, p, reach[(f, p)], x.imm, "OUT" if x.imm >= 12 else "IN"))
        open(out, "wb").write(bytes(b))
        for t in done:
            print("TARGET %d %d %d %d %s" % t)
    elif mode == "judge-swap":
        lines = [l.split() for l in open(sys.argv[2], encoding="utf-8") if l.startswith("TARGET ")]
        outs = [(int(t[1]), int(t[2])) for t in lines if t[5] == "OUT"]
        ins_ = [(int(t[1]), int(t[2])) for t in lines if t[5] == "IN"]
        after_reach, after_sized, after_all = read(sys.argv[3])
        still = [t for t in outs if t in after_all]
        lost = [t for t in ins_ if t not in after_all]
        as_block = [t for t in ins_ if t in after_sized]
        print(f"SWAP out {len(outs)} still-listed {len(still)} in {len(ins_)} lost {len(lost)} still-an-allocation {len(as_block)}")
        for t in still[:5]:
            print("   STILL LISTED", t)
    elif mode == "judge-shrink":
        lines = [l.split() for l in open(sys.argv[2], encoding="utf-8") if l.startswith("TARGET ")]
        targets = [(int(t[1]), int(t[2])) for t in lines]
        _, _, after_all = read(sys.argv[3])
        still = [t for t in targets if t in after_all]
        print(f"SHRINK targets {len(targets)} still-listed {len(still)}")
        for t in still[:5]:
            print("   STILL LISTED", t)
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
