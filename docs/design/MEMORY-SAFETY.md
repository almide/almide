# Memory Safety — What Is Proven, What Is Trusted

<p align="center">
  <a href="MEMORY-SAFETY.md"><img alt="English" src="https://img.shields.io/badge/English-24292f?style=flat-square"></a>
  <a href="MEMORY-SAFETY.ja.md"><img alt="日本語" src="https://img.shields.io/badge/%E6%97%A5%E6%9C%AC%E8%AA%9E-d0d7de?style=flat-square"></a>
  <a href="MEMORY-SAFETY.zh-CN.md"><img alt="简体中文" src="https://img.shields.io/badge/%E7%AE%80%E4%BD%93%E4%B8%AD%E6%96%87-d0d7de?style=flat-square"></a>
</p>

You write no ownership annotations, no lifetimes and no `free` in Almide. The compiler decides
where every heap value is created, shared and released, and no garbage collector runs. A
compiler that makes those decisions for you owes you an account of how far you can trust them.
This page is that account.

The short version:

- **What "memory safe" means** is written down once, as four conditions, and checked by a
  machine ([`proofs/MemorySafe.v`](../../proofs/MemorySafe.v)).
- **The checkers are proven, and they do not trust the compiler.** Every wasm build emits a
  certificate, and a checker whose correctness is proven in Rocq judges it before the file is
  written.
- **For some shapes of code, the proof reads the shipped bytes directly.** The Rocq kernel
  decodes the shipped module itself and proves those accesses safe, with no certificate in
  between.
- **Part of the link between the certificate and the shipped bytes is still trusted.** The
  theorem "the checker accepts this artifact, so the artifact is memory safe" is not proven yet.
  Each section below says which part is proven, which part is checked on every build, and which
  part nobody checks.
- **Memory safety is not correctness.** A certified program can still compute the wrong value.
  The [cross-target contract ledger](../contracts/README.md) and the differential gates exist
  for that.

The counts on this page are from the trust-spine run on develop `98fa700237` (run 46353568809,
2026-11-30). The gates print the current counts on every run. The one-paragraph form of this page
is on the measurements page ([docs/benchmarks/README.md](../benchmarks/README.md)); the
audited-theorem count it quotes is computed and asserted by `proofs/check.sh`, so it is not
repeated here.

## Contents

