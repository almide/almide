# Memory Safety: What Is Proven and What Is Trusted

<p align="center">
  <a href="MEMORY-SAFETY.md"><img alt="English" src="https://img.shields.io/badge/English-24292f?style=flat-square"></a>
  <a href="MEMORY-SAFETY.ja.md"><img alt="日本語" src="https://img.shields.io/badge/%E6%97%A5%E6%9C%AC%E8%AA%9E-d0d7de?style=flat-square"></a>
  <a href="MEMORY-SAFETY.zh-CN.md"><img alt="简体中文" src="https://img.shields.io/badge/%E7%AE%80%E4%BD%93%E4%B8%AD%E6%96%87-d0d7de?style=flat-square"></a>
</p>

In Almide you write no ownership annotations, no lifetimes and no `free`. The compiler decides where memory is allocated, when it is shared and when it is freed. No garbage collector runs either.

If the compiler makes these decisions, you will want to know how far you can trust them. This page tells you that, openly.

Here are the six key points.

- What "memory safe" means is written in one place, as four conditions, and a machine checks it ([`proofs/MemorySafe.v`](../../proofs/MemorySafe.v)).
- The checker that does the checking is proven correct. Every time you build Wasm, the compiler emits a certificate, and this checker checks it before the file is written. The checker does not trust the compiler.
- For common shapes of code, a proof checks the finished Wasm directly. In that case no certificate is used.
- That the certificate matches the bytes of the Wasm we actually ship is still partly trusted. The theorem "Wasm that the checker accepts is memory safe" is not proven yet.
- Memory safety is not the same as getting the right answer. A program that passes the checks can still compute the wrong value. We check that with other tools (the [cross-target contract ledger](../contracts/README.md) and checks that compare outputs).
- A reference cycle is a leak, and the four conditions do not cover leaks. The language keeps closures from forming one: a closure may not capture a `var` that can hold a function ([E141](../diagnostics/E141.md)).

