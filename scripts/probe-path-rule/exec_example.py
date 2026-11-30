#!/usr/bin/env python3
"""Run the two functions of proofs/GuardExecExample.v in an engine, as ONE module, and put the
memory the engine leaves to the kernel.

  exec_example.py <out dir> <compiled proofs dir>

proofs/GuardExecExample.v shows an execution through a call (GuardCompose.v's `exec`): function 2
pushes 100 and calls function 1, which stores 7 at the address it is given. The kernel runs each
function's tree by itself and joins them the way `exec` says: the callee entered with the
caller's memory and argument, the caller going on with the memory the callee's run ended in.

Here an engine runs the same bytes with the call a real call:

  function 0   () -> ()      nothing (so that the two below have the indices their bytes name)
  function 1   (i32) -> ()   GuardExecExample.v's `callee_bytes`
  function 2   () -> ()      GuardExecExample.v's `caller_bytes`
  function 3   () -> i64     calls function 2, then folds every byte of the one page of memory
                             into one number: h := (65537 * h + byte) mod 2^63, from address 0

and the kernel is asked (X.v) whether the memory its joined run ends in folds to the engine's
number. Two controls:

  - in X.v, the caller's run with a call that leaves memory as it found it (the callee not
    joined) folds to another number: the engine's number is the callee's store;
  - C.v asks the same question as X.v with the number the engine leaves when the callee stores
    8 instead of 7. It must NOT compile.

Prints what the engine returned and what the kernel answered; exits 0 only when X.v compiles,
C.v does not, and the engine has 7 in the word at 100.

Needs node and coqc (COQC names another command).
"""
import os
import subprocess
import sys

CALLEE = [32, 0, 65, 7, 54, 2, 0, 11]
CALLER = [65, 228, 0, 16, 1, 11]
MASK = (1 << 63) - 1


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


def section(i, body):
    return bytes([i]) + uleb(len(body)) + body


def module(callee):
    fold = b"\x10\x02"                                           # call the caller
    fold += b"\x03\x40"                                          # loop
    fold += b"\x20\x00" + b"\x42" + sleb(65537) + b"\x7E"        #   h * 65537
    fold += b"\x20\x01" + b"\x31\x00\x00" + b"\x7C"              #   + the byte at a
    fold += b"\x42" + sleb(MASK) + b"\x83" + b"\x21\x00"         #   mod 2^63
    fold += b"\x20\x01\x41\x01\x6A\x22\x01" + b"\x41" + sleb(65536) + b"\x49\x0D\x00"
    fold += b"\x0B" + b"\x20\x00" + b"\x0B"
    codes = [b"\x00\x0B", b"\x00" + bytes(callee), b"\x00" + bytes(CALLER), b"\x02\x01\x7E\x01\x7F" + fold]
    mod = b"\x00asm\x01\x00\x00\x00"
    mod += section(1, vec([b"\x60\x00\x00", b"\x60\x01\x7F\x00", b"\x60\x00\x01\x7E"]))
    mod += section(3, vec([b"\x00", b"\x01", b"\x00", b"\x02"]))
    mod += section(5, vec([b"\x01\x01\x01"]))
    mod += section(7, vec([uleb(3) + b"run" + b"\x00\x03", uleb(3) + b"mem" + b"\x02\x00"]))
    mod += section(10, vec([uleb(len(c)) + c for c in codes]))
    return mod


JS = """const fs = require("fs");
const i = new WebAssembly.Instance(new WebAssembly.Module(fs.readFileSync(process.argv[2])), {});
const n = BigInt.asUintN(64, i.exports.run());
console.log(n.toString() + " " + new Uint32Array(i.exports.mem.buffer, 100, 1)[0]);
"""

HEAD = ("From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardWasmRef GuardExecExample.\n"
        "From Stdlib Require Import ZArith List.\nImport ListNotations.\nOpen Scope Z_scope.\n\n"
        "Fixpoint fold_mem (n : nat) (m : Z -> Z) (a h : Z) : Z :=\n"
        "  match n with\n  | O => h\n"
        f"  | S n' => fold_mem n' m (a + 1) (Z.land (65537 * h + m a) {MASK})\n  end.\n\n"
        "Definition folded (r : trace * outcome) : Z :=\n"
        "  match snd r with ONext sf => fold_mem (Z.to_nat 65536) (cmem sf) 0 0 | _ => -1 end.\n\n")


def main():
    out, proofs = sys.argv[1], os.path.abspath(sys.argv[2])
    os.makedirs(out, exist_ok=True)
    if open(f"{proofs}/GuardExecExample.v", encoding="utf-8").read().count("[ 32; 0; 65; 7; 54; 2; 0; 11 ]") != 1:
        sys.exit("GuardExecExample.v's callee_bytes are not the bytes written here")
    with open(f"{out}/run.js", "w", encoding="utf-8") as f:
        f.write(JS)
    got = {}
    for name, callee in (("as-it-is", CALLEE), ("stores-8", CALLEE[:3] + [8] + CALLEE[4:])):
        with open(f"{out}/{name}.wasm", "wb") as f:
            f.write(module(callee))
        r = subprocess.run(["node", f"{out}/run.js", f"{out}/{name}.wasm"], capture_output=True, text=True, timeout=120)
        if r.returncode != 0:
            sys.exit(f"node failed on {name}: {r.stderr.strip()[:300]}")
        number, word = r.stdout.split()
        got[name] = (int(number), int(word))
        print(f"the engine, the module {name}: the page folds to {number}; the word at 100 is {word}")
    n, n8 = got["as-it-is"][0], got["stores-8"][0]
    with open(f"{out}/X.v", "w", encoding="utf-8") as f:
        f.write(HEAD
                + f"Example the_engine_leaves_the_same_memory : folded caller_run = {n}.\n"
                + "Proof. vm_compute. reflexivity. Qed.\n\n"
                + "(* The caller's run with a call that leaves memory as it found it. *)\n"
                + "Definition not_joined : orc := mkO (fun _ => zero_mem) (fun _ _ => 0) (fun _ _ => 0).\n\n"
                + "Example without_the_callee_the_number_is_another :\n"
                + f"  folded (run ex_uo ex_bo not_joined 10 caller_tree caller_start) = 0 /\\ 0 <> {n}.\n"
                + "Proof. split; [vm_compute; reflexivity | discriminate]. Qed.\n")
    with open(f"{out}/C.v", "w", encoding="utf-8") as f:
        f.write(HEAD + f"Example the_engine_leaves_the_same_memory : folded caller_run = {n8}.\n"
                + "Proof. vm_compute. reflexivity. Qed.\n")
    coqc = os.environ.get("COQC", "coqc")
    rc = {}
    for name in ("X", "C"):
        r = subprocess.run([coqc, "-Q", proofs, "AlmideTrust", f"{name}.v"], cwd=out, capture_output=True, text=True, timeout=1800)
        rc[name] = r.returncode
        with open(f"{out}/{name}.log", "w", encoding="utf-8") as f:
            f.write(r.stdout + r.stderr)
    print("the kernel, asked whether the memory its joined run ends in folds to the engine's number: "
          + ("yes" if rc["X"] == 0 else "NO (X.v does not compile)"))
    print("the kernel, asked the same with the number of the module whose callee stores 8: "
          + ("refused" if rc["C"] != 0 else "ACCEPTED (C.v compiles)"))
    ok = rc["X"] == 0 and rc["C"] != 0 and got["as-it-is"][1] == 7 and n != n8
    print("VERDICT exec example: " + ("the engine and the kernel's joined run leave the same memory; the control is refused"
                                      if ok else "NOT as expected"))
    sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()