- [The four conditions](#the-four-conditions)
- [Three words: proven, checked per build, trusted](#three-words-proven-checked-per-build-trusted)
- [At a glance](#at-a-glance)
- [How each target is covered](#how-each-target-is-covered)
- [What is still open](#what-is-still-open)
- [The gap table (2026-11-30, #4011)](#the-gap-table-2026-11-30-4011)
- [Where this started](#where-this-started)

## The four conditions

[`proofs/MemorySafe.v`](../../proofs/MemorySafe.v) (#4013) defines `MemorySafe` over a heap
trace: the list of every allocation, store, load, reference increment and decrement, each naming
its block. A trace is memory safe when all four hold:

| Condition | In plain words |
|---|---|
| **Spatial** | Every load and store lies inside its live block. |
| **Temporal** | Nothing touches a freed block, and no allocation hands out a block that is still live. |
| **Initialization** | Every byte that is read was written since the block was allocated. |
| **Type** | Every access uses the representation the block was allocated with. |

A trace checker is proven sound and complete for this definition.

## Three words: proven, checked per build, trusted

Every claim on this page uses one of these three words.

- **Proven**: a kernel-checked, axiom-clean theorem in Rocq (or Lean, where stated).
- **Checked per build**: a gate that judges each build's artifact or certificate. Some of these
  run inside `almide build` itself; others run in CI on the certified corpus
  (`proofs/structural-wall.sh` and the `check-shipped-*` gates in the trust-spine workflow). Each
  item says which.
- **Trusted**: nothing checks it. It is listed so that you know it is there.

## At a glance

| Condition | Wasm (ships) | Native / Rust (ships) | Source language |
|---|---|---|---|
| Spatial | Proven for the certificate; checked per build, including against the bytes; for three code shapes, proven from the shipped bytes alone | Trusted (Rust's bounds checks); Miri and AddressSanitizer nightly | Proven for a typed core |
| Temporal | Proven; checked per build, including RC calls against the bytes; the runtime's RC routines proven as shipped | Checked per build for the programs the verified renderer renders | Proven for a typed core |
| Initialization | Proven from a per-build certificate, for the allocation sites it records | Trusted (Rust's definite-initialization rule) | Proven for a typed core |
| Type | Proven for the accesses the bounds certificate covers | Trusted (rustc's type system) | Proven for a typed core |

"Proven for a typed core" means [`proofs/CoreSafe.v`](../../proofs/CoreSafe.v)
(`typed_core_memory_safe`, #4014) proves that a typed core of Almide runs `MemorySafe` on all
four conditions. That core is not yet tied to the lowering. Each cell is spelled out in the
[gap table](#the-gap-table-2026-11-30-4011).

## How each target is covered

### WebAssembly (the structural leg)

The structural leg is the only wasm renderer: the default since #1599, the sole leg since
#2752/#2761 (see [docs/wasm/](../wasm/README.md)). It records its certificate **at emission
time** (#1696, closed): an ownership witness per frame, the call modes, name totality and
capabilities over the shipped stock-WASI bytes, a `bounds` witness for every index-operator
access (#4005), an `init` witness for list construction (#4013) and a `fields` witness for
record, tuple and variant construction and field reads (#4279).

How it is checked, from the user's machine outward:

1. **Inside `almide build`.** `almide build --target wasm` records the certificate and judges it
   with the linked `almide-verify` library before writing the file (#4836: no installed binary is
   needed). A rejected certificate writes no artifact (`scripts/check-build-certifies.sh`). An
   INCOMPLETE one is refused the same way unless `--allow-incomplete-verification` is given,
   which warns and records the bypass (C-462). To re-check one program with the standalone
   verifier, run `almide verify app.almd`: it builds the program by the same route, writes the
   bundle (`crates/almide-wasm/src/witness_bundle.rs`), pins it to the built `app.wasm` by
   SHA-256, and has `almide-verify` judge it (#4011). It covers supported core artifacts, not
   components.
2. **On the certified corpus in CI.** `proofs/structural-wall.sh` builds all 1064 fixtures of
   `crates/almide-wasm/tests/golden/witness-fixtures.txt` through the product route, pins each
   shipped file's SHA-256 in its bundle, and requires the extracted checker, the Rocq kernel and
   `almide-verify` to agree on every witness. A second leg does the same for the stdlib's own
   tests (204 of 237 test files; 9 are declined by the structural leg and run on native, 24 need
   the embedded host).
3. **Against the bytes, in CI.** `almide-anchor-check` decodes each shipped module itself (its
   own decoder, no compiler code) and holds the recorded events to the instructions they name:
   every located bounds, init and fields event (#4011 (d)), and the ownership witness's RC events
   one to one to the shipped `rc_inc` and release calls, each matched release to its local's last
   read (#4277). This check is unverified code, and it is not linked into `almide` or
   `almide-verify`, so a user's own build is not anchor-checked (#4849).
4. **From the shipped bytes alone, in CI.** For three shapes of code the Rocq kernel reads the
   module's own bytes and proves the access safe, with no certificate involved (details in the
   [gap table](#spatial)). The runtime's four RC and allocator routines are also decoded from
   each shipped module and proven to be the same instruction trees the runtime theorems are about
   (`proofs/StructuralShipped.v`, `proofs/check-shipped-routines.sh`).
5. **Other evidence.** Differential (byte-identical to native on the `wasm_cross` corpus) and
   dynamic (the checked allocator, nightly).

### Native (Rust)

- **Checked per build** for the programs the verified native renderer renders: 1068 of the 1069
  `spec/wasm_cross` programs ([`proofs/native-verified-floor.txt`](../../proofs/native-verified-floor.txt),
  grow-only). `proofs/native-wall.sh` (#4006) judges each one's ownership, native-call and bounds
  witnesses (18746 witnesses on the current run) with the extracted checker, the kernel and
  `almide-verify`, pinned to the rendered Rust source.
- A program the verified renderer does not render falls back to the standard codegen and carries
  no certificate.
- The same decisions are carried out by Rust's own ownership machinery: the compiler emits
  ownership-idiomatic Rust, and every heap value is freed by Rust's scope-end drops. That rustc
  compiles the rendered source faithfully is trusted; its evidence is differential (byte-identical
  output against the wasm leg on the contract corpus).
- Sharing one certified Perceus MIR across both renderers is the
  [native trust-spine ladder](../roadmap/active/native-trust-spine.md)
  ([#764](https://github.com/almide/almide/issues/764)).

### The MIR checker

The ownership certificate that a **kernel-proven checker re-verifies** (Rocq spine, axiom-clean
and independently re-checked by `coqchk`) establishes that the witnessed MIR is RC-balanced (no
double free, no leak in the modeled fragment), name-total and capability-bounded. Since #2761 no
wasm byte comes from MIR lowering, so these MIR witnesses are judged by `proofs/gate.sh` and
`proofs/corpus-wall.sh`, and the native wall judges the MIR the native renderer rendered. The
WasmEncode / WasmExec / WasmRcDec theorems stand about a *modeled* runtime (the retired
incumbent's).

The proof is about increment and decrement balance, not about the compiler's internals. The exact
boundary (which pipeline stages are proven, which are trusted, and what each gate does and does
not claim) is the map in [proven-vs-trusted.md](../contracts/proven-vs-trusted.md), and the full
list of trusted items is [proofs/TRUSTED_BASE.md](../../proofs/TRUSTED_BASE.md).

### The drills that re-inject bugs

A check that never fails proves nothing, so the repository keeps patches that put known bugs back
into the emitter and requires each to be rejected: `scripts/witness-reinject.sh` with 18 anchor,
5 bounds, 2 init, 2 fields, 23 rc and 16 native patches, run by the nightly
`wasm-checked-alloc-nightly` workflow. **As of 2026-11-30 that workflow has been red since
2026-11-09**: the fields, bounds, init and anchors drills pass, but 17 patches in the rc, native
and heap-check drills no longer apply to the current emitter, so those drills stop before they
build anything (#4973, being fixed). Until it is green again, nothing re-checks on develop that
those checkers reject their re-injected bugs.

## What is still open

The theorem this definition exists for is: **if the per-build checker accepts an artifact `a`,
then `a` is `MemorySafe`** (`K(c, a) accepts ⟹ MemorySafe a`). It is not proven yet, because no
build emits a whole trace. What exists today:

- The **temporal** condition is reached by `rc_check_gives_temporal`.
- The **spatial** condition is reached for the bounds certificate the wasm leg emits on every
  build over every `xs[i]` / `b[i]` access ([`proofs/SpatialCert.v`](../../proofs/SpatialCert.v),
  `accepts_spatial`). #3345 may elide a check; the certificate re-derives it.
- The two per-build certificates composed on one trace give the spatial, temporal and type
  conditions, and all four given the constructor discipline as a stated hypothesis
  ([`proofs/Certified.v`](../../proofs/Certified.v), `certified_with_bounds_cert`,
  `certified_memory_safe`); `InitCert.certified_sited_memory_safe` replaces that hypothesis with
  per-build construction-site certificates.

What remains, in this order:

1. **Construction-site records for every allocation site.** Today they exist for list literals,
   ranges, and record, tuple and variant construction. Strings, Option and Result blocks, maps and
   the runtime's routines record nothing yet (#4013).
2. **Certificates for the heap accesses outside the index operator and the fields** (#4005).
3. **A proven link from the recorded events to the instructions in the bytes.** On the wasm leg
   the link is checked by unverified code (`almide-anchor-check`), and for three shapes the kernel
   reads the bytes itself. On the native leg (#4006) the ownership witness is judged on the MIR the
   renderer rendered, and rustc's compilation of that source stays trusted.

The plan and every remaining gap: #4011.

<a id="the-gap-table-2026-10-24-4011"></a>

## The gap table (2026-11-30, #4011)

The full account, one subsection per condition of `MemorySafe`
([`proofs/MemorySafe.v`](../../proofs/MemorySafe.v); the conditions are `spatial_ev`,
`temporal_ev`, `init_ev` and `type_ev`). Counts are from trust-spine run 46353568809 on develop
`98fa700237`, over the 1064 certified fixtures unless a line says otherwise.

The incumbent v1 wasm leg is gone (#2761), and its column is not kept. The native leg's verified
renderer is the default, with the standard codegen as a fallback on a wall.

### Spatial

**Wasm (structural leg, ships)**

- **Proven for the certificate.** `accepts_spatial` (`proofs/SpatialCert.v`): every run of an
  accepted bounds program is `Spatial`, at every loop count, arm and i64 index, with the one
  unsigned compare excluding negatives (`unsigned_ge_excludes`). `check_bounds_cert_sound`
  (`proofs/BoundsCert.v`) puts the byte parser inside the proof.
- **Checked per build.** The `bounds` witness records every `xs[i]` / `b[i]` read and store: the
  check where the compare is emitted, and the access where the load or store is emitted
  (`crates/almide-wasm/src/witness_bounds.rs`). The extracted checker, the kernel and
  `almide-verify` judge it. On the corpus: 2886 reads and 190 writes against 1149 emitted checks
  and 1504 loop exit tests, in 508 non-empty witnesses, all accepted.
- **Checked per build against the bytes** (#4011 (d)). Each `c` / `a` / `w` event carries an
  anchor into the shipped module. `crates/almide-anchor-check` requires a `c` to be an unsigned
  compare (or the capacity test of a Bytes buffer) opening an `if` that ends in `unreachable`, an `a` to be a
  load, a `w` to be a store, and each slot's check to come before its access in one function.
  Every structural-wall artifact must read ANCHORS OK.
- **The compare's operands, checked per build against the bytes**
  (`crates/almide-anchor-check/src/operands.rs`). Each located access is held to its slot's
  check: the index it reads is the one the compare tests; the count is `len / S` of the block it
  addresses, in its own slot size; the access lies within one slot; the check dominates it; and
  nothing between them changes the index or the list (no write but the list's own copy-on-write
  judge, no other call handed it, no store of its count word), the hoisted count and the payload
  pointer included. On the corpus 2469 checks and 2559 accesses are held to the shipped bytes,
  every access's guard operands included.
- **A `for` loop's element reads** (#4280). The loop's exit test is the event `e` (`PExit`,
  `SpatialCert.for_loop_reads_spatial`), recorded with its read as a stretch `e0 a0`, and held by
  `almide-anchor-check` to `i32.ge_u; br_if 1` leaving the loop and to the load at
  `base + cur * S` against `len(base) / S`.
- **Proven from the shipped bytes alone, for three shapes.** Here the Rocq kernel decodes the
  module's own bytes and needs no witness:
  - *A compare, its aborting arm and the access in one straight-line run*:
    `proofs/GuardWindow.v`, `window_sound`, puts the access inside the block's payload in every
    run, under the machine's own wrap-around (`proofs/check-shipped-windows.sh`: all 245650 loads
    and stores of the corpus swept, 356 windows proposed, all accepted, the count held to a
    floor).
  - *An access into a block the function just allocated at a constant size*: `proofs/GuardFresh.v`,
    `fresh_sound`, puts the access inside the block's header and requested payload
    (`proofs/check-shipped-fresh.sh`: 17823 accesses proposed with no bound tested, all accepted,
    none refused; a store past its block would be refused by the kernel).
  - *A `for` loop's read behind its exit test*: `proofs/GuardLoop.v`, `loop_sound`, puts the read
    inside the looped block's payload in every run in which the block's length word still holds
    the captured count. The kernel also computes whether that is so: the loop leaves memory alone,
    or holds its own share of the block, or reads the block's local nowhere else
    (`proofs/check-shipped-loops.sh`: of 1695 reads proposed, 1261 accepted with one of the three;
    408 proven inside the block but with none of the three, so the length word is not known to
    hold; 26 the kernel cannot place inside the block. The first count is held to a floor, the
    other two to ceilings).
  - That the byte strings these three gates judge are instruction runs of the function they name
    is re-derived from each artifact by a second decoder, with forged dumps refused on every run
    (`proofs/check-shipped-slices.sh`: two decoders agreeing, not a proof).
- **Trusted.** That a located judge call is a copy-on-write judge, and that only a call handed a
  block shrinks it in place. For a `for` loop, that a recorded hold calls `rc_inc` and that a
  block with a second holder is never resized in place (#4351). Every heap access that neither
  the bounds witness nor the fields witness records, and that none of the three byte-level shapes
  covers, has no certificate: Option and Result blocks, map slots, the inline equality and display
  bodies, and the runtime's own routines. C-067's fixtures and the checked allocator are their
  only evidence.

**Native (ships)**

- **Trusted.** Rust's own slice bounds checks in the generated code and the runtime. The
  `unsafe` lines in `runtime/rs` are outside them; they are counted and allow-listed
  (`scripts/check-runtime-unsafe.sh`, `proofs/runtime-unsafe-allowlist.toml`).
- **Dynamic only.** Miri and AddressSanitizer run nightly over the corpus
  (`.github/workflows/miri-nightly.yml`).

**Source language**

- **Proven for a typed core.** `typed_core_memory_safe` (`proofs/CoreSafe.v`), all four
  conditions; indexing aborts out of bounds (C-067's ruling in the model). Not tied to the
  lowering.

### Temporal

**Wasm (structural leg, ships)**

- **Proven.** `rc_check_gives_temporal` (`proofs/MemorySafe.v`): the guarded RC check over each
  block's stream, plus allocator freshness, gives the whole condition. Freshness of the shipped
  `$alloc` is `FreeList.alloc_not_live` / `StructuralAlloc.v`.
- **The runtime's routines, proven as shipped.** `proofs/StructuralShipped.v` decodes the
  shipped forms of `$alloc`, `$dec_flat`, `$free` and `$inc` as the same trees the runtime
  theorems are about. The decoders accept the two rewrites made after the emitter and nothing
  else: renumbered function and global indices (each bound to the role it plays), and the exit
  call the stock-WASI pass inserts before every trap (read as part of the trap). The kernel
  checks this on each artifact's own bytes
  (`proofs/check-shipped-routines.sh`: 3865 routines in 1016 corpus modules decoded to the proven
  trees; 48 modules name no routine). Still trusted there: what the imported `proc_exit` does
  before the trap that follows it, and that the globals bound in the two roles hold what the model
  says.
- **Checked per build.** The ownership witness of every frame (`crates/almide-wasm/src/witness.rs`,
  19951 witnesses on the corpus), all three verdicts, with the #3259 read-after-free poisoned
  certificate rejected on every run.
- **Checked per build against the bytes** (#4277). `crates/almide-anchor-check` (`src/rc.rs`)
  holds each certified frame's recorded RC events to the shipped body:
  - Each acquire, release, rebind, move, share-out and slot consume is one `call` to the `rc_inc`
    routine or a release routine that the anchor file's `rcfns` names, on the value the event
    names, one to one. An RC call that no event takes is refused (#4278).
  - Every matched release whose argument is read out of a local is that local's LAST read
    (`src/rc/after.rs`): no path from the call through the body's structured control reaches a
    `local.get` of it before a write. This catches a release moved before the variable's last use,
    which the one-to-one matching cannot see.
  - Every structural-wall artifact must read RC OK. On the corpus: 21049 frames, 85157 events
    matched to 78895 calls, 62316 releases held to their last read. On the stdlib-test leg: 13031
    frames, 90908 events matched to 84712 calls, 73106 releases held to their last read.
  - Events carry no per-event byte offset: the recorder writes them per control path, not at the
    instruction that performs them (`witness_rc.rs`), so they are matched to the calls rather than
    located one by one.
- **Trusted.** That `rcfns` names every `rc_inc` and release routine; that a located judge call is
  a copy-on-write judge; a read of a released block through a different local, or through a container
  slot that refers to it without holding its own reference count (the last-read walk follows only
  the local that was released); the
  runtime helpers' bodies beyond their checked `rc-sig` signatures. A declined frame is
  `uncertified` and fails the wall for a listed fixture, so the corpus outside the list has no
  certificate.

**Native (ships)**

- **Checked per build** for the programs the verified renderer renders
  (`proofs/native-verified-floor.txt`). `proofs/native-wall.sh` takes the ownership witness of
  every function from the exact MIR the renderer rendered (`try_render_rust_source_certified`),
  pins the rendered Rust source by SHA-256, and has the extracted checker, the Rocq kernel and
  `almide-verify` agree on every witness (8839 ownership witnesses of 1068 programs accepted).
- **Trusted.** That rustc compiles the rendered source into a binary that keeps the MIR's balance
  (`Dup` as `.clone()`, `Drop` erased to scope end); Rust's ownership for any program the
  standard-codegen fallback renders.

**Source language**

- **Proven for the core** (as above).

### Initialization

**Wasm (structural leg, ships)**

- **Proven from a per-build certificate.** `certified_sited_memory_safe` (`proofs/InitCert.v`): in
  a trace whose every allocation is an accepted construction site's window, every in-bounds load
  of a live block reads initialized bytes (`sited_init`), and the windows may interleave with other
  blocks' events (`reorder_memory_safe`). `site_window` proves that an accepted site leaves its
  block initialized over its whole extent.
- **Checked per build.** The `init` witness records every list literal's allocation and each
  slot's store, and every range list as a loop fill (`fill_window`)
  (`crates/almide-wasm/src/witness_init.rs`). The extracted checker, the kernel and
  `almide-verify` judge it. On the corpus: 3717 construction sites in 649 non-empty witnesses, all
  accepted. The `fields` witness records record, tuple and variant construction and field reads
  (`proofs/FieldCert.v`): 9982 construction sites, 17900 field accesses and 903 tag reads over
  3187 layouts.
- **Checked per build against the bytes** (#4011 (d)). `crates/almide-anchor-check` holds each
  site to the shipped instructions (`i32.const N*W; call $alloc; local.set B`, then each recorded
  slot a store of W bytes at offset `H + i*W` through `local.get B`, in order, with no unrecorded
  store into the block) and a loop fill to its exact countdown. On the corpus: 3702 sites with
  8812 stores and 15 fills held to the shipped bytes.
- **Trusted.** That `$alloc` is the function the anchor file names and writes the header; the
  representation; and every allocation site the witnesses do not record (strings, Option and
  Result blocks, maps, the runtime's routines), so the whole-trace hypothesis `sited` holds only of
  runs whose allocations are all recorded sites.
- **Dynamic.** The checked allocator poisons freed blocks (`scripts/wasm-checked-alloc.sh`,
  nightly).

**Native (ships)**

- **Trusted.** Rust's definite-initialization rule in safe code; the `unsafe` lines above.

**Source language**

- **Proven for the core.**

### Type

**Wasm (structural leg, ships)**

- **Proven for the accesses the bounds certificate covers.** `certified_with_bounds_cert`
  (`proofs/Certified.v`) gives `WellTyped` when allocations follow the layout, and
  `sited_alloc_ok` (`proofs/InitCert.v`) discharges that hypothesis for every allocation that is a
  recorded site: the site carries the block's header, slot width, count and representation.
- **Trusted.** That the bounds witness's block and the init witness's site describe the same block
  (two witnesses, linked by the recording discipline); allocations outside the recorded sites; and
  the representation of every access outside the bounds witness (the emitter's `SliceTy` from a
  type-checked IR).

**Native (ships)**

- **Trusted.** rustc's type system over the generated source.

**Source language**

- **Proven for the core.**

## Where this started

Where Rust gives you *zero-cost* abstraction, paid for in ownership annotations, Almide gives you
**zero-annotation** abstraction: you write none, the frees are decided by the compiler, and the
checker that re-verifies them is proven, within the coverage and trust limits above.

The design that started this is the Lean 4 **Perceus belt**
([`crates/almide-perceus-belt/`](../../crates/almide-perceus-belt/), CI-gated, 0 sorry). It models
the ownership pass over a small IR fragment and proves, among other things, that the transform
emits a release for every allocation it sees (`allHeapFreed`: at least one `Dec` per heap binding
in the modeled fragment; the stronger exact-balance predicate is what the per-build certificate
checks on real programs). It is a proof about the *design*; the per-build certificate is what
covers the *shipping artifact*. The inference itself is
[Perceus](https://www.microsoft.com/en-us/research/publication/perceus-garbage-free-reference-counting-with-reuse/)-style:
garbage-collector-free and pause-free. See the [specification](../specs/perceus.md).

The frozen language surface, the conformance clause and the breaking-change policy are in
[docs/STABILITY.md](../STABILITY.md). The measurable stability criterion is
[proofs/stability-closure.toml](../../proofs/stability-closure.toml), reported on every push.