The numbers on this page come from the CI record (run 48480228753) on `bffddf430` (the change that moves Nautra's Rust into Almide) on December 10, 2026. CI prints the latest numbers on every run.

<a id="contents"></a>

## Contents

- [The four conditions](#the-four-conditions)
- [Three words: proven, checked per build, trusted](#three-words-proven-checked-per-build-trusted)
- [At a glance](#at-a-glance)
- [How a Wasm build is checked](#how-each-target-is-covered)
- [Native (Rust) builds](#native-rust)
- [Testing that the checks really fail](#the-drills-that-re-inject-bugs)
- [What is still open](#what-is-still-open)
- [Each condition in detail](#the-gap-table-2026-11-30-4011)
- [Where this started](#where-this-started)

<a id="the-four-conditions"></a>

## The four conditions

Think of the memory events while a program runs (allocate, write, read, increase or decrease a reference count), listed in the order they happen. Each event says which chunk of memory (block) it is about. If all four of the following hold, the program is memory safe.

| Condition | Meaning |
|---|---|
| Spatial | Reads and writes happen only inside a live block. |
| Temporal | Nothing touches a freed block. No allocation hands out a block that is still in use. |
| Initialization | Every byte that is read has been written at least once since the block was allocated. |
| Type | A block is read and written in the same shape it was allocated with. |

The checker for this event list is proven to have no misses and no errors for this definition (sound and complete).

<a id="three-words-proven-checked-per-build-trusted"></a>

## Three words: proven, checked per build, trusted

Every claim on this page carries one of these words.

- Proven: there is a theorem, proven in the Rocq theorem prover (in some places Lean) and checked by a machine.
- Checked per build: on every build, a check looks at the Wasm produced or at its certificate. Some of these run inside `almide build`, and some run in CI on the test programs. Each item says which.
- Trusted: nothing checks it. We list it so that you know there is a gap there.

<a id="at-a-glance"></a>

## At a glance

| Condition | Wasm | Native (Rust) | The language itself |
|---|---|---|---|
| Spatial | Proven, checked per build. Three common shapes proven directly from the bytes | Trusted (Rust's bounds checks). Miri and AddressSanitizer every night | Proven for a small core |
| Temporal | Proven, checked per build. The runtime's routines proven in the form we ship | Checked per build, for programs whose translation is checked | Proven for a small core |
| Initialization | Proven for the allocations we record | Trusted (Rust's initialization rules) | Proven for a small core |
| Type | Proven for the reads and writes the bounds certificate covers | Trusted (rustc's type checking) | Proven for a small core |

"Proven for a small core" means we prove that a small typed sub-language of Almide meets all four conditions ([`proofs/CoreSafe.v`](../../proofs/CoreSafe.v), `typed_core_memory_safe`, #4014). This core is not yet tied to the compiler's translation.

<a id="how-each-target-is-covered"></a>

<a id="webassembly-the-structural-leg"></a>

## How a Wasm build is checked

```mermaid
flowchart LR
  S[Source] --> C[Compiler<br/>not trusted]
  C --> W[Wasm]
  C --> P[Certificate]
  P --> V[Checker<br/>proven correct]
  W --> A[Byte comparison<br/>CI, no proof]
  P --> A
  W --> K[Rocq proves directly<br/>CI, common shapes only]
```

There are four stages of checking.

1. On every build, the compiler emits a certificate along with the Wasm. The certificate says where memory is allocated, where reference counts go up and down, and where bounds are checked. `almide build` checks this certificate with the proven checker, and if it does not pass, no file is written.
2. In CI, we build 1078 test programs the same way and check that three judges (the extracted checker, Rocq, `almide-verify`) all agree.
3. In CI, a separate check reads the Wasm bytes itself and compares them with the events in the certificate, to see that those events are really in the bytes. This check is an ordinary program with no proof, and it does not run in a user's own build.
4. In CI, for three common shapes of code and for the runtime's four routines (allocate, increase a reference, decrease it, free), Rocq reads the Wasm bytes themselves and proves them safe. No certificate is used.

To re-check one Wasm yourself, use `almide verify app.almd`.

<details>
<summary>Technical details (files, theorems, counts)</summary>

The route that emits Wasm (the structural leg) is now the only one. It became the default in #1599, and the other routes were removed in #2752/#2761 (see [docs/wasm/](../wasm/README.md)). This route records its certificate at the moment it writes the Wasm (#1696, closed). The certificate is made of one record per property (a witness). It records an ownership witness for each frame (one call of a function), the call modes, name totality and capabilities over the stock-WASI bytes we ship, a `bounds` witness for every read and write by index (`xs[i]`) (#4005), an `init` witness for list construction (#4013), and a `fields` witness for record, tuple and variant construction and field reads (#4279).

Here is how it is checked, starting closest to the user's machine.

1. Inside `almide build`: `almide build --target wasm` records the certificate and judges it with the linked `almide-verify` library before writing the file (#4836: no separately installed verifier is needed). If the certificate is rejected, no file is written (`scripts/check-build-certifies.sh`). An INCOMPLETE certificate is rejected the same way. When `--allow-incomplete-verification` is given, though, it prints a warning and records that it passed the build without checking (C-462). To re-check one program with the standalone verifier, run `almide verify app.almd`. It builds the program by the same route, writes the certificate bundle (`crates/almide-wasm/src/witness_bundle.rs`), pins it to the built `app.wasm` by SHA-256, and has `almide-verify` judge it (#4011). It covers supported core Wasm, not components.
2. In CI, on the certified test programs: `proofs/structural-wall.sh` builds all 1078 programs in `crates/almide-wasm/tests/golden/witness-fixtures.txt` by the same route as the product, and pins each shipped file's SHA-256 in its certificate bundle. It then requires the extracted checker, the Rocq kernel and `almide-verify` to give the same verdict on every witness. We do the same for the stdlib's own tests (211 of 249 test files; 10 are declined by this route and run on native, and 28 need the embedded host).
3. In CI, against the bytes: `almide-anchor-check` decodes each shipped module itself (with its own decoder, using no compiler code) and compares the recorded events with the instructions they point to. It covers every located bounds, init and fields event (#4011 (d)) and the reference-count events in the ownership witness. Reference-count events are matched one to one with the `rc_inc` and release calls in the shipped Wasm, and each matched release is checked against that local variable's last read (#4277). This check is unproven code, and it is not linked into `almide` or `almide-verify`. So this comparison does not run in a user's own build (#4849).
4. In CI, from the shipped bytes alone: for three shapes of code, the Rocq kernel reads the module's own bytes and proves, without a certificate, that the reads and writes are safe (details in the [Spatial section](#spatial)). The runtime's four routines (reference counting and memory allocation) are also read out of each shipped module and proven to be the same instruction trees the runtime theorems are about (`proofs/StructuralShipped.v`, `proofs/check-shipped-routines.sh`).
5. Other evidence: output comparison (byte-identical output to native on the `wasm_cross` test programs) and run-time watching (the checked allocator, every night).

</details>

<a id="native-rust"></a>

## Native (Rust) builds

On native, the compiler writes Rust source and rustc compiles it.

- 1081 of the 1083 test programs are translated to Rust by a checked route. We check the certificate on every build, on the intermediate representation (MIR) before translation.
- That rustc compiles correctly is trusted. We check it from the outside by seeing that Wasm and native give the same output.
- Staying inside bounds is left to Rust's own bounds checks. We also run Miri and AddressSanitizer every night.

<details>
<summary>Technical details (files, theorems, counts)</summary>

- Programs that the verified Rust translator (verified renderer) renders are checked per build. That is 1081 of the 1083 programs in `spec/wasm_cross` ([`proofs/native-verified-floor.txt`](../../proofs/native-verified-floor.txt); this number can only go up). `proofs/native-wall.sh` (#4006) judges each one's ownership, native-call and bounds witnesses (19417 on the current run) with the extracted checker, the kernel and `almide-verify`, pinned to the rendered Rust source.
- A program this translator does not render is emitted by the standard codegen and carries no certificate.
- Rust's own ownership machinery carries out the same decisions. The compiler emits Rust written in the ownership style, and every heap value is freed by Rust's drops at the end of scope. That rustc compiles the rendered source faithfully is trusted. The evidence is output comparison (byte-identical to the Wasm output on the test programs that check the contracts).
- Sharing one certified Perceus MIR between both outputs is a task in the [native trust-spine ladder](../roadmap/active/native-trust-spine.md) ([#764](https://github.com/almide/almide/issues/764)).

<a id="the-mir-checker"></a>

About the MIR checker: a checker proven correct in the kernel re-checks the ownership certificate (written in Rocq, with no added axioms, and also re-checked separately by `coqchk`). It checks that the witnessed MIR has balanced reference-count increments and decrements (no double free and no leak within the modeled fragment), that every name refers to a definition, and that capabilities stay within what is declared. Since #2761, no Wasm byte is made from MIR. So these MIR witnesses are judged by `proofs/gate.sh` and `proofs/corpus-wall.sh`, and the native check (native wall) judges the MIR the translator rendered. The WasmEncode / WasmExec / WasmRcDec theorems are about a modeled runtime (that of the old route, no longer used).

The proof is about the balance of increments and decrements, not about the compiler's internals. Which stages are proven and which are trusted, and what each check does and does not check, is mapped in [proven-vs-trusted.md](../contracts/proven-vs-trusted.md). The list of trusted items is [proofs/TRUSTED_BASE.md](../../proofs/TRUSTED_BASE.md).

</details>

<a id="the-drills-that-re-inject-bugs"></a>

## Testing that the checks really fail

A check that never fails may be checking nothing. So every night we put past bugs back into the compiler on purpose and confirm that the checks stop them.

However, since November 9, 2026, this nightly test has kept failing. The bounds, init, fields and byte comparison (anchors) tests pass. In the reference count (rc), native and heap-check tests, 17 patches no longer apply to the current compiler, and those tests stop before the build (being fixed in #4973). Until this is fixed, we cannot re-confirm that these checks stop the bugs.

<details>
<summary>Technical details (files, counts)</summary>

The patches that put known bugs back into the compiler's output stage (the emitter) are applied by `scripts/witness-reinject.sh`, and each must be rejected. The patch counts are anchor 18, bounds 5, init 2, fields 2, rc 23 and native 16, and the nightly `wasm-checked-alloc-nightly` workflow runs them. As of 2026-11-30, this workflow has been failing since 2026-11-09. The fields, bounds, init and anchors drills pass, but 17 patches in the rc, native and heap-check drills no longer apply to the current emitter, so those drills stop before they build anything (#4973, being fixed). Until they pass again, nothing on develop re-confirms that those checkers reject the bugs put back in.

</details>

<a id="what-is-still-open"></a>

## What is still open

The theorem we are aiming for is "Wasm that the checker accepts meets the four conditions." It is not proven yet. Three things remain.

1. Record every place that allocates memory in the certificate. Today we record only the construction of lists, records, tuples and variants. Strings, Option, Result, maps and the runtime's routines are not recorded yet.
2. Give certificates to reads and writes other than `xs[i]` and fields.
3. Prove that what the certificate says matches the actual bytes. Today an unproven program does the comparison. Only for three common shapes does Rocq read the bytes directly.

<details>
<summary>Technical details (theorems, issues)</summary>

Written as a formula, the theorem we are aiming for is "if the per-build checker accepts Wasm `a`, then `a` is `MemorySafe`" (`K(c, a) accepts ⟹ MemorySafe a`). It is not proven yet because no build emits the whole event list. Here is what exists today.

- The Temporal condition is reached by `rc_check_gives_temporal`.
- The Spatial condition is reached within the bounds certificate that the Wasm route emits on every build for every `xs[i]` / `b[i]` read and write ([`proofs/SpatialCert.v`](../../proofs/SpatialCert.v), `accepts_spatial`). #3345 may drop a bounds check, and then too the certificate derives it again.
- Combining the two per-build certificates on one event list gives the Spatial, Temporal and Type conditions. With the construction rule stated as a hypothesis, it gives all four ([`proofs/Certified.v`](../../proofs/Certified.v), `certified_with_bounds_cert`, `certified_memory_safe`). `InitCert.certified_sited_memory_safe` replaces that hypothesis with per-build certificates of the recorded allocation sites.

Here is what remains, in order.

1. Records for every allocation site: today they exist for list literals, ranges, and most blocks of a fixed size (records, tuples, variants, Option and Result blocks, JSON values, closures). Strings and other blocks sized at run time, map storage and the runtime's routines record nothing yet (#4013).
2. Certificates for heap reads and writes outside indexing and fields (#4005).
3. A proof of the link between the recorded events and the instructions in the bytes: on the Wasm route, unproven code (`almide-anchor-check`) checks this link, and for three shapes the kernel reads the bytes itself. On native (#4006), the ownership witness is judged on the MIR the translator rendered, and rustc's compilation of that source stays trusted.

The plan and every remaining gap: #4011.

</details>

<a id="the-gap-table-2026-10-24-4011"></a>

<a id="the-gap-table-2026-11-30-4011"></a>

## Each condition in detail

For each of the four conditions, this section says what goes wrong, what stops it, and what cannot be stopped yet. The evidence is in the folded section under each condition (as of 2026-11-30, #4011).

<a id="spatial"></a>

### Spatial (do not touch outside the bounds)

The problem is reading or writing past the end of a list or block. That can break the value next to it, or reveal a value that should not be visible.

On Wasm, three things stop it.

- Every `xs[i]` bounds check the compiler emits is recorded in the certificate. The proven checker confirms that the check is there for every read and write.
- In CI, a separate check reads the bytes and confirms that each recorded check really is that compare instruction, and that it compares the right index with the right length.
- For three common shapes (a read or write right after the check, a read or write into a block just allocated, and a `for` loop's read), Rocq proves directly from the bytes that the access is inside the block.

Reads and writes that fall under none of the above have no certificate yet. These are Option and Result blocks, the contents of maps, code generated in place for equality comparison and display, and the runtime's routines. Today we rely only on tests and on a mechanism that watches allocations (the checked allocator).

On native, this is left to Rust's own bounds checks (trusted).

<details>
<summary>Technical details (files, theorems, counts)</summary>

Wasm (what we ship)

- Proven (for the certificate): `accepts_spatial` (`proofs/SpatialCert.v`). A program with an accepted bounds witness meets `Spatial` in every run. This holds for any loop count, branch and i64 index, and negative indices are excluded by one unsigned compare (`unsigned_ge_excludes`). `check_bounds_cert_sound` (`proofs/BoundsCert.v`) brings the parser that reads the bytes inside the proof too.
- Checked per build: the `bounds` witness records every `xs[i]` / `b[i]` read and write. It records the check where the compare instruction is emitted, and the access where the read or write instruction is emitted (`crates/almide-wasm/src/witness_bounds.rs`). The extracted checker, the kernel and `almide-verify` judge it. On the test programs, in 523 non-empty witnesses, 2765 reads and 215 writes are judged against 1130 emitted checks and 1414 loop exit tests, and all are accepted.
- Checked per build against the bytes (#4011 (d)): every `c` / `a` / `w` event carries a location in the shipped module. `crates/almide-anchor-check` requires that a `c` be an unsigned compare (or the free-capacity check of a Bytes buffer) that opens an `if` ending in `unreachable`, that an `a` be a read and a `w` be a write, and that each slot's check come before its access in the same function. Every structural-wall Wasm must read ANCHORS OK.
- The compare's operands, checked per build against the bytes (`crates/almide-anchor-check/src/operands.rs`): each located access is held to its slot's check. The index it reads is the one the compare tested. The count is `len / S` of the block it reads or writes, divided by that slot's own size. The access fits within one slot. On every path, the check comes before the access. Neither the index nor the list changes in between (no write other than the list's own copy-on-write judge, no other call that is handed the list, and no write to the word holding the count). The count moved out of the loop and the pointer to the contents are covered too. On the test programs, 2360 checks and 2454 accesses are held to the shipped bytes, including the values each access's check uses.
- A `for` loop's element reads (#4280): the loop's exit test is recorded as event `e` (`PExit`, `SpatialCert.for_loop_reads_spatial`), followed by its read, as `e0 a0`. `almide-anchor-check` holds this to the `i32.ge_u; br_if 1` that leaves the loop, and to the read at `base + cur * S` against `len(base) / S`.
- Three shapes, proven from the shipped bytes alone: here the Rocq kernel decodes the module's own bytes and uses no witness.
  - A compare, the arm that stops on failure, and the access, all in one run with no branches: `window_sound` in `proofs/GuardWindow.v` shows that in every run, including arithmetic wrap-around, the access is inside the block's contents (`proofs/check-shipped-windows.sh`: all 254754 reads and writes of the test programs examined, 375 places proposed, all accepted. This count has a floor).
  - An access into a block the function just allocated at a fixed size: `fresh_sound` in `proofs/GuardFresh.v` shows that the access is inside the block's header area and the requested contents (`proofs/check-shipped-fresh.sh`: 18486 accesses that test no bounds proposed, all accepted, 0 rejected. The kernel rejects a write outside the block).
  - A `for` loop's read behind its exit test: `loop_sound` in `proofs/GuardLoop.v` shows that in every run in which the block's length word still holds the count read before the loop, the read is inside the contents of the block the loop walks over. The kernel also computes whether that holds: the loop does not change memory, or it holds its own share of the block, or it reads the block's local variable nowhere else (`proofs/check-shipped-loops.sh`: of 1692 reads proposed, 1329 accepted because one of the three holds. 337 were shown to be inside the block, but none of the three holds, so it is not known that the length word is kept. For 26, the kernel cannot place them inside the block. The first count has a floor, and the other two have ceilings).
  - That the bytes these three checks judge are the instruction sequence of the function they name is confirmed by a second decoder that re-reads each Wasm. Fake bytes are rejected on every run (`proofs/check-shipped-slices.sh`: this only means two decoders give the same answer; it is not a proof).
- Trusted (not checked): that a located judge call is a copy-on-write judge. That only a call handed a block shrinks it in place. For a `for` loop, that a recorded hold calls `rc_inc`, and that a block with two holders is never resized in place (#4351). Heap reads and writes that neither the bounds witness nor the fields witness records, and that none of the three byte-level shapes covers, have no certificate. These are Option and Result blocks, map slots, the inlined bodies of equality comparison and display, and the runtime's own routines. Their only evidence is C-067's test programs and the checked allocator.

Native (what we ship)

- Trusted (not checked): Rust's own slice bounds checks in the generated code and the runtime. The `unsafe` lines in `runtime/rs` are outside them; they are counted and listed in an allowlist (`scripts/check-runtime-unsafe.sh`, `proofs/runtime-unsafe-allowlist.toml`).
- Run-time watching only: Miri and AddressSanitizer run every night on the test programs (`.github/workflows/miri-nightly.yml`).

The language itself

- Proven (for the typed core): `typed_core_memory_safe` (`proofs/CoreSafe.v`), all four conditions. An out-of-bounds index stops the program (C-067's rule, in the model). Not tied to the compiler's translation.

</details>

<a id="temporal"></a>

### Temporal (do not touch what was freed)

The problem is any of these: using a freed block, freeing twice, or handing a block that is still in use to another use. Each of these can corrupt data or become a hole that attackers use to take over.

On Wasm, three things stop it.

- The certificate records every place where a reference count goes up or down. The proven checker confirms that the counts balance and that nothing is used after it is freed.
- In CI, a separate check matches the recorded events one by one with the actual calls in the bytes. It also confirms that a release comes after that variable's last use.
- For the runtime's four routines (allocate, increase, decrease, free), Rocq reads them out of the shipped Wasm and confirms they are exactly the same as the routines the proofs are about.

What cannot be stopped yet is reading a freed block through a different variable, or through a slot in a container that points to the block without holding its own reference count.

On native, we check per build on the intermediate representation (MIR) before translation to Rust. That rustc keeps that balance when it compiles is trusted.

<details>
<summary>Technical details (files, theorems, counts)</summary>

Wasm (what we ship)

- Proven: `rc_check_gives_temporal` (`proofs/MemorySafe.v`). The guarded reference-count check over each block's event list, together with the fact that the allocator never hands out a block that is still live, gives the whole condition. That the shipped `$alloc` never hands out a live block is shown by `FreeList.alloc_not_live` / `StructuralAlloc.v`.
- The runtime's routines, proven in the form we ship: `proofs/StructuralShipped.v` decodes the shipped forms of `$alloc`, `$dec_flat`, `$free` and `$inc` as the same trees the runtime theorems are about. The decoders accept only the two rewrites made after the emitter: renumbered function and global indices (each read as bound to its role), and the exit call that the stock-WASI pass inserts before every trap (read as part of the trap). The kernel checks this on each Wasm's own bytes (`proofs/check-shipped-routines.sh`: 3919 routines in 1030 modules of the test programs decoded as the proven trees. 48 modules name no routine). What is still trusted here is what the imported `proc_exit` does before the trap that follows it, and that the globals bound to the two roles hold the values the model says.
- Checked per build: the ownership witness of every frame (`crates/almide-wasm/src/witness.rs`, 20487 on the test programs), checked by all three judges. The #3259 certificate, which has a read after free put in on purpose, is rejected on every run.
- Checked per build against the bytes (#4277): `crates/almide-anchor-check` (`src/rc.rs`) holds the recorded reference-count events of each certified frame to the shipped function body.
  - Each acquire, release, rebind, move, share-out and slot consume is one `call` to the `rc_inc` routine or a release routine named in `rcfns`, on the value the event names, matched one to one. A reference-count call that matches no event is rejected (#4278).
  - Every release whose argument is read from a local variable is that variable's last read (`src/rc/after.rs`). Following the function body's control from the call (both arms of an `if`, branch targets, loop back edges), no path reaches a `local.get` of that variable before a write. This catches a release that moved before the variable's last use. The one-to-one matching alone cannot catch this.
  - Every structural-wall Wasm must read RC OK. On the test programs: 21628 frames, 90089 events matched to 83401 calls, and 65991 releases held to their last read. On the stdlib tests: 13477 frames, 102384 events matched to 95408 calls, and 81959 releases held to their last read.
  - Events do not carry their own position in the bytes. The recorder writes events per control path, not at the position of the instruction that performs them (`witness_rc.rs`). So they are matched to the calls rather than located one by one.
- Trusted (not checked): that `rcfns` names every `rc_inc` and release routine. That a located judge call is a copy-on-write judge. Reading a freed block through a different local variable, or through a container slot that points to the block without holding its own reference count (the last-read check follows only the local variable that was released). The parts of the runtime helpers' bodies beyond their checked `rc-sig` signatures. A frame for which no certificate could be made becomes `uncertified`, and structural-wall fails for a listed test program. So programs outside the list have no certificate.

Native (what we ship)

- Checked per build: this covers programs the verified translator renders (`proofs/native-verified-floor.txt`). `proofs/native-wall.sh` takes the ownership witness of every function from the exact MIR the translator rendered (`try_render_rust_source_certified`), pins it to the rendered Rust source by SHA-256, and confirms that the extracted checker, the Rocq kernel and `almide-verify` give the same verdict on every witness (9168 ownership witnesses of 1081 programs accepted).
- Trusted (not checked): that rustc turns the rendered source into machine code while keeping the MIR's balance (`Dup` becomes `.clone()`, and `Drop` disappears into the drop at the end of scope). For programs emitted by the standard codegen, Rust's ownership machinery.

The language itself

- Proven (for the core, as above).

</details>

<a id="initialization"></a>

### Initialization (do not read before writing)

The problem is reading memory that nothing has written yet. A value used earlier can leak, or the behavior becomes unpredictable.

On Wasm, when a list (a literal or a range), record, tuple or variant is constructed, the allocation and every write are recorded in the certificate. The proven checker confirms that every slot has been written, and CI also compares this with the write instructions in the bytes.

Strings, Option, Result, maps and the runtime's routines are not recorded yet.

On native, this is left to Rust's initialization rules (trusted).

<details>
<summary>Technical details (files, theorems, counts)</summary>

Wasm (what we ship)

- Proven (from a per-build certificate): `certified_sited_memory_safe` (`proofs/InitCert.v`). In an event list where every allocation is the range (window) of an accepted allocation site, every read inside a live block reads written bytes (`sited_init`). The windows may be mixed with other blocks' events (`reorder_memory_safe`). `site_window` proves that an accepted allocation site leaves its whole block written.
- Checked per build: the `init` witness records each list literal's allocation and each slot's write, and records each range list as a loop fill (`fill_window`) (`crates/almide-wasm/src/witness_init.rs`). The extracted checker, the kernel and `almide-verify` judge it. On the test programs, all 3900 allocation sites in 663 non-empty witnesses are accepted. The `fields` witness records record, tuple and variant construction and field reads (`proofs/FieldCert.v`): 10382 allocation sites, 18630 field reads and writes and 903 tag reads, over 3269 layouts.
- Checked per build against the bytes (#4011 (d)): `crates/almide-anchor-check` holds each allocation site to the shipped instructions (`i32.const N*W; call $alloc; local.set B`, then each recorded slot is a W-byte write at offset `H + i*W` through `local.get B`, in order, with no unrecorded write into the block). A loop fill is held to its exact countdown. On the test programs, 3869 allocation sites with 9130 writes, and 31 fills, are held to the shipped bytes.
- Trusted (not checked): that `$alloc` is the function named in the anchor file and that it writes the block's header area. The representation of values. Every allocation site the witnesses do not record (strings, Option and Result blocks, maps, the runtime's routines). So the hypothesis `sited` about the whole event list holds only for runs in which every allocation happens at a recorded site.
- Run-time watching: the checked allocator fills freed blocks with broken values (`scripts/wasm-checked-alloc.sh`, every night).

Native (what we ship)

- Trusted (not checked): Rust's initialization rules in safe code, and the `unsafe` lines mentioned above.

The language itself

- Proven (for the core).

</details>

<a id="type"></a>

### Type (do not read in a different shape)

The problem is reading a block allocated in one shape as if it had another shape. Mix-ups happen, such as treating a number as an address.

On Wasm, for reads and writes the bounds certificate covers, when the block's allocation is recorded, we prove that they use the same shape the block was allocated with.

What cannot be stopped yet: that the bounds record and the allocation record point to the same block (only a convention in how records are written ties the two together), allocations that are not recorded, and reads and writes outside the bounds certificate.

On native, this is left to rustc's type checking (trusted).

<details>
<summary>Technical details (files, theorems)</summary>

Wasm (what we ship)

- Proven (for the reads and writes the bounds certificate covers): `certified_with_bounds_cert` (`proofs/Certified.v`) gives `WellTyped` when allocations follow the layout. `sited_alloc_ok` (`proofs/InitCert.v`) discharges that hypothesis for every allocation that is a recorded allocation site. The allocation site record carries the block's header area, slot width, count and representation.
- Trusted (not checked): that the bounds witness's block and the init witness's allocation site describe the same block (the two witnesses are tied together only by the recording discipline). Allocations outside the recorded sites. The representation of every read and write outside the bounds witness (the `SliceTy` the emitter picks from the type-checked intermediate representation).

Native (what we ship)

- Trusted (not checked): rustc's type system over the generated source.

The language itself

- Proven (for the core).

</details>

<a id="where-this-started"></a>

## Where this started

Rust gives you abstraction with no run-time cost (zero-cost), in exchange for ownership annotations. Almide gives you abstraction that needs no annotations (zero-annotation). You write no annotations at all, the compiler decides the frees, and the checker that re-checks them is proven, within the coverage and trust limits described above.

The design that started this is the Perceus belt, written in Lean 4 ([`crates/almide-perceus-belt/`](../../crates/almide-perceus-belt/); checked in CI, with 0 unproven spots (sorry)). It models the ownership pass over a small fragment of an intermediate representation, and proves, among other things, that the transform emits a release for every allocation it sees (`allHeapFreed`: in the modeled fragment, at least one `Dec` for each heap binding. The stronger condition of exact balance is what the per-build certificate checks on real programs). This is a proof about the design; what covers the Wasm we ship is the per-build certificate. The inference itself is [Perceus](https://www.microsoft.com/en-us/research/publication/perceus-garbage-free-reference-counting-with-reuse/)-style: there is no garbage collector and no pause time. See the [specification](../specs/perceus.md) for details.

The parts of the language we decided not to change, the conformance conditions and the policy for breaking changes are in [docs/STABILITY.md](../STABILITY.md). The measurable stability criterion is [proofs/stability-closure.toml](../../proofs/stability-closure.toml), reported on every push.
