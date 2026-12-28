# Proven vs trusted — the boundary map

The one-page summary of what you can rely on, what is trusted and the known
holes is [threat-model.md](threat-model.md).

The first question an auditor asks about a compiler that ships proofs is *which
part is proven*. This page answers it, and points at the evidence for each
answer.

The full ledger — toolchain pins, the irreducible trust roots, the tamper drill,
the per-bug-class regression pins — is [`proofs/TRUSTED_BASE.md`](../../proofs/TRUSTED_BASE.md).
This page is the map; that page is the territory.

The objective-shaped statement of the same boundary — each proof family as
a formal-credit claim with its assumptions and coverage limit (#575, the
DO-333 shape) — is [`proofs/FORMAL-CREDIT.md`](../../proofs/FORMAL-CREDIT.md).

## The one-sentence version

An **accepted certificate establishes the property its checker models**, within
that witness's coverage and assumptions: for example RC balance, name totality
or capability bounds. This is not a proof of complete artifact memory safety;
recording and unmodeled accesses remain trust boundaries. It proves **nothing
about whether lowering picked the right semantics**: a certified function can
still print the wrong string.

## Which leg is this page about?

Since v0.60.0 (#1599) there were two wasm legs. The boundary map below
describes the **MIR certificate pipeline** — the pipeline the incumbent v1 leg
shipped. Since #2752 no route reached that leg, and #2761 deleted its renderer,
so **no shipped wasm byte comes from this pipeline**: its rows now describe what
proofs/gate.sh witnesses over MIR (since #4011 `almide verify` judges the
structural leg's bundle instead), not a property re-checked on the
bytes you run. The Coq theorems `WasmEncode.v` / `WasmExec.v` / `WasmRcDec.v`
stand about a *modeled* runtime (the retired incumbent's).

The `--target wasm` leg — the structural emitter in `crates/almide-wasm`, the
only wasm renderer — records its own certificate at emission time (#1696,
closed): an ownership witness per frame, call modes, name totality and
capabilities over the shipped stock-WASI bytes, and the `bounds` witness of
every `xs[i]` / `b[i]` read and store (#4005). `proofs/structural-wall.sh`
judges every certified fixture's bundle with the extracted checker, the Rocq
kernel and `almide-verify`, all three agreeing, and pins the SHA-256 of the
file `almide build --target wasm` wrote. The rows below do not apply to it;
the recorded events are held to the instructions the bytes contain by
`almide-anchor-check` on every fixture of `proofs/structural-wall.sh` (CI;
it is not linked into `almide` or `almide-verify`, so a user's build is not
anchor-checked, #4849) — the bounds, init and fields events located
one by one (#4011 (d)), the ownership witness's RC events matched one to one
to the rc_inc and release calls on the values they name, every matched
release its local's last read (#4277), and each element taken out of a consumed
list held to its uniqueness test and to the slot it empties (ADR-0034). That check is unverified code. For
one shape the Rocq kernel judges the shipped bytes itself, with no witness:
where a compare, its aborting arm and the access lie in one straight-line
run of instructions, `proofs/GuardWindow.v` decodes that window's bytes and
its theorem `window_sound` puts the access inside the block's payload in
every run, under the machine's own wrap-around
(`proofs/check-shipped-windows.sh`, every load and store swept, the proven
count held to a floor; what it trusts is in
[proofs/TRUSTED_BASE.md](../../proofs/TRUSTED_BASE.md)). For a second shape
likewise: where a function allocates a constant size into a local, leaves
the local alone and then reads or writes at that local plus a constant,
`proofs/GuardFresh.v` reads the three byte strings and its theorem
`fresh_sound` puts the access inside the block's header and requested
payload in every run (`proofs/check-shipped-fresh.sh`: every such access is
proposed with no bound tested, so a store past its block is refused by the
kernel; the proven count is held to a floor). For a third shape too: a
`for` reads its count once, before the loop, and tests its counter against
it on every turn; `proofs/GuardLoop.v` reads the capture, the test and the
access, and every instruction in between, and its theorem `loop_sound` puts
the access inside the looped block's payload in every run of the test and
the access from locals in which the count's local holds the captured count
(`proofs/check-shipped-loops.sh`: the kernel also computes whether the loop
leaves memory alone, holds its own share of the block or reads the block's
local nowhere else; a read with none of the three is counted against a
ceiling, and so is a read the kernel cannot place inside the block). That
the byte strings these three gates judge are instruction runs of the function
they name is re-derived from each artifact by a second decoder, with forged
dumps refused on every run (`proofs/check-shipped-slices.sh`: two decoders
agreeing, not a proof). What
the anchor
check still trusts there: that the
anchor file names the right runtime routines (`$alloc`, the rc_inc and
release routines, the copy-on-write judges), a read of a released block
through another local or a slot that holds it without its own credit, and
every heap access that neither the bounds witness nor the fields witness
records (Option and Result blocks, map slots, the inline equality and
display bodies, the runtime's routines). The native leg (#4006) is
unchanged. Per clause of `MemorySafe`, the proven / checked-per-build / trusted
split is the gap table in
[docs/design/MEMORY-SAFETY.md](../design/MEMORY-SAFETY.md#the-gap-table-2026-11-30-4011).
Its other evidence is differential and CI-gated: byte-identity against native
and the interpreter on the whole `spec/wasm_cross` corpus (grow-only),
semantic-mutation nets over the emitter, per-fixture allocation and size
ledgers, a refusal ratchet (a shape it refuses must stay refused — silently
emitting it again is the #1688 regression class), and
`proofs/check-structural-bytes.sh`, which grounds the bytes the EMITTER
produces for the structural runtime's four routines against the Coq decoder
model `StructuralDecode.v`. Two passes run after the emitter (the stock-WASI
transform and the prune) and edit those routines: an exit call in front of
every trap, renumbered functions and globals. The bodies that SHIP are held
to the same lists by `almide-anchor-check` (proved.rs), which reads them out
of the proof script and tolerates those rewrites (and any constant for the
out-of-memory report's address) and no other difference; that is a
comparison by unverified code. The proof reaches the shipped bytes through
`proofs/StructuralShipped.v`: its decoders read the shipped forms (an index
bound in its role, the exit call in front of a trap read as the trap) as the
SAME trees the realization theorems are about, and
`proofs/structural-wall.sh` has the Rocq kernel check that, artifact by
artifact, on the artifact's own bytes
(`proofs/check-shipped-routines.sh`). Still trusted there: what the imported
`proc_exit` does before the trap that follows it, and that the globals bound
in the two roles hold what the model says
([proofs/TRUSTED_BASE.md](../../proofs/TRUSTED_BASE.md), "The passes after
the emitter").

## Where the boundary runs (the MIR certificate pipeline)

| Stage | Status | What backs it |
|---|---|---|
| Lexer, parser | trusted | differential fuzz, the spec corpus |
| MIR witness checkers (ownership, type concretization, names) | **proven for their modeled properties** | `proofs/OwnershipChecker.v`, `TypeConcretization.v`, `NameTotality.v`; not a proof of the whole frontend type checker |
| Coown patterns | **proven** | `proofs/CoownCompose.v`, `CoownLoop.v`, `CowSafety.v` |
| Operators and generic operator requirements in the type checker | **proven for a model, table-checked against the checker** | `crates/almide-edit-belt/AlmideEditBelt/Operators.lean` and `Generics.lean`: a program the model's rules accept never applies an operator to values it is not defined for, also through a generic function judged at each call (`accepted_program_never_gets_stuck`). `tests/operator_table_lean_test.rs` holds the compiler's checker to the 5,808 rows the model writes. Not covered: the Rust code of the rule, literals that take the other side's width, `Matrix`, time types, types that conform to `Numeric`, equality, the order of compound types, and every other rule of the checker |
| Which type of value may flow into which type of slot, in the type checker | **proven for a model, table-checked against the checker** | `crates/almide-edit-belt/AlmideEditBelt/Flow.lean`: a value the rule lets through is a value of the slot's type (`flows_sound`), a refused pair always has a value the slot cannot hold (`refused_flow_has_a_bad_value`), an integer literal is accepted exactly when the type's range holds it (`literal_fits_exactly`), a declared record and an anonymous one never stand for each other (`declared_and_anonymous_are_apart`) while a record literal takes either (`a_record_literal_takes_either`), and a program of accepted assignments keeps every variable inside its declared type (`accepted_program_keeps_every_type`). `tests/value_flow_lean_test.rs` holds the compiler's checker to the 2,553 rows the model writes, in 16 places each. Not covered: the Rust code of the rule, function types, records of more than one field, open records, a record literal bound without an annotation before its use, protocols, the rounding of float literals, places outside the 16, and the code generators |
| Whole programs in a core of the language: `let` / `var`, assignment, `if`, `for`, `match`, tuples, lists, records, recursive variants, `Option`, `Result`, `!` (in a function and in a closure), `??`, calls, recursive and generic functions, generic types, closures of one and two arguments, `list.map` / `filter` / `fold` / `get` / `len`, and `Map` (literals, `get`, `set`, `remove`, `contains`, `map`, `filter`, `keys`, `values`, `to_list`, `from_list`, `len`), and `Set` (`from_list`, `contains`, `insert`, `remove`, `union`, `to_list`, `len`, `==`; members in insertion order; a set may be a `Map` key or a member of a set), and protocols (a type that names the protocols it meets and writes their methods, a type parameter bounded by protocols, and a method call on a value of that parameter or of a type that meets the protocol), and generic protocols (`protocol G[A]`, `type T: G[Int]`, a bound `B: G[Int]` or one that names another type parameter, `B: G[A]`; a type meets one application of each, and a bound names each at most once), `Self` in a protocol method's parameters and result, and a method body that calls the methods of another protocol | **proven for a model, compared with the checker and both targets** | `crates/almide-edit-belt/AlmideEditBelt/Core.lean`: a program the model accepts ends with a value of its declared type, aborts on an integer division by zero or `MIN / -1`, or runs out of the model's fuel, and never reaches a step with no rule (`accepted_program_runs`); an accepted `match` always has an arm for its value (`accepted_match_takes_an_arm`), and an arm refused as unreachable is never the first to match (`dead_arm_never_first`). A `var` is a cell that a closure shares, so a closure sees the writes made after it was built. A `!` in a closure ends the closure, not the function around it, and a call that takes such a callback stops at the first error: a library call, and a call of a function the program declares, which the model runs as a copy with `!` at each use of the callback, whether the function calls it or passes it on. A generic body is checked once, with its type parameters unknown, and the proof holds for every choice of them. A method call runs the method of the type its value has, and the proof holds for every choice of type parameters that meets their protocols. `lake exe wholeprograms 0 600` writes `proofs/whole-programs.tsv`: 600 generated programs, half of them made with one slip allowed. `tests/whole_programs_lean_test.rs` holds `almide check` to the model's verdict on each, and native and wasm to its value on each accepted one, except the ones `proofs/whole-programs-walls.tsv` names with their issue: programs the checker judges wrong, or a target does not build. Each must keep failing until its row is deleted. The wasm runs pass `--allow-incomplete-verification`. Not covered: the Rust code, programs outside the generated ones, floats, sized integers, a bound that names its own type parameter (`B: G[B]`), a type parameter found only through a bound, a method that calls a method of its own protocol, built-in protocols other than equality, a callback with `!` given to a user's function whose parameter is not declared to return a `Result`, `map.fold` and the other `Map` and `Set` functions, that a recursive function ends, strings beyond ASCII literals, effects, the compiler's compile-cost budgets (a type over the `type_size` budget is refused with E111 though the model accepts it), and the wording of a refusal |
| One range test for several buffer reads on wasm (`read_group.rs`) | **proven for a model** | `crates/almide-edit-belt/AlmideEditBelt/ReadGroup.lean`: with positions computed in wrapping 64-bit arithmetic, the grouped program stops at the read the original program stops at, and only then (`grouped_eq_stopsAt`); past the test a constant offset does not wrap (`offset_is_exact`). That the Rust pass builds the modelled shape is trusted, and pinned by `crates/almide-wasm/tests/read_group.rs` |
| AST → IR lowering | trusted | the checker's `TypeMap` is the source of truth; 974-file emit baselines |
| IR → MIR lowering | **trusted** | ← *this is the gap F3 (#777) is about* |
| MIR ownership witness | **proven to be re-checkable** | `proofs/gate.sh`: the untrusted producer emits a witness, the kernel-proven checker re-verifies it |
| Region window reclaim on the structural wasm leg (#1961) | **proven fold, checked restore, trusted purity** | PROVEN: a `w` folds like a release (`OwnershipChecker.v` `Reclaim`), and a restore over a window that frees only its own blocks returns every block it handed out (`RuntimeModel.v` `region_restore_reclaims`). CHECKED: each `w` names a shipped `RegionRestore` in its own window (`almide-anchor-check` `rc.rs` `reclaim_holds`). TRUSTED: that the window IS pure (`crates/almide-wasm/src/region.rs` `region_pure_fns`, `region_window_opens`; `proofs/TRUSTED_BASE.md`, "Region purity") |
| `almide-verify` (the checker a binary distribution runs, #2152) | trusted — agreement-gated, not proven | an independently versioned Rust transcription of the five Coq checkers, linking no compiler crate; `proofs/gate.sh` holds it to the extracted checker's verdict on every row plus a seeded random differential, `proofs/corpus-wall.sh` on the whole corpus witness set. Over a wasm artifact it also judges the bundle's COVERAGE (version 8, `coverage.rs`, decision row verify.bundle-coverage): the record has one line per entry of the artifact's code section (read off the section framing), every name it holds has a witness or `uncertified` record, and every certified function is placed; a bundle over a wasm module with no coverage is a reject. That a `*` body is a runtime routine, not a source function, and that an `unshipped` function was pruned, are the producer's claims (proofs/TRUSTED_BASE.md, "Bundle coverage") |
| MIR → wasm bytes | retired (#2761) | the incumbent renderer is deleted; `WasmEncode.v` / `WasmExec.v` / `WasmRcDec.v` now stand about its modeled runtime. The structural runtime's bytes: as emitted, `proofs/check-structural-bytes.sh` against `StructuralDecode.v`; as shipped (after the stock-WASI transform and the prune), the Rocq kernel reads each judged artifact's four routines with `StructuralShipped.v`'s decoders as the proven trees (`proofs/check-shipped-routines.sh`, run by the structural wall), and `almide-anchor-check` proved.rs compares them with the same lists up to three stated differences |
| Renderer-written runtime items of the certified native render (#4006) | **trusted** — part of the trusted render | items the native render itself writes into the runtime crate it splits out, not taken from v0's runtime: `impl Default for AlmideValue` (the JSON null) and `impl Default for AlmideMatrix` (the 0×0 matrix), the placeholder a generated struct, a moved-out slot or a carrier's absent payload starts from, never read before it is overwritten; and `#[inline]` on each one-line runtime constructor (`-> T { T::…}`), a codegen hint with no semantics. No witness covers them; the floor's v1/v0 output comparison and `proofs/native-wall.sh` run every program that uses them |
| Callback adapters for a package's `native/*.rs` on the certified native render (#4640) | **trusted** — part of the trusted render | When a package's `native/*.rs` calls back into one of the package's module functions, the native render writes a crate-root adapter under the linked name the native code spells (`native_callbacks.rs`), and that function becomes a root even if no Almide code reaches it. An all-scalar, pure signature (`i64`, `f64`, `bool`, the narrow integers, `()`) is adapted directly. Any other signature is taken as text from the standard codegen's own Rust for the same program (`native_callback_host.rs`, rendered on first use through `host_source`), and the adapter is declared with exactly that signature. Where both renders spell a type the same, the value passes through untouched. Where they differ, the foreign value adapter copies it (`native_foreign::convert_value`, which only reads through a shared borrow). A record or variant crosses under the standard codegen's definition, carried beside the adapter (`native_callback_types.rs`). A `mut` parameter is copied in and written back after the call (`native_callback_mut.rs`). A signature with no host spelling (a function value) is refused. The adapter holds no `unsafe` and lies outside the certified functions. No witness covers the adapter, the standard-codegen text its signature is read from, or the conversion it performs; the function it calls is certified like any other. `crates/almide-mir/src/native_callback_host_test.rs` and the package fixtures that call back from `native/*.rs` (`tests/native_callback_shapes_test.rs`, `tests/native_callback_signatures_test.rs`, `tests/native_callback_types_test.rs`, `tests/native_callback_matrix_test.rs`) run each shape |
| Almide-owned FFI Region storage on native | **trusted IR representation refinement** | `native_region.rs` retains the checked `ffi.almd` bounds and permission bodies and replaces the private buffer address with storage every copy of the Region shares: a closure over a shared Bytes cell when no address can cross a host boundary, or the runtime's `AlmideFfiBlock` (one fixed-size `Rc` allocation, an ordinary counted value) when a Region is passed to an `@extern(rust)` fn. MIR witnesses cover the ordinary closure/cell and counted-value ownership operations; they do not prove that either representation preserves every source observation. Native/v0/WASI tests cover alias writes, slices, detached views, source-buffer rebinding and bounds. A Region crossing C (an `@extern(c)` parameter, an `@export(c)` parameter, C-452) takes the `AlmideFfiBlock` form too; a C Region return, exported addresses, a Region inside another value, returned or callback Regions, and metered programs are refused by this refinement; it adds no writable-borrow proof rule for #4491. |
| A Region lent to an `@extern(rust)` / `@extern(c)` call, or by the C caller of an `@export(c)` fn, on native | **trusted** — the same contract v0 and wasm already rely on | while the call runs, foreign code may read and write `[ptr, ptr + len)`, where `ptr` is the Region's offset into its `AlmideFfiBlock` and `len` its length (`native_foreign.rs`, `almide_rt_ffi_block_ptr`). An `@export(c)` Region parameter is a block holding a copy of the caller's `[ptr, ptr + len)`, copied back for a `@region(out = p)` parameter when the call returns, after the still-held check (`almide_rt_ffi_block_lend` / `almide_rt_ffi_block_lent_end`). Two assumptions are trusted, not checked: (1) the pointer and length the C caller passes describe live memory for the whole call (writable for an out parameter); (2) the caller does not read or change that memory while the fn runs — the fn sees a copy taken at the call, and its writes reach the caller only when it returns. The block is fixed-size, kept alive by the Region argument, and neither moved nor freed during the call; its cells are `UnsafeCell`s, so the write is a permitted mutation. That the host stays inside the range, and keeps no pointer after returning, is the host's promise, not checked. `tests/native_tagged_values_test.rs` runs a host writing through a slice and every copy of its parent observing it |
| Region window on the certified native render (#4006 C2) | **interim trust** — the region-pure verdict (owner ruling 2026-10-30: no separate Rocq proof; C1 retires it) | a discovered `consume(produce(scalars))` window renders as a window fn over the `__rgn_` twins (`crates/almide-codegen/src/pass_region_window_native.rs`). Its arena mark IS witnessed: `RegionSave` is the mark's `i` and `RegionRestore` its `d` in the window fn's ownership witness, so a lost or doubled rewind is rejected by all three verdicts (`proofs/poisoned-certs/native/4006-arena-free-*.cert`). Trusted: that a twin node's release may wait for the rewind — the twin is `Copy`, its scope-end drop is empty and the rewind reclaims it — which holds only while no handle outlives the window, the verdict `pass_region_window.rs` computes. The armed stale-handle trap (`scripts/check-memory-traps.sh`) checks that verdict at run time |
| wasmtime | unqualified tool | out of scope by construction |

## Why the IR → MIR row is the one that matters

Every one of the five output-breaking bugs found in the 2026-07-03 audit lived
in that row, and all five were *accepted by the certificate* — the MIR was
RC-balanced and name-resolvable, it simply computed something else.

They share a shape, quoted from the trusted-base ledger:

> a REGISTRY or CONVENTION (tracking sets, layout tables, calling convention,
> the scalar deferred-Const fallback) drifted between producer and consumer
> inside the trusted zone.

A certificate cannot catch that, because drift produces *valid* MIR. What
catches it is a post-pass over the lowering's own output, checking invariants
the lowering is supposed to maintain — the same shape as
`assert_names_resolvable` and the `ConcretizeTypes` gate. That gate exists now
(`crates/almide-mir/src/mir_wellformed.rs`, #777 item 2): every function the
lowering emits is checked for def-before-use over its op stream, the
defines/reads split is asserted to partition `op_values` on every real op (so
the three occurrence functions cannot drift), and a violation surfaces as a
named wall rather than rendering. It runs inside `lower_function_all`, so every
CI leg that lowers — Test WASM, Cross-Target, Trust Spine — exercises it on
every build.

The per-class regression pins for all five are in
[`proofs/TRUSTED_BASE-HISTORY.md`](../../proofs/TRUSTED_BASE-HISTORY.md#the-five-2026-07-03-trusted-zone-bug-classes-and-their-regression-pins).

The row stayed live after that gate shipped. #1537 (2026-08, reported from a
real downstream project) was another instance: `desugar_guard`'s nested rewrite
left a Result-typed arm under a Unit-typed statement-`if`, and the branch
lowering's deferred-value fallthrough silently dropped the early return — the
guard's `err` never propagated, and the function returned `ok` with the
guard-skipped state. The MIR was again valid: RC-balanced, name-total,
certified. Def-before-use cannot see it because nothing was unresolved; a
well-formed wrong value flowed. The repair is one more named invariant of the
same post-pass shape (a strict-mode wall on Result/Option-typed tails inside
unit-typed arms, `crates/almide-mir/src/lower/control.rs`), and full support
for the shape is tracked under the #1527 wall burn-down. The honest reading of
this row: it produces a new accepted-but-wrong instance every few months, each
retired by one more invariant — so the map keeps it **trusted**, and what
would move it is a quiet quarter, not a gate count.

## The edit-locality kernel seam (Stage 3)

The λ_almd kernel (`crates/almide-edit-belt`, the third 0-sorry Lean belt)
gives the language a machine-checked reference semantics for its core:
`ev_agree`/`edit_frame`/`ev_det` (L1 with determinism), `typing_modular`,
`pure_silent`, and `eval_sound` (the executable evaluator agrees with the
relation). The bridge to the shipping compiler runs through three layers
with different standings:

- **kernel-checked (proven)** — the hand-written family's observables:
  `k1_obs`…`kAll_obs` and `corpus_total` are theorems proved `:= by rfl`,
  i.e. by Lean KERNEL reduction, and their axiom sets are pinned with
  `#guard_msgs in #print axioms` (`propext` only). `eval_sound` +
  `ev_det` lift each pinned `evalE` output to THE derivation of `Ev`
  (`kAll_ev`). For the generated corpus, what is kernel-checked is
  TOTALITY — every one of the 48 programs evaluates to `some`
  observables (`corpus_total`).
- **evaluator-pinned (trusted)** — the VALUES in
  `proofs/kernel-conformance/*.expected`: they are emitted by the
  COMPILED Lean evaluator (`lake exe conformancegen --write`), so
  trusting them means trusting the Lean compiler — the exact seam lean4
  itself names with its `trustCompiler` axiom. The unproven completeness
  direction of `evalE` is likewise an enumerable object, not a doc
  comment: `EvalCompleteness` states it, the marker axiom
  `trustEvalCompleteness` (kept at `True`) tags any argument that needs
  it, and the CI axiom ratchet enumerates every `axiom` in the belts.
- **trusted (reviewed seam)** — the `eraseE`/`eraseChain` + `render*` pair
  in `Corpus.lean`: two ~40-line functions walking the same surface
  grammar, one producing the λ_almd term the evaluator scores, one the
  almide text the compiler eats. Reviewing that they agree
  constructor-by-constructor IS the trust obligation — reviewed once, not
  per program. (The hand-written family adds the same seam by hand:
  `spec/wasm_cross/kernel_conformance.almd` ↔ `kAll`, Rust literal ↔ Lean
  literal.)
- **gated** — that both backends produce those observables:
  `tests/kernel_conformance_test.rs` runs the whole corpus on native and
  (with a wasm runtime present) on wasm; the `wasm_cross` harness carries
  the family; the `conformancegen --check` CI step pins the committed
  corpus to `Corpus.lean` byte-for-byte. All under contract C-280.

Lean's own three-tier vocabulary, which the classification above adopts
(the correction came from reading lean4's source — Survey 4):

| Lean idiom | Trust level | Why |
|---|---|---|
| `decide` / `:= by rfl` | kernel proof | the kernel re-reduces the term itself |
| `#guard` | untrusted pin, **not a proof** | runs the untrusted elaborator evaluator (lean4 `src/Init/Guard.lean`) |
| `native_decide` | compiled-evaluator proof **modulo a named axiom** | materializes `Lean.ofReduceBool`/`trustCompiler` so `#print axioms` shows the seam |

The belts use tier 1 for every conformance claim; the `.expected` files
sit at tier 3's trust level (compiled evaluation) with the seam recorded
here instead of in an axiom, because the consumer is a shell gate, not a
Lean proof.

"Backends are refinements of the kernel" is therefore enforced over the
GENERATED λ_almd-expressible fragment — machine-computed programs,
compiled-evaluator expected values (not kernel-checked), machine-diffed backends — with one
reviewed ~80-line seam. What remains out of reach without rewriting the
compiler in a prover: a verified surface-core→λ_almd translation and
per-pass simulation proofs over the Rust implementation itself. Those are
recorded as the research-grade residual in
`docs/roadmap/active/edit-locality-theory.md`, and the fragment gate is
the ratchet that holds until then. Day one of running it, the corpus
caught two real compiler bugs (almide#1428: checker-accepted program dies
in codegen; almide#1429: the v1 renderer splits an effect fn's signature
from its body on a bare-parameter tail) — the gate bites.

### Above L1: L4 and L5 (`edit-locality.md` §1a)

Each obligation is split by what can be said about it, because the halves
have different standings and a single "L4 holds" would hide which one was
checked. All theorems below are in
`crates/almide-edit-belt/AlmideEditBelt/Contract.lean`, 0 `sorry`, no new
axiom.

| Obligation | Standing | Claims | Does NOT claim |
|---|---|---|---|
| L4, effect frame | **proven** (`l4_pure_replacement_silent`) | a replacement of a pure-declared definition that checks against the unchanged signature produces an empty trace, in any environment, in the edited λ_almd program | anything about the replacement's return value, or about what a caller does with it — the caller may print something different next |
| L4, non-vacuity | **proven** (`l4_witness`, `l4_loud_replacement_prints`) | the four hypotheses hold together, and without the purity hypothesis the conclusion is false (an effectful replacement prints `"hi"`) | that the hypotheses are the weakest possible |
| L4, resource frame (`scoped`, #1997) | **gated**, not proven — C-362 / C-363 / C-364 fixtures | a `scoped` block's observables are its body's; a `scoped fn` answers the same inside and outside a region; an out-of-fragment shape is refused at check time on both targets | any property of λ_almd: the kernel has no heap and no regions, so there is no statement to make there until a region component is added |
| L5, composition | **proven** (`l5_edits_compose`, `l5_pure_silent_after_edits`) | any sequence of signature-preserving replacements keeps the program well-typed, and every pure-declared definition in the result is silent | that the sequence preserves any observable other than the empty trace of pure code |
| L5, realization on both targets | **trusted** — backend refinement | — | that the checked lowering (#1995's ExitPlan, #1996's E-OWN-LOWERING) preserves the above on native and wasm. That is the same kernel-to-backend seam as every other row in this section, gated by `spec/wasm_cross` and the contract ledger, not proven |

## What each gate actually claims

| Gate | Claim | NOT a claim |
|---|---|---|
| `proofs/gate.sh` | the witnessed MIR is RC-safe, name-total, capability-bounded; `almide-verify` gives the extracted checker's verdict on every row and on 1,000 seeded random witnesses | that the wasm bytes match the witness; that `almide-verify` agrees on inputs outside those rows (it carries no theorem) |
| `proofs/structural-wall.sh` | for every fixture in `witness-fixtures.txt`, the shipped file's SHA-256 is the one the bundle pins, and every ownership, call-mode, name, capability, bounds, init and fields witness of the structural build is accepted by the extracted checker, the kernel and `almide-verify` alike; by `accepts_spatial`, an accepted bounds witness's every run keeps each recorded index access inside its block; by `site_window`, an accepted init witness's every recorded construction site leaves its block initialized over its whole extent; and, by `almide-anchor-check` over the shipped file (#4011 (d)), every located bounds, init and fields event is the instruction it names — a site's allocation size, its stores' width, offset and address local, a fill's countdown, a check's compare-and-abort, an access's load or store — and every located access is held to its check's operands (same index, the count of the block it addresses in its slot size, within one slot, nothing changing either between), and the ownership witness's RC events are matched one to one to the shipped rc_inc and release calls, each matched release its local's last read (#4277) | that `rcfns` names every rc_inc and release routine; a read of a released block through another local or a slot; that a located judge call is a copy-on-write judge and only a call handed a block shrinks it in place; that two loads of the same width at the same offset from the same address, the first dominating and no store, memory write or call between them, read one block (#4949, the list in a closure's cell; forged-input controls in `crates/almide-anchor-check/tests/cell_block.rs`); the representation; anything about a heap access neither the bounds nor the fields witness records (Option and Result blocks, map slots, the inline equality and display bodies, the runtime's routines) |
| `proofs/native-wall.sh` | for every program on `proofs/native-verified-floor.txt`, the ownership witness of each function the verified native renderer rendered — taken from the exact MIR it rendered — is accepted by the extracted checker, the kernel and `almide-verify`, as is the program's `native-calls` witness (`NativeCalls.check_native_calls_sound`: every heap param's mode, every call site's modes equal to its callee's, every moved argument a move-out on the caller's line — what makes the per-function witnesses compose under move params, #4006 class P; and every native host call — fs, unix, and every other capability module's host-op row (verify.native-calls-hosts) — naming a function of the trusted base's named sets, `NativeCalls.hosts_ok`, #4006 class E); the bundle pins the rendered Rust source's SHA-256; a release-dropped render's witness, a lying move param, a missing move and a host call outside the named fs set are rejected; each function's `bounds` witness (`BoundsCert.check_bounds_cert`, `SpatialCert.accepts_spatial`: every element access the render writes follows a check of its own slot or its loop's exit test, security row 4) is accepted, and a check recorded on another slot, a dropped check and an exit test taken against another list are rejected | that every call site and every host call of the program is listed in the witness (the producer reads them off the MIR it rendered); the runtime fs code a host call runs (proofs/TRUSTED_BASE.md, "Native fs host calls"); that each bounds event is an access or check the rendered Rust contains (the render records it where it writes the text), and that a loop exit test it reads as `e` compares a counter that starts at 0 and steps by 1 against that list's length;  that rustc keeps the MIR's balance in the binary; anything about a program off the floor (the standard-codegen fallback) |
| `scripts/witness-reinject.sh` | each re-injected lost instruction leaves a witness `almide-verify` rejects — five for `bounds` (the store route's check, the read route's, a stale #3345 fact, a `for` loop's read before its exit test, a helper byte loop's exit test), two for `init` (a lost list-literal store, a fill cursor that skips a slot), two for `fields` (a lost record field store, a lost variant tag store); the unpatched emitter's witness for the same program is accepted; `anchors`: each of 15 re-injected changed instructions whose recording call survives (a guard made dead, a slot store misplaced, a fill cursor doubled, a field offset shifted, a case field read outside its tag test, a count in bytes, a kill neither recorded nor applied, a zero-width Bytes room, loosened loop exit and string tests) leaves witnesses the proven checkers still accept and bytes `almide-anchor-check` rejects; `rc`: each of 22 re-injected RC changes that keep the recording (a release dropped, doubled, on another local, before its variable's last use) is accepted by `almide-verify` and rejected by the byte check | that a changed instruction the anchor check does not inspect is caught (the representation; an access no witness records) |
| `scripts/check-build-certifies.sh` | `almide build --target wasm` judges its own certificate with the linked `almide-verify` library on every build (#4836: no installed binary is needed, so none can be missing) and refuses to write an artifact whose certificate that library does not accept: the unpatched build writes the file; each re-injected lost bounds check makes the build exit 1 with `error[certificate-rejected]` and no file written, and makes `almide run --target wasm` refuse the module the same way; the refusal names a REJECTed witness, and the standalone `almide-verify` binary, handed the same program's bundle by `almide verify`, rejects it too | anything about a certificate the verifier finds INCOMPLETE (every witness accepted, some function declared uncertified): such a build is refused by default too, with no artifact written, unless `--allow-incomplete-verification` is given, which lets it pass with a `warning[verification-incomplete]` naming each uncertified function and records the bypass on the `Built` line (C-462) — held by `tests/verify_incomplete_refused_test.rs`, not by this drill, whose re-injected bugs are all REJECTs; that the library and the standalone binary agree beyond the re-injected bundles the drill compares; anything the certificate does not record (the rows above) |
| `proofs/corpus-wall.sh` | `lower_function` is total over the corpus: every function is `Ok` or an explicit `Unsupported` | that an `Ok` function has correct output |
| `proofs/output-parity.sh` | native and the structural wasm build agree, for the baseline set; the structural walls inside it are exactly the rows of `proofs/output-parity-walled-baseline.txt` (#2793) | anything outside that set |
| `scripts/check-contracts.sh` | every observable cross-target promise has executable evidence | that the promise is the right one |
| the greenfield parity gates (`ast_parity`, `check_parity`, `run_parity`, `backend_parity`, the WASI gate) | the ported parser / checker / interpreter / structural wasm leg reproduce, byte for byte, what the CLI built from the SAME commit prints (`--emit-ast`, `check --json`, `run --target wasm`) over the corpus; `scripts/check-parity-goldens.sh` regenerates the goldens from that binary in CI and fails on any row diff, so a golden cannot be hand-edited or recorded from a stale build (#2183) | that the CLI's own output is correct — the oracle is the tree under test, not an independent reference; correctness of the CLI is what the contract ledger, the kernel pin and the cross-target fuzz claim, and the legs' agreement is a port-fidelity claim only |
| the cross-target fuzz | no divergence found in N programs | no divergence exists |
| the E083 exit validator (`exit_plan.rs`, #1996) | every function's emitted exit windows implement its checked ExitPlan — each released credit decremented there, nothing carried or foreign decremented, the transfer instruction the plan names, no credit outstanding across a frame-replacing edge — read back from the wasm bytes, or the build stops with a compiler-defect diagnostic (never a wall, never a reroute) | that the plan's CONTENT is right (that is the credit harness and the witness); anything downstream of the bytes (wasmtime, the host) |
| the kernel-conformance pin (C-280) | the compiled family's observables equal the kernel-checked λ_almd trace, on both targets; the generated corpus matches the compiled evaluator's traces | that every almide program refines the kernel — only the fragment's image is pinned; corpus `.expected` values are evaluator-pinned (compiled Lean), not kernel-checked |

Reproduce all of it: `make verify-trust`.
