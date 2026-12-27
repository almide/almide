# Trusted base ledger (config management — tier-1 layer 7)

The flight-grade discipline: **naming exactly what is trusted is what lets the
rest be called "proven."** A reviewer reads this page to know the boundary. It
is the honest counterpart to the receipt's `C-PROVEN` claim.

**Two parts (ADR-0046 D2).** Everything from the toolchain pin through
*Use-relativized completeness* is the **runtime core**: the toolchain, the
allocator, the value representations, the code generator's conventions, and
what the Rocq development (`NativeCalls.v` and the rest) is about. It is the
language's proof boundary, trusted as the language itself, and no package can
add to it. The last part, *SDK modules: the trust debt*, is what is trusted of
the standard SDK's own native code (`fs`, `http`, `process`, …). That part is
a debt list that may not grow; each of its statements is a row of
[sdk-trust-debt.tsv](./sdk-trust-debt.tsv).

## Toolchain pin

| component | version | role |
|---|---|---|
| Rocq / Coq | **9.1.1** | kernel + `coqchk` independent re-check (canonical, local source build) |
| OCaml | **5.4.1** | extraction target (until CertiCoq) |

Reproduce every claim: `make verify-trust` (or `proofs/check.sh` + `proofs/gate.sh`).

**CI cross-version note (honest).** The `Trust Spine` GitHub Actions workflow
re-derives the whole spine on opam's Rocq **9.3** — rocq-core pinned to 9.3.0
(`ROCQ_CORE_VERSION`, also the cache key), with rocq-stdlib 9.2.0 (opam has no
9.1.1; the canonical pin above is a local source build). The proofs are
kernel-checked and **axiom-clean on 9.1.1, 9.2 and 9.3** — a cross-version
re-derivation, not a single-version artifact (a strength, not a gap). 9.3
reserves `is`, so no proof binds it (#3368). Rocq 9.2+
ships only the `rocq` driver, so CI provides `coqc`/`coqchk` as thin shims over
`rocq compile` / `rocq check` (the latter IS the Rocq Proof Checker — the
independent De Bruijn re-check is genuine).

## Build and run toolchain (#4010)

The proofs below are about Almide's checkers and models. The bytes that run
are produced and executed by tools no proof here covers, so each is trusted
by name and version. `scripts/check-toolchain-pins.sh` keeps this list equal
to what the workflows and `Cargo.toml` actually use
(`scripts/toolchain-pins.txt` is the machine-readable copy). A version used
but not listed fails, and so does a version listed but no longer used.

| component | version | what it does | what checks it independently |
|---|---|---|---|
| rustc | **1.97.0** (`RUST_TOOLCHAIN`) | builds the compiler, and compiles the native leg's generated Rust | nothing proves it. The native leg is compared byte for byte with the wasm leg on the contract corpus |
| LLVM | the copy inside that rustc (the 22.1 series for 1.97; `rustc -vV` prints it) | native code generation | as rustc |
| rustc (Ferrocene) | **1.95.0** | builds the generated Rust of the run-manifest corpus with stock rustc at the recorded Ferrocene upstream pin (#573) | compatibility evidence only; the qualified Ferrocene binary is not used by this lane |
| rustc (stable, perf) | **1.99.1** (`RUST_STABLE_TOOLCHAIN`) | builds the handwritten-Rust side of the perf ratio in `perf-ratchet` and `perf-profile-arm`; nothing shipped is built with it | the ratio gates themselves; pinning it keeps their baseline still |
| rustc nightly | **nightly-2026-08-01**, **nightly-2025-06-01** | coverage instrumentation (branch coverage, MC/DC) and Miri over `almide-str`; nothing shipped is built with them | — |
| zig, cargo-zigbuild | **0.17.1**, **0.25.0** | build the Linux release archives: `almide-linux-<arch>` linked against glibc 2.28, and `almide-linux-<arch>-musl` linked statically for musl with mimalloc as the allocator (#5411); nothing else is built with them | `scripts/check-glibc-floor.sh` refuses a glibc binary that needs a newer glibc, `scripts/check-static-linux.sh` refuses a musl binary that loads a shared library, and `linux-portability.yml` runs both in Alpine and four glibc distributions and over the spec corpus |
| wasmtime (embedded crate) | **51.0.2** | `almide run` / `almide test` on wasm, the fan workers | the stock CLI runs below |
| wasmtime (stock CLI in CI) | **51.0.2** | runs built `.wasm` artifacts in the CI gates, one version everywhere | the runtime `tests/wasm_vm_parity_test.rs` (REQ-VM-9) compares `almide-wasm-vm` against |
| almide-wasm-vm | this tree | a second, independent wasm interpreter (standard library only, no `unsafe`) for the Critical-profile surface | REQ-VM-9: every `spec/wasm_cross` fixture inside its five WASI imports runs equal to the stock runtime, and to native when it passes `--profile critical` |
| OS, libc, CPU | the CI runners' and the user's | everything | accepted, not checked |

**What CI fetches (security row 16).** Every binary or archive a workflow
or CI script downloads is checked against a sha256 stated in
`.github/pinned-downloads.txt` (`scripts/fetch-pinned.sh`). This covers
wasmtime, cargo-nextest, wasm-pack, zig, cargo-zigbuild, elan, the Lean toolchain and Node. A
first-party `latest` almide release is checked against its release
attestation instead. Every `git clone` checks out a 40-hex commit (codopsy),
the opam repository is pinned to a commit whose opam files carry each source
archive's checksum, and every third-party action is declared there with what
it fetches. `scripts/check-action-pins.sh` refuses anything else. Four
channels are trusted rather than pinned here:
- **rustup.** `dtolnay/rust-toolchain` runs it for an exact toolchain. rustup
  checks every component against the sha256 in that release's channel
  manifest, which static.rust-lang.org serves. The Rust release
  infrastructure is trusted, as rustc itself is.
- **apt and Homebrew packages** (binaryen, musl-tools, opam, wabt, valgrind,
  Vulkan drivers). These are checked against the distribution's signed
  package index, not against a digest stated here.
- **`actions/cache` entries.** Only this repository's own runs write them; a
  pull request's cache is scoped to its own ref. A cached release tarball is
  re-hashed by `fetch-pinned.sh` before use. An unpacked tree (the Lean
  toolchain under `~/.elan`, the codopsy binary keyed by its pinned commit,
  the opam root) is not.
- **Clones marked `# supply: head-tracked`.** In these the moving head is the
  thing being measured. The downstream canary tests each project at its
  default-branch HEAD: it is dispatch-only, its token is read-only, and the
  leg holds no secrets. The grammar drift check reads `almide-grammar` as
  data and never builds or runs it.

**Two engines.** wasm execution does not rest on wasmtime alone.
`almide-wasm-vm` shares no code with wasmtime, and REQ-VM-9 diffs it against
the stock runtime on the whole `spec/wasm_cross` corpus. Its scope is the
Critical-profile surface: an artifact that imports more than its five WASI
calls (fs, env, args) is refused at load, so for those artifacts wasmtime
remains the only engine.

**The embedded host is not a sandbox.** The core-module lane's
filesystem operations honor `[permissions] fs` grants; without that key they
retain access to the host filesystem. The p3 component lane
(`run_component`, `crates/almide-wasm-run/src/component_host.rs`) preopens
the granted roots, or the current working directory and temporary directory
when the key is absent, and inherits the environment. Wasm bounds the guest's memory
accesses, and the host bounds what the guest can make it allocate: one
linear-memory budget per run across all its instances, and every guest span
checked against memory before the host reads it (#4135). It does not bound
what the guest may ask the host to do. `docs/wasm/README.md` ("What the
embedded host grants") has the per-lane table. Filesystem scoping (#4022)
is implemented; it is not a general sandbox for every host capability.

**Floating steps (debt).** The remaining unversioned stable step is
`fuzz-nightly.yml:coverage-ratchet`, listed in `scripts/toolchain-pins.txt`.
Pinning it requires re-taking its measured baseline and deleting that ledger
entry. The two perf jobs use `RUST_STABLE_TOOLCHAIN`; see the table above.

**On a toolchain bump.** Raising `RUST_TOOLCHAIN` or a wasmtime version
changes a trusted component, so before it lands:

1. Read the upstream issues labelled `I-unsound` (rust-lang/rust) and the
   security advisories for wasmtime that are fixed or introduced between the
   two versions. Write in the PR which of them the generated Rust or the
   emitted wasm can reach. The generated Rust keeps its `unsafe` to
   `runtime/rs` and two compiler-emitted preludes (the region arena and the
   SIGPIPE setup, #4007), so a soundness bug in safe-Rust checking is the
   case that matters most.
2. Run the cross-target corpus and REQ-VM-9 on the new version. A difference
   is a finding, not noise.
3. Update `scripts/toolchain-pins.txt` and this table in the same PR. The
   gate refuses the PR otherwise.

**The user's rustc (#4110).** CI's pin says nothing about the toolchain on
the user's machine, and a std security fix reaches a native Almide binary
only if that toolchain has it (CVE-2024-24576: on Windows, `Command` running
a `.bat` / `.cmd` passed arguments through cmd.exe unescaped before 1.77.2,
which would re-open shell injection through `process.exec`). So every native
build (`almide run` / `build` / `test` / `bench`, the cdylib and install
routes) reads `rustc --version` before rustc or cargo runs, and refuses
anything below rustc 1.97.0 — `MIN_RUSTC` in `src/cli/rustc_floor.rs`, the
one place it is written: max(1.77.2, the `RUST_TOOLCHAIN` the generated code
is verified with). It is raised when a std fix Almide relies on lands; the
constant's comment lists the advisory each bump covers.
`tests/rustc_floor_test.rs` runs a fake rustc reporting 1.77.1 and one patch
below the floor (refused) and the floor (built and run), and checks this
paragraph and docs/specs/cli.md against the constant. Out of its reach: the
Ferrocene lane compiles emitted Rust with its own rustc directly, and a
binary already in the build cache is reused without a new check.

## The irreducible base (cannot be discharged by proof — "消えない底")

These four are trusted by necessity; everything else is proven against them:

1. **The Coq/Rocq kernel.** Decades of adversarial scrutiny; `coqchk` re-checks
   every `.vo` independently (the De Bruijn criterion). New logics have zero
   accumulated scrutiny — hence we borrow, not invent.
2. **OCaml extraction + the OCaml compiler — RETIRED as a trust root for the
   gate verdict (brick 6b, 2026-07-09).** The proven checkers still extract to
   OCaml (`ocamlopt`) as the FAST PATH, but every `gate.sh` row's verdict AND
   the entire corpus witness set are independently re-certified by the Rocq
   KERNEL itself: a generated assertion file inlines the witness bytes verbatim
   and `vm_compute` evaluates the proven checker inside the kernel-checked
   logic (`kernel_verify` in gate.sh; the batch oracle in corpus-wall.sh,
   measured ~4 min on the full 27k-object corpus). Binary/kernel divergence
   fails the build, and a TAMPER DRILL (a corrupted witness + a simulated
   divergent verdict, both caught) runs every build — so the Thompson hole no
   longer reaches a verdict: the kernel (item 1) carries it. Residual, honest:
   the extraction pipeline is trusted only for the convenience binary's
   correctness-as-fast-path (cross-checked), and `vm_compute`'s bytecode
   evaluator is part of the kernel's own trusted computing base as always.
   Upstream, verified extraction (MetaRocq, Rocq 9.1) and CertiRocq (the
   CertiCoq → Rocq 9.1 port, 2026) now EXIST — recorded as a future fast-path
   ratchet once the local (source-built 9.1.1, no opam) and CI (opam 9.2)
   toolchains align; neither is needed for the verdict.
3. **Hardware.** The CPU executes the machine code faithfully.
4. **ALS validity** — that the formal semantics captures the INTENDED meaning.
   This is the one item checked empirically (interp + dojo + use), never proved.

## Trusted representation invariants (gated, to be discharged)

A runtime fact that some reads rely on and that no proof covers yet. Unlike
the four items above, each row is meant to go: it names the issue that
replaces it with a checked certificate. Until then a gate keeps it honest, and
the row lists where it does not hold yet.

| invariant | the reads that depend on it | how it is kept | where it does not hold yet | discharge |
|---|---|---|---|---|
| **A String block's payload is valid UTF-8.** On the wasm leg, the bytes at `handle + 12`, whose length is at `handle + 4`, are well-formed UTF-8 (RFC 3629). Native Strings are Rust `String`s, and Rust keeps this invariant for them. | **U1**: these read continuation bytes after a lead byte and do not check the end: `__to_upper_cp` (stdlib/string_to_upper.almd), `__to_lower_cp` (string_to_lower), `__cls_cp` (string_class), `__trim_cp` (string_trim), `__ws_all` (string_first_last), `__jp_cp` (json_parse), `__rx_cp` (regex_engine). **U2**: in these, a lead byte's width moves a pointer or sizes a copy, unchecked against the end: `string.first` / `string.last` (`__cp_len` + `__copy_n`, string_first_last), `__pad_copy` (string_pad), `__rev_copy_n` (string_reverse; it writes each character at the output's tail), `__copy_bytes` (string_chars), `__rep_copy` (string_search; the empty-needle replace walks character starts), and the regex engine's `__rx_eol` / `__rx_bol` / `__rx_back` / `__rx_at_boundary` / `__rx_copy`. **U3**: these size an output block from UTF-8 widths: the case mappers' `alloc_str(blen * 3 + 8)` (string_to_upper, string_to_lower) and `__jp_utf8_write` (json_parse) into a span-sized block. | `proofs/utf8-producers.toml`, gated by `scripts/check-utf8-producers.py` (CI `checks`; `--self-test` is its kept drill). It ledgers every producer that can put bytes into a String block, and the row set is derived from declarations: the public stdlib signatures, the host op declarations, the self-hosted `prim.*` calls, the `prim.alloc_str` minting sources and the emitter's helpers. A new producer without a row fails. Each row either validates or builds by construction, and cites a test that feeds invalid bytes (`spec/stdlib/utf8_*_producers_test.almd` on both targets, `tests/utf8_host_boundary_test.rs`). | The ledger's `open` rows, shrink-only under `open_ceiling`. On the stock preview-1 shim, these hand raw host bytes to the guest: environment values, `env.vars`, argv, the working directory, the temp root, the temp creators' paths, and directory names (ops 10, 11, 21, 23, 26, 28, 29, 33, 39, 77, 122). The component shim's string http client (ops 43–49) stages the body unchecked. `fs.write_bytes`'s self-hosted body copies a Bytes payload into a String block internally (stdlib/fs_write_bytes.almd). | #4395 |
| **A payload moved out of an owned `Option`/`Result` carrier is the only thing left holding it once the carrier is freed flat.** On the wasm leg, `!` in tail position (and `?`, and `??` on a `Result`) loads the payload of an owned carrier, frees the carrier block without releasing its children (`$dec_flat`), and returns the payload. If another value still held the carrier, that holder later releases the payload a second time. | `lower_try_unwrap`'s owned paths and the owned `ToOption` / `UnwrapOr` paths in `crates/almide-wasm/src/data_unwrap.rs` and `data.rs`. A non-tail `!` is bound to a name first (`arg_temps.rs`) and shares its payload instead, so the take happens only where the payload is returned. | The emitter makes the carrier unique first (`own_carrier_alone`: the type's copy-on-write helper, which copies the block and retains the payload only when the block is shared). `tests/wasm_shared_carrier_unwrap_test.rs` runs the shape that trapped on v0.71.2 (#5387) and the freed-bytes print of #5347; `crates/almide-wasm/tests/carrier_cow_anchors.rs` holds the program to the anchor and RC checks. | The checkers do not hold it. The bytes cannot tell a handle payload from a scalar one (both are a 4-byte load), and the payload is returned, so a rule asking for a uniqueness step before the take would refuse sound code such as `g(o)!` over an `Option[Bool]`, or would have to trust a type claim of the emitter (#5393). | #5398 |

## Axiom ledger (the "Print Assumptions ⊆ standard" gate)

The spine has 185 audited theorems; `proofs/check.sh` fails when this number differs from the measured count.

Every theorem rests on **nothing but the kernel** — `Print Assumptions` reports
*Closed under the global context* for all of them (no `Admitted`, no extra
axioms). Verified by `proofs/check.sh`. The table itself is **claim-drift-gated**
(`check.sh`'s claim-drift gate, #34 / indicator ⑤): every theorem named below is
mechanically confirmed to be a constant the kernel re-checker (`coqchk`) actually
verified, so a public claim in this ledger can never drift past what is proven (a
fabricated row fails the gate). The table is a representative sample of the spine:

| theorem | file | assumptions |
|---|---|---|
| `check_sound` | OwnershipChecker.v | Closed under the global context |
| `check_all_sound` | OwnershipChecker.v | Closed under the global context |
| `check_cert_sound` | OwnershipChecker.v | Closed under the global context |
| `check_reuse_sound` | OwnershipChecker.v | Closed under the global context |
| `check_clc_unroll_sound` | OwnershipChecker.v | Closed under the global context |
| `eager_copy_refines_safety` | ALS.v | Closed under the global context |
| `mrun_tracks_exec` | RuntimeModel.v | Closed under the global context |
| `alloc_not_live` | FreeList.v | Closed under the global context |
| `region_window_reuse_safe` | FreeList.v | Closed under the global context |
| `region_reset_leaves_no_free_into_the_region` | FreeList.v | Closed under the global context |
| `pinned_stays_immortal_forever` | FreeList.v | Closed under the global context |
| `p_region_reset_preserves_PINV` | FreeList.v | Closed under the global context |
| `reuse_restores_rc_1` | FreeListRc.v | Closed under the global context |
| `reuse_hands_back_a_zero_count_block` | FreeListRc.v | Closed under the global context |
| `double_release_traps` | FreeListRc.v | Closed under the global context |
| `r_region_reset_preserves_RINV` | FreeListRc.v | Closed under the global context |
| `rc_dec_prog_realizes_rt_dec` | WasmRcDec.v | Closed under the global context |
| `rc_inc_bytes_encode_the_instruction_tree` | WasmEncode.v | Closed under the global context |
| `rc_inc_bytes_execute_to_rt_inc` | WasmExec.v | Closed under the global context |
| `rc_dec_bytes_trap_on_zero` | WasmExec.v | Closed under the global context |
| `rc_dec_bytes_frees_when_one` | WasmExec.v | Closed under the global context |
| `make_unique_yields_unique` | CowSafety.v | Closed under the global context |
| `check_fill_sound` | CallModes.v | Closed under the global context |
| `check_modes_cert_sound` | CallModes.v | Closed under the global context |
| `check_bc_unroll_sound` | OwnershipChecker.v | Closed under the global context |
| `check_xc_unroll_sound` | OwnershipChecker.v | Closed under the global context |
| `check_line_abort_sound` | OwnershipChecker.v | Closed under the global context |
| `check_xc_abort_sound` | OwnershipChecker.v | Closed under the global context |
| `check_xc_no_resurrection` | OwnershipChecker.v | Closed under the global context |
| `check_line_prefix_safe` | OwnershipChecker.v | Closed under the global context |
| `check_xc_drained_sound` | OwnershipChecker.v | Closed under the global context |
| `take_handover_sound` | OwnershipChecker.v | Closed under the global context |
| `probe_exclusive` | UniqueTake.v | Closed under the global context |
| `take_preserves` | UniqueTake.v | Closed under the global context |
| `retain_preserves` | UniqueTake.v | Closed under the global context |
| `release_walk_once` | UniqueTake.v | Closed under the global context |
| `take_then_release` | UniqueTake.v | Closed under the global context |
| `shell_preserves` | UniqueTake.v | Closed under the global context |
| `retain_all_preserves` | UniqueTake.v | Closed under the global context |
| `shell_arms_join` | UniqueTake.v | Closed under the global context |
| `a_slot_left_leaks` | UniqueTake.v | Closed under the global context |
| `merge_subset_sound` | Subset.v | Closed under the global context |
| `subset_check_fast_sound` | Subset.v | Closed under the global context |
| `rc_inc_bytes_isa_effect` | WasmDecode.v | Closed under the global context |
| `rc_dec_bytes_isa_traps` | WasmDecode.v | Closed under the global context |
| `rc_dec_bytes_isa_frees` | WasmDecode.v | Closed under the global context |
| `memory_safe_iff_clauses` | MemorySafe.v | Closed under the global context |
| `check_trace_sound` | MemorySafe.v | Closed under the global context |
| `check_trace_complete` | MemorySafe.v | Closed under the global context |
| `rc_check_gives_temporal` | MemorySafe.v | Closed under the global context |
| `unguarded_rc_check_misses_resurrection` | MemorySafe.v | Closed under the global context |
| `unsigned_ge_excludes` | SpatialCert.v | Closed under the global context |
| `run_sound` | SpatialCert.v | Closed under the global context |
| `accepts_spatial` | SpatialCert.v | Closed under the global context |
| `unchecked_run_not_spatial` | SpatialCert.v | Closed under the global context |
| `check_bounds_cert_sound` | BoundsCert.v | Closed under the global context |
| `typed_core_memory_safe` | CoreSafe.v | Closed under the global context |
| `unchecked_index_not_safe` | CoreSafe.v | Closed under the global context |
| `certified_spatial_temporal` | Certified.v | Closed under the global context |
| `certified_with_bounds_cert` | Certified.v | Closed under the global context |
| `certified_memory_safe` | Certified.v | Closed under the global context |
| `shared_list_survives_mutation` | CoreSafe.v | Closed under the global context |
| `missing_inc_is_use_after_free` | CoreSafe.v | Closed under the global context |
| `box_frees_and_keeps_content` | CoreSafe.v | Closed under the global context |
| `box_store_without_share_is_use_after_free` | CoreSafe.v | Closed under the global context |
| `site_window` | InitCert.v | Closed under the global context |
| `sited_init` | InitCert.v | Closed under the global context |
| `sited_alloc_ok` | InitCert.v | Closed under the global context |
| `certified_sited_memory_safe` | InitCert.v | Closed under the global context |
| `reorder_memory_safe` | InitCert.v | Closed under the global context |
| `check_init_cert_sound` | InitCert.v | Closed under the global context |
| `fill_window` | InitCert.v | Closed under the global context |
| `rsite_window` | FieldCert.v | Closed under the global context |
| `ftrace_safe` | FieldCert.v | Closed under the global context |
| `fields_memory_safe` | FieldCert.v | Closed under the global context |
| `check_fields_cert_sound` | FieldCert.v | Closed under the global context |
| `path_sound` | GuardPath.v | Closed under the global context |
| `acquire_alt_sound` | GuardAcquire.v | Closed under the global context |
| `rcert_sound` | GuardAcquire.v | Closed under the global context |
| `acquire_frame_sound` | GuardAcquireNone.v | Closed under the global context |
| `acquire_none_sound` | GuardAcquireNone.v | Closed under the global context |
| `release_sound` | GuardRelease.v | Closed under the global context |
| `release_frame_sound` | GuardReleaseNone.v | Closed under the global context |
| `release_none_sound` | GuardReleaseNone.v | Closed under the global context |
| `release_refused_sound` | GuardReleaseNone.v | Closed under the global context |
| `sigs_ok_sound` | GuardSigs.v | Closed under the global context |
| `sigs_all_ok` | GuardSigs.v | Closed under the global context |
| `path_false_refutes` | GuardPathFalse.v | Closed under the global context |

## Known limitations (what is NOT yet proven — recorded, not hidden)

**What "memory safe" means here (#4013).** `MemorySafe.v` is the one
definition: over a heap trace (alloc / store / load / inc / dec, each naming a
block), every load and store is inside its live block (SPATIAL), nothing
touches a freed block and no allocation hands out a live one (TEMPORAL), every
byte read was written since allocation (INITIALIZATION), and every access uses
the block's representation (TYPE). A decidable trace checker is sound and
complete for it (`check_trace_sound` / `check_trace_complete`). Of the four
clauses, the spine's earlier theorems reach only TEMPORAL:
`rc_check_gives_temporal` derives it from the guarded RC check plus the
allocator's freshness (`FreeList.alloc_not_live`). SPATIAL, INITIALIZATION and
TYPE have no counterpart in any other file, except that `SpatialCert.v`
(#4005) proves a static bounds-check certificate checker sound for SPATIAL
(and TYPE) over the element reads and writes of fixed-length list blocks:
`accepts_spatial` — every run of an accepted certificate, at every loop count,
arm and reassigned i64 index, is `Spatial` — with the emitter's one unsigned
compare excluding negative indices (`unsigned_ge_excludes`). `BoundsCert.v`
puts the certificate's byte parser inside the proof and extracts
`check_bounds_cert` (driver mode `bounds`, `check_bounds_cert_sound`), and
the structural wasm leg emits it per build as the `bounds` witness (crates/almide-wasm/src/witness_bounds.rs) for every index-operator access — each `xs[i]` read and store of a list and each `b[i]` read and store of Bytes, the fact candidates of #3345 in their stretch and every other access under a fresh slot of its own — with the check recorded where the compare is emitted and the access where the load or store is emitted; almide-verify and proofs/structural-wall.sh judge it with the extracted checker and the kernel, and scripts/witness-reinject.sh bounds re-injects five lost-instruction bugs into the emitter and requires each witness rejected. Coverage on the certified corpus (trust-spine run 44227745821, 2026-11-18): 1390/1390 bounds witnesses of 1054 fixtures accepted, recording 2841 reads and 189 writes against 1095 emitted checks and 1470 loop exit tests in 501 non-empty witnesses; on the first measurement (trust-spine run 40085282713, 2026-10-24) 954/954, with 365 reads and 82 writes against 434 emitted checks in 93 non-empty witnesses — before this every-access recording, 5 witnesses were non-empty. Since #4011 (d) each bounds and init event also carries an ANCHOR into the shipped module, and `almide-anchor-check` (crates/almide-anchor-check — wasmparser's decoder and validator, no compiler code; itself trusted, with its accept/refuse unit modules and 15 byte-level drills, `scripts/witness-reinject.sh anchors`) requires every located event to be the instruction it names on every structural-wall artifact: a check an unsigned compare opening an `if` that aborts, an access a load or store, a site's allocation size and its stores' width, offset and address local with no branch out and no unrecorded store, a fill's exact countdown. Since sec-rows-2-3-4 (2026-10-27) the compare's OPERANDS are checked too (crates/almide-anchor-check/src/operands.rs): each located access is held to its slot's check over the shipped instructions — same index, `len / S` of the block it addresses in its own slot size, within one slot, the check dominating, and no change of the index or the list between (a write only by the list's own copy-on-write judge, whose calls the anchor file's `judges` line locates; no other call handed the list; no store of its count word) — the hoisted count and the payload pointer included, which also checks what the kills stood for; 2519 of 2519 located accesses on the 1054-fixture corpus (trust-spine run 44227745821), and the operand drills in `scripts/witness-reinject.sh anchors`. TRUSTED: that a located judge call is a copy-on-write judge (returns a block of its argument's count), that only a call handed a block shrinks it in place, the representation, that the anchor file's `alloc` index is `$alloc`, and every heap access outside the index operator and the string reads below (#4281), which no witness records. And
at the SOURCE level, `CoreSafe.v` (#4014) gives a typed core of Almide (ints,
bools, int lists with value semantics, `let`, assignment, element store,
`if`, `while`, indexing with its bounds check, `if` expressions and
recursive one- and two-argument functions, the two parameters distinct and
each argument given back in order when the call returns) a big-step semantics that
emits the heap trace — with reference counting: a shared read increments,
a consumed operand, an overwritten variable and a returning call's
parameter decrement, a block whose count reaches zero is freed, and freeing
a box (a block whose one slot holds any value) gives back what its slot
held — and
proves `typed_core_memory_safe`: every finishing or
check-aborted run of a well-typed core program is `MemorySafe`, all four
clauses, for any function table whose bodies are well typed. It is a core
(no closures, records, strings, multi-argument calls; a binding is released
when overwritten, not at scope end, so the rest leaks;
terminating and aborting runs only), and nothing ties it to the compiler's
lowering. `Certified.v` composes the two per-build certificates on ONE
trace: `certified_with_bounds_cert` — the guarded RC check accepting every
block's stream, a fresh allocator, layout-true allocations, and the trace's
accesses being a run of an accepted bounds certificate give `Spatial`,
`Temporal` and `WellTyped`; `certified_memory_safe` adds INITIALIZATION from
one more hypothesis, the constructor discipline (every allocation is
immediately followed by the store that initializes its whole extent).
`InitCert.v` (#4013) replaces that hypothesis and the layout one
(`alloc_ok`) with a per-build certificate: a construction site (an
allocation's header, slot width, slot count and representation, then the
slots it stores) is accepted when every slot is stored and none past the end;
`site_window` proves an accepted site's window MemorySafe and leaves its block
initialized over its whole extent; `sited_init` and `sited_alloc_ok` give
INITIALIZATION and the layout of every allocation in a trace built from
accepted sites; `certified_sited_memory_safe` composes the RC certificate,
the bounds certificate and the sites into `MemorySafe`, all four clauses,
with no hypothesis about initialization or layout left; `reorder_memory_safe`
proves MemorySafe invariant under swapping adjacent events on different
blocks, so a site's window may interleave with its elements' own events;
`check_init_cert_sound` puts the byte parser inside the proof (driver mode
`init`); `fill_window` extends it to a LOOP FILL — a block sized from a
run-time count and filled by a countdown loop — accepted when the loop counts
down the same local the block was sized from and its cursor advances by one
slot, and then MemorySafe and initializing at every count. The structural leg
emits the `init` witness per build for every list literal and every range
list (a loop fill) (crates/almide-wasm/src/witness_init.rs) and proofs/structural-wall.sh
judges it with the extracted checker, the kernel and almide-verify (on the
certified corpus, trust-spine run 44227745821: 3655 sites in 640 non-empty
witnesses, all accepted). Blocks of a fixed size (records, tuples, variants,
Option and Result blocks, JSON values, closures) are recorded by the fields
witness below, not by this one. Blocks sized at run time (strings, copies,
the results of `list.map` and its kin, map storage), the runtime's own
routines and some fixed-size sites record nothing yet, so `sited` — every allocation a recorded site — holds of
a run only when all its allocations are list literals or ranges. TRUSTED: the recording
discipline, and that a site's block stays private until its last store. And
no certificate carries a trace yet, so the theorem the definition is for — `K(c, a) accepts ⟹ MemorySafe a`
for a shipped artifact `a` — is still open (#4005, #4006, #1696). Until it is
proven, "memory safe" is a claim about the trace model, not about the bytes.

**Element takes (ADR-0034).** A wasm `list.map`, `flat_map`, `filter_map`,
`filter`, `fold` or `for` over an owned temporary tests once that nothing else
holds the list, then moves each element out of its slot into the callback, the
loop body or the filtered result, or retains it when the list is shared. The list's line
records the probe `u`, the element's line the take `k`.
What is proven: an owned credit plus a count of 1 leaves no other holder, both
arms leave the same credit, and the release walk frees each element once
(`UniqueTake.v`); a probed line is only released afterwards
(`OwnershipChecker.v` `drained`). What is checked by the unverified
`almide-anchor-check` (`rc/take.rs`): the `u` is the shipped count test, the
`k` empties the slot its element was loaded from under that test's flag, the
other arm retains the element, and the list is read nowhere else before its
one release. What stays trusted: the release walk skips an emptied slot, and
the compiled test is the model's.
A `match` on a dying `let`, or on a parameter the function owns, takes every
handle of its case at once and frees the
block without a walk, or retains them all and releases the block when it is
shared. What is proven: the free changes no element's count and loses no credit,
both arms leave the frame the same credits, and a slot left behind would leak
(`UniqueTake.v` `shell_preserves`, `retain_all_preserves`, `shell_arms_join`,
`a_slot_left_leaks`). What is checked by `almide-anchor-check` (`rc/shell.rs`):
the slots taken are the ones the block's own release routine releases, read off
its shipped body, under the test of the case, and the block is not read after it
is freed.

**Region purity (#1961).** A region window (`consume(produce(scalars))` on
the structural leg) parks its temporary and rewinds the allocator at its
`RegionRestore` instead of releasing each block; the ownership witness
records that temporary as `iw` (the reclaim `w`, certificate format v9).
What is proven: a `w` folds like a release (`OwnershipChecker.v` `Reclaim`;
`RuntimeModel.v` `reclaim_steps_like_dec`), and a restore over a window that
frees only blocks allocated after its save returns every block the window
handed out (`RuntimeModel.v` `region_restore_reclaims`, given the premise
`frees_above`). What is checked: each `w` names a shipped restore in its own
window, the heads copied back, the bump pointer reloaded from the save block
and the save block freed by a call that is no RC call of the frame
(`crates/almide-anchor-check/src/rc.rs` `reclaim_holds`). What is trusted:
the premise itself, that the window IS pure. It rests on the emitter's
classification, `crates/almide-wasm/src/region.rs` `region_pure_fns` (the
pure set, a greatest fixpoint over the pure vocabulary) and
`region_window_opens` (the consumer in the pure set with a scalar result,
exactly one heap argument, a call to a pure producer over scalar arguments,
and every other argument scalar; a declared `scoped` entry is held to the
same set by `scoped_entry_window`). No checker re-derives it: a wrong
classification would let the restore reclaim a block the outer program still
holds, a use after free.

**Record, tuple and variant fields (#4013 TYPE clause, #4279).** A field is
read and written at a CONSTANT offset with no check, so it is in bounds and
initialized exactly when its block was built with the layout the access
assumes. `FieldCert.v` adds the layout-typed construction site and the field
access as a third per-build certificate, `fields`: a layout table (per kind —
a record or tuple, or one case of a variant — its payload size and each
field's offset and width, a variant case's field 0 its tag word), sites that
must store every field of their kind, accesses that must name a declared
field, and tag reads that must be field 0 of every case. `rsite_window` proves
an accepted site's window MemorySafe and leaves its block of the layout with
every field initialized; `ftrace_safe` proves every event on a block of a
recorded kind MemorySafe in a trace whose allocations of such blocks are
accepted sites and whose loads and stores of them name declared fields of
their kind, given TEMPORAL; `fields_memory_safe` composes that with the other
certificates' clauses for every other block into `MemorySafe`;
`check_fields_cert_sound` puts the byte parser inside the proof (driver mode
`fields`). The structural leg emits the witness per build
(crates/almide-wasm/src/witness_fields.rs) for record, tuple and variant
literals and constructors, Option and Result blocks, member and positional
reads, a dying read's slot take, pattern tests and binds and spread
overwrites, and for the CONSTRUCTION only of JSON values, closures, the
Options and pairs the list, map and option functions build, and accumulators
that start empty (a site with no fields; it says nothing about what is
appended later). A site whose stores sit in the two arms of an `if` (a JSON
value read as another type) and a block left on the stack without a local
(`map.new`) do not fit the format and stay unrecorded.
`almide-anchor-check` holds every located event to the shipped bytes against
the SAME layout table: the allocation's payload size, each store's and each
access's width and offset, a variant site's tag store of its own case, and
each variant CASE field's read to a tag test of its own address that
guards it (an enclosing `if` whose condition implies `tag == C`, the address
the same variable or the same field re-loaded with nothing that may write
memory between; a call only when the callee's body writes none, a fixpoint
over the module). On the 1054-fixture certified corpus (trust-spine run 44227745821): 1054/1054
`fields` witnesses accepted by all three verdicts and FIELDS OK on every
artifact — 4338 sites / 9355 stores, 5882 field accesses (576 variant case
fields held to their tag test), 642 tag reads. TRUSTED: that a block's static type is its layout (the
representation, trusted already for the bounds and init witnesses; the IR is
cast-free and FieldAssign is refused),
and the one row #4279 adds (owner ruling, 2026-10-30):

> **TRUSTED (#4279): nothing rewrites a variant block's tag word after its
> construction window.**
> Scope: only the case a variant CASE-FIELD read relies on. Both ends are
> checked on the bytes: the construction site records its tag store as field
> 0 and `almide-anchor-check` requires that store to store the site's own case
> constant; every recorded case-field read must sit under a tag test of its
> own address for that case (`operands.rs` `case_guarded`). What is trusted is
> only the span between them — that no instruction stores to the tag word in
> between — because the heap model (`MemorySafe.v`) carries no values. Tag
> reads themselves need no such row: field 0 is the tag word in every case
> (`ITag`). The drill `case-field-unguarded` (scripts/witness-reinject.sh
> anchors) moves a case field's read above its test and must read ANCHORS
> REJECT.

The runtime's own routines over these blocks (typed drop, copy,
equality, comparison, display bodies) record nothing yet (#4278), and a
nullary case is a static pool block outside the allocation model.

**String bytes (#4281).** Every byte the structural leg's string surfaces
read in user code (`get`, `first` / `last`, `capitalize`, `to_codepoint`,
`to_list`, `reverse`, `lines`, `pad_*`, `starts_with` / `ends_with`,
`strip_prefix` / `strip_suffix`, `io.read_line`) is recorded in the
`bounds` witness, slot of one byte, with the test the surface ALREADY
emits — no test is added for the record, and the shipped bytes of the
1030 corpus and perf artifacts are identical to the merge base's or
smaller (1021 identical, 4 shrink by 27 B in all, 5 differ only in a local
index). No new event and no new Rocq clause: each test is a `c` or an `e`
of `BoundsCert.v`, and what makes it cover its read is checked on the
bytes by `almide-anchor-check` (operands.rs `covers`), one rule per fact:
- the surface's own `idx >=u len(s)` / `len(s) == 0` opening an `if`, the
  read (`s + idx` / byte 0) in its `else` — `c` anchored at the `if`;
- a byte loop's exit test `k >=u n; br_if` over `n = len(s)`, or over an
  `n` an enclosing test bounds by it (`n >u len(s)` or `len(s) != n`, the
  loop in its `else`): `k < n <= len(s)`;
- a suffix read at `(len(s) - n) + k` under the same two facts:
  `len(s) - n + k < len(s)`;
- the byte before a cursor, `s + k - 1`, under the exit test and a test
  making `k` positive (`k >u x`, then-arm): `0 <= k - 1 < len(s)`;
- a cursor WALKING DOWN, exit `p == 0; br_if` (by induction over the loop):
  on entry `p = len(s)` or, in the `else` of `len(s) == 0`, `len(s) - 1`;
  every write of `p` in the loop is `p - 1` after the exit test; the read
  is `s + p` or `s + p - 1` with the two offsets adding to at least one;
- a fresh block's own size: `i32.const N; call $alloc` (a `c` anchored at
  the call), the read inside its N bytes (a live block's allocation never
  changes size; its liveness is the ownership witness's).
Each reads `s`'s count unchanged from every `len` read to the access (the
existing count rule), and a loop-guarded read must lie inside its loop.
On the 1001-fixture certified corpus (GCE, e23e4ea28): 1001/1001 bounds
witnesses accepted by all three verdicts, recording 1083 loop exit tests
(429 before) and 850 emitted checks, and ANCHORS OK on every artifact with
1899 located accesses held to their guards (1018 before); on the
1054-fixture corpus of trust-spine run 44227745821, 1470 loop exit tests, 1095
emitted checks and 2519 located accesses.
The drills `string-test-one-byte-loose`, `string-loop-exit-loosened` and
`string-prefix-length-test-loosened` (`scripts/witness-reinject.sh
anchors`) each read ANCHORS REJECT, and 33 accept/refuse modules sit in
`crates/almide-anchor-check/tests/string_bytes.rs`. The runtime helpers'
byte loops in the same shape are recorded too (#4005,
`witness::bounds::helper_loop_exit`): the char count (`$str_len_chars`), the
codepoint offset's continuation walk (`$cp_off`), the UTF-8 check of
`bytes.to_string` (its lead byte) and `err_text`'s byte walk — each read `e N a N` on its loop's
exit `k >=u len(s); br_if 1`, the payload offset in the address (`s + 12 +
k` at memarg offset 0, which almide-anchor-check reads as the same byte as
`s + k` at offset 12). A helper body that does not ship records nothing.
Not recorded: the rest of the string routines' own bodies, runtime routines
owed to #4278's per-helper certificates — 21 byte reads in the emitter's
helpers (runtime.rs 4, runtime_str.rs 6, utf8_helpers.rs 4, kmp.rs 4,
value_helpers.rs, json_helpers.rs, map_index.rs 1 each; the empty
separator's split reads its lead byte after handing the string to
`$str_len_chars`, which the count rule refuses) and 120 `prim.load8` in the 24
self-hosted `stdlib/string_*.almd` bodies.

LOOPS EMITTED AS ONE CLOSED LIST (runs.rs). Three source loops over a list of
8-byte slots that hold no handle are not lowered round by round: the exchange
of two ends walking inwards, `dst[i] = src[i]` over `0..<n`, and
`xs[i] = xs[i + 1]` over `0..<n`. Each tests its whole range once and then
walks pointers, so no per-access compare ships and no `bounds` event is
written for its accesses. The emitter names the test's position on the anchor
file's `swaps`, `copies` or `shifts` line, and `almide-anchor-check` matches
every instruction from the first operand of that test to the loop's `end`
against a fixed list, locals included; any other instruction rejects the
artifact (`crates/almide-anchor-check/tests/runs.rs` changes the lists one
instruction at a time). What is trusted, and proved nowhere: that a list so
matched stays inside `[block + 12, block + 12 + len)`, argued in the checker's
header; that the block in the pointer's local is the live, unshared block the
copy-on-write judge in front of the list returned; and the checker's matching
itself, which is unverified Rust. These accesses are not windows and not loop
proposals, so the kernel does not judge them. A round the test does not cover
runs in the ordinary loop, with its ordinary checks.

The native leg does the same for the exchange of two ends and the element copy
(`crates/almide-mir/src/render_native_swap_runs.rs`). The exchange goes to
`almide_list_flip` (`runtime/rs/src/list.rs`), which tests the range once,
aborts as the loop's first round would, and cuts a safe slice. Its one `unsafe`
block, listed in `proofs/runtime-unsafe-allowlist.toml`, runs for 32 elements or
fewer, and Miri runs every one of those lengths on each PR
(`scripts/miri-list-flip.sh`); a longer run goes to the safe `slice::reverse`. A
copy of more than 512 elements that is in range goes to the safe
`copy_from_slice`, and any other keeps its loop. What is trusted: that the
renderer's match of each loop's lines is exact, and that block.

GUARDED ACCESSES FROM THE BYTES ALONE (`proofs/GuardWindow.v`). Everything
above rests on almide-anchor-check, which is unverified Rust. For one shape
that trust is not needed. A WINDOW is a straight-line run of a function's
shipped instructions that ends in a load or a store: the compare, its
aborting arm (`if ... unreachable end`), the address arithmetic and the
access, with nothing in between that writes memory, calls, or branches.
`GuardWindow.v` decodes a window from the module's own bytes, runs it
symbolically from an empty stack and accepts when the address is `base + 12
+ idx * S + o` (`o + width <= S`) under a compare the window aborted on that
leaves `idx <u len / S`, `len` being the word the window itself read at
`base + 4`. `window_sound`: in every run of an accepted window that reaches
the access (any locals, globals, memory and stack beneath, with the
machine's 32- and 64-bit wrap-around), the access touches only
`[B + 12, B + 12 + len)`, for `B` the value of the base expression and `len`
the word at `B + 4`, as long as that range lies in the 32-bit address space.
No witness and no anchor file is read. `proofs/structural-wall.sh` has the
cutter (`almide-anchor-check --windows`, window.rs) sweep EVERY load and
store of every artifact it judges, and the Rocq kernel compute `window_ok`
on each proposed window's bytes (`proofs/check-shipped-windows.sh`); a
proposal the kernel refuses fails the gate, and so does a count below the
leg's floor (`proofs/shipped-windows-floor.txt`), so a change that moves a
count out of its window (a hoisted length, a call between the compare and
the access) shows as lost evidence. The floor counts the whole list, so it
is judged on a full run (a push to develop or main, a tag, a manual run, a
PR into main); a PR into develop runs a 1-in-k slice of the list
(`ALMIDE_CI_SLICE`), where every proposal is still judged and the count is
printed with no verdict against the floor, so evidence lost outside the
slice shows on the push to develop, not on the PR. The same holds for the
two floors below. Trusted for it: the meaning the proof
gives nine instructions (`usem` / `bsem`: i32 add, mul, shl, div_u, shr_u,
ge_u, i64 ge_u, wrap, extend_u), that any other one-byte numeric
instruction is a function of its operands, that a load reads memory and
changes nothing, and that an arm with no branch that ends in `unreachable`
does not fall through; that a window's bytes are bytes `[lo, hi)` of the
module with `lo` and `hi` instruction boundaries of one function body at one
control depth, which is no longer the cutter's word alone
(`proofs/check-shipped-slices.sh`, below); and, as everywhere here, that the base
is a live block whose word at `+ 4` is its payload length. An access whose
count was read before a loop, or with a copy-on-write judge's call in front
of it, is not a window and stays with the rules above.

ACCESSES INTO A BLOCK JUST ALLOCATED, FROM THE BYTES ALONE
(`proofs/GuardFresh.v`). The init and fields rules above are almide-anchor-check's,
and they hold an event to an instruction by shape. For the commonest of those
accesses the kernel judges the shipped bytes itself. Where a function
allocates a constant size into a local (`i32.const n ; call $alloc ;
local.set x`, or `local.tee`), leaves that local alone, and then reads or
writes at `x` plus a constant, `GuardFresh.v` takes three consecutive byte
strings: it decodes the first (`fresh_pre`), scans the second with the
length of every instruction (`scan_keep`: none assigns `x`, the nesting never
drops below its starting depth and ends at it; calls, stores and whole
blocks may lie there), and runs the third symbolically in the window
language. `fresh_sound`: if `fresh_ok` accepts, the first string decodes to
the allocation of `n` bytes into `x`, the scan holds, and every run of the
third string that reaches its access (any locals, globals, memory and stack
beneath, with 32-bit wrap-around) touches only `[p, p + 12 + n)`, for `p`
the value of `x` when the third string starts, as long as that range lies in
the 32-bit address space. No witness is read, and the anchor file gives one
number, the allocator's function index. `proofs/structural-wall.sh` has the
cutter (`almide-anchor-check --fresh`, fresh.rs) propose EVERY access of the
shape, testing no bound, and the Rocq kernel compute `fresh_ok` on each
distinct triple (`proofs/check-shipped-fresh.sh`): a store past its block is
a proposal the kernel refuses and fails the gate, and so does a count below
the leg's floor (`proofs/shipped-fresh-floor.txt`; on a full run, as for the
windows floor above). Trusted for it: what the
window language trusts above; that an instruction the scan lets through
leaves the local alone (only `local.set` and `local.tee` assign one) and
that the third string is reached only through the first, an argument from
the instruction set and structured control and not a theorem; that the
three strings are consecutive bytes of one function body cut at instruction
boundaries (`proofs/check-shipped-slices.sh`, below, re-derives them); that
the function at the allocator's index
returns a block of `12 + n` bytes, which `proofs/check-shipped-routines.sh`
ties to the proven allocator tree, itself proved over unbounded integers;
and it says nothing about whether the block is still live at the access. An
access through a copy of the pointer, into a block of computed size, or
with the allocation at another control depth is not proposed and stays with
the rules above.

THE READS A LOOP'S EXIT TEST GUARDS, FROM THE BYTES ALONE
(`proofs/GuardLoop.v`). A `for` over a list or a string reads the count once,
before the loop, into a local, and every turn tests its counter against that
local and leaves the loop when it is not below; no window holds both the
length read and the access. `GuardLoop.v` takes four consecutive byte
strings: the capture (`local.get b ; i32.load 4 ; [i32.const s ; i32.div_u ;]
local.set n`), everything up to the exit test, the test and the access (a run
in the window language, in which a `br_if` is read as an exit: past it its
condition was zero), and everything from there to the `end` of the outermost
block opened since the capture. `loop_core` decodes the capture (`loop_pre`),
runs GuardWindow's check on the capture's instructions followed by those of
the test and the access, and scans every other instruction with its length
(`scan_keep`: none assigns `b` or `n`, the nesting closes what it opened and
never leaves the block the capture stands in). `loop_sound`: if `loop_core`
accepts, the capture decodes, the scans hold, and from ANY locals in which
`n` holds what the capture would store there (any globals, any memory, any
stack beneath, with 32-bit wrap-around), every run of the test and the
access that reaches the access touches only the payload that memory's
length word gives the block at `b`, as long as it lies in the 32-bit address
space. `loop_class` then computes, with no theorem of its own, which of
four things stands behind the length word at the access being the one the
capture read: no instruction in between writes memory or calls (pure), the
capture is preceded by `local.get b ; call $inc` (held), local `b` is read
nowhere in between but for the access, whose run assigns no local and leaves
nothing computed from `b` on the stack (kept), or what `b` holds is followed
through every instruction and reaches only loads, the source of a
`memory.copy`, comparisons, and a constant's store to the slot the access has
just read (read: `loop_read`, which refuses a value computed from `b` that is
assigned to a local, passed to a call, stored, written through anywhere else,
or on the stack at a branch or a block's edge). The store let past repeats the
access's address run instruction for instruction, at its offset and width, with no local of
that run assigned and no loop opened since the access; `same_slot` proves such
a run gives the same address. No witness is read, and the
anchor file gives one number, the increment routine's function index.
`proofs/structural-wall.sh` has the cutter (`almide-anchor-check --loops`,
loops.rs) propose every access addressed by the captured block's local and
the tested counter, testing no bound, stride, offset or width, and the Rocq
kernel prove each distinct proposal's class (`proofs/check-shipped-loops.sh`):
a count of accepted reads below the leg's floor fails the gate (on a full
run, as for the windows floor above), and so do more reads with nothing
behind the length word than the leg's first ceiling and more reads whose
core the kernel refuses than its second (`proofs/shipped-loops-floor.txt`;
the ceilings are judged on a slice too, a slice being part of the list). The
refusals the corpus holds are loops
that count bytes and read 4- or 8-byte elements: in bounds because length
and counter are multiples of the element size, which the rule does not know
and so does not accept.
Trusted for it: what the window language trusts above; that the scans' table
reads each instruction's length as the binary format has it; the step from
"no instruction in between assigns `b` or `n`" to "at the test `n` holds the
captured count", an argument from the instruction set and structured control
and not a theorem; that the strings are consecutive bytes of one function
body cut at instruction boundaries (`proofs/check-shipped-slices.sh`, below,
re-derives them); for a held loop, that no
routine writes the length word of a block with a second holder and that the
share is not given up inside the loop (the ownership witness's subject), and
that the function at the increment's index is the proven routine
(`proofs/check-shipped-routines.sh`); for a kept or a read loop, that code which was
not handed what `b` holds reaches the block only through another reference
(another local may hold the same address), that such a reference makes the
block shared, and that no other store lands on its length word — what the
anchor check's own Count rule assumes;
and, as for a window, that `b` is a live block whose length word does not
exceed its payload. A read guarded by another shape (a cursor walked to an
end pointer, a countdown, a bound that comes from an enclosing test) is not
proposed and stays with the rules above.

WHERE THE JUDGED BYTES ARE (`proofs/check-shipped-slices.sh`). The three
gates above hand the kernel byte strings that almide-anchor-check cut out of
an artifact by the decoder library's offsets, and each theorem is about those
bytes run as instructions of one function. That they are such a run was the
cutter's word. `proofs/structural-wall.sh` now has a second decoder, written
in the gate's own script with no library (the module's sections, the code
section's bodies, every instruction's length), re-derive every proposal from
the artifact: the function and the access exist and the access is a load or
a store; the strings, end to end, are the module's bytes inside that one
body; each starts where an instruction starts; a window stays at its
access's control depth. On every run the wall then alters one proposal at a
time (a start or a cut moved inside an instruction, a byte changed, another
function named, a module's block removed) and requires each forged dump to
be refused for its own reason. Not a proof: two decoders agreeing. Trusted
for it: that no instruction's length is wrong in both tables the same way.
The same script holds each module that has a proposal to ONE memory, unshared
and with 32-bit offsets, read from its import and memory sections: the three
rules take a load or a store to be an access of the one linear memory no
other thread writes, and the kernel is shown neither section. Two forged
modules (a second memory added; the memory made shared) are refused on every
run. This is this script's reading of two sections, not a proof.

RE-INJECTED MEMORY BUGS, TOLD APART BY FOUR RULES (`proofs/GuardPath.v`,
`GuardAcquire.v`, `GuardAcquireNone.v`, `GuardRelease.v`,
`GuardReleaseNone.v`, `GuardSigs.v`, `GuardView.v`). Twelve memory bugs this
compiler once shipped are kept as patches that put each bug back, with the
program that reproduced it. `scripts/check-history-replay-path-rule.sh`
(nightly, `history-replay-nightly.yml`) re-injects one, emits the reproduction
with and without the bug, and has the Rocq kernel judge both modules by four
rules; the table in that script names the rule that accepts in the unpatched
module what it does not accept in the module with the bug — ten of the twelve.
What each rule's theorem says:
the PATH rule reads a run of one function's bytes that ends in a load, a
store, `memory.copy` or `memory.fill` as a path (compares the run aborts or
branches on, arithmetic, the allocator's call) and `path_sound` says the
range the path ends on lies in the payload of a block a local holds, by the
length word the path read, or of a block the path itself allocated, by the
size it asked for — as long as that block lies in the 32-bit address space,
and trivially for a zero length;
the ACQUIRE rule: every named acquire of a frame's record has its own call of
the rc_inc routine that is handed the value the name stands for
(`acquire_alt_sound`, `rcert_sound`), frozen into one judgment that either
accepts the frame (`acquire_frame_sound`) or, the kernel having tried every
window within its bound, says no certificates exist (`acquire_none_sound`);
the RELEASE rule: every call of a release routine in a recorded frame is one
recorded event that may be a release, handed what the event names
(`release_sound`, `release_frame_sound`, `release_none_sound`,
`release_refused_sound`); the arity of every callee the two rules step over
is read by the kernel from the module's type, import and function sections
(`sigs_ok_sound`, `sigs_all_ok`);
the VIEW rule is a computation with no theorem: no function carries a value
it read from a counted global, with no share, into a call that may rebind
that global.
Where a statement of the path rule is lost in the module with the bug,
`proofs/fixtures/history-replay/refuted/` may hold a proof that the very
statement is FALSE in one state (`path_false_refutes`, `GuardPathFalse.v`);
fifteen are on file, and they are reported, not required.
NOT PROVED, and trusted or simply open: every theorem above is about the
rules' own reading of the bytes (a small machine that steps the run from an
arbitrary state), and nothing in this tree ties that reading to the
execution of the module; that the bytes are one function's run at one
control depth, and which window and which certificate to try, are the
cutters' proposals (`scripts/probe-path-rule/*.py`, untrusted: a missed
proposal loses a statement and cannot get a false one accepted); the frames'
records are the producer's, read by the cutters; that a rule TELLS a bug
apart is a comparison of two modules made by the verdict scripts over the
kernel's answers, not a statement the kernel proves of the module with the
bug alone; "not accepted" is not "false" outside the fifteen refutations; and
two of the twelve (#2395, a runtime routine with no record; #3538, a copied
reference given no share) no rule tells apart.

**The passes after the emitter.** A module ships after the stock-WASI
transform (`crates/almide-wasi/src/lib.rs`: the `almide.*` imports become WASI
imports and shims, calls are renumbered, and `i32.const 1; call proc_exit` is
put in front of every `unreachable`) and the prune
(`crates/almide-wasi/src/prune.rs`: dead functions and globals are dropped
and the rest renumbered; it is the transform's last step). Both run after
the emitter has recorded the witness's events, and after
`proofs/check-structural-bytes.sh` compares the emitter's four runtime
routines with the lists `StructuralDecode.v` transcribes. So the realization
theorems are about bodies that do not all ship byte for byte: on the
1059-fixture certified corpus `$free` ships as its list in every module that
has it (1011), `$inc` in 498 of 827 (another global index in the other 329),
and `$dec_flat` (1008) and `$alloc` (1002) in none, each with an exit call
in front of every trap. What is checked on the shipped bytes:
`almide-anchor-check` (proved.rs) reads the four lists out of the proof
script and holds to them the function the anchor file names as `alloc`, the
`rcfns` line's rc_inc, and the two routines its `proved` line names. It
tolerates three differences: a function or a global index renumbered the
same way at every place in the four bodies; any constant where the list has
the out-of-memory report's address; and the exit call in front of a trap
when it names the imported `proc_exit`. Any other difference refuses the
module, and so does an anchor file with an `rcfns` line and no `proved`
line. That check is fast, unverified Rust, and it compares. What is PROVED
of the shipped bytes: `proofs/StructuralShipped.v` defines decoders for the
shipped forms (an index is bound and reported in its role instead of
compared with a constant; `i32.const 1; call x; unreachable` is read as the
trap; a function or global index is read as the LEB128 number it is) and
proves that, for every index, the shipped forms decode to the same trees as
the emitted lists. `proofs/structural-wall.sh` then has the Rocq kernel
check, for every artifact it judges, that the artifact's own bytes decode to
those trees with one global in the `$line_end` role in `$inc` and
`$dec_flat`, `$dec_flat` freeing through the function whose bytes decode as
`$free`, and every inserted exit call naming the `proc_exit` import
(`proofs/check-shipped-routines.sh`). The realization theorems therefore
reach the bytes that ship, for the artifacts the wall judges. Writing those
decoders exposed a fault in `StructuralDecode.v`'s own: its allocation
decoder spelled the constant tested after `memory.grow` with the
out-of-memory address parameter. The emitter writes 0 there, and the two
agree only at the probe address 0, so that decoder read the emitter's dump
and no real program's `$alloc`. It is corrected, and the body at address
1024 is a theorem. TRUSTED: what the imported `proc_exit` does before the
trap that still follows it (control cannot continue past the `unreachable`,
but a host function runs with the exported memory in reach, and the trees do
not model it); that the globals bound in the `$line_end` and bump-frontier
roles hold what the model says they hold (a naming, as indices 3 and 1
were); `tokens`, the instruction tokenizer the shipped-form decoders read
through; and the two passes' effect on every function no located event
names (a located event is carried through the transform's map and held to
the instruction it then names, so a wrong relocation fails the anchor check;
code no event names is not looked at).
The direct component routes (`to_p2`, `to_p3`, `to_p3_service`) run their
own transforms; what those do to the four routines has not been measured.

**The native leg (#4006).** For the programs the verified native renderer
renders (the grow-only `proofs/native-verified-floor.txt` subset of
`spec/wasm_cross`), `proofs/native-wall.sh` judges per build the ownership
certificate of every rendered function — taken from the exact MIR the
renderer rendered (`try_render_rust_source_certified`), so the probe charges,
the result-window rewrite and the make-unique elision are inside what is
certified — with the extracted checker, the Rocq kernel and almide-verify,
and pins the rendered Rust source's SHA-256. Its poison leg rejects the
witness of a render that lost a release with its Rust-mirror check bypassed
(`scripts/witness-reinject.sh native`). TRUSTED: that rustc compiles the
rendered source into a binary keeping that balance, and every program off the
floor, which ships from the standard codegen with no certificate.

Native nominal releases use the checked concrete native representation.
A runtime-backed value may be an owned Vec or Option/Result carrier rather
than a generated record, even when MIR names a synthesized nominal drop
routine. Rust releases that owned value recursively at scope end, as for
other typed drops. Borrowed/scalar/unknown shapes remain rejected, and the
closure drop retains its separate shape check. This reuses the existing
ownership certificate and trusted Rust realization; it adds no proof rule.
Unit tests refuse borrowed shapes, and source tests compare stdlib-owned
and shadowing user types through independent certificates and four routes.

Native foreign calls retain their selected Rust/C target and declared effect
class in MIR. Arguments use the existing borrowed-import ownership rule;
returned heap values are copied into a fresh native owned representation.
The adapters use checked types and the shared C ABI table, rather than
assuming wasm pointer layouts. FOREIGN (8) records the trusted boundary;
effect-declared calls also reach FOREIGN_EFFECT (11), propagated to callers.
These are the structural wasm leg's registry ids and the existing capability
subset rule. Host code, declared purity, ABI conversions and Rust realization
remain trusted; this does not prove a foreign library's memory safety.
Pure mutable foreign parameters use typed copies with the shared IR
write-back transformation. Borrowed callbacks use native typed dispatch;
their host signatures retain the program's value types, including shared
strings and Bytes/Matrix handles. Neither proves properties of host code.
Fallible mutable and nominal adapters, and every other foreign address,
still refuse the v1 route.

**A Region lent to an `@extern(rust)` or `@extern(c)` call, or by the C
caller of an `@export(c)` fn, on native.** When a program
passes an `ffi` Region to an `@extern(rust)` or `@extern(c)` fn, the native v1 render keeps
the Region's memory in the runtime's `AlmideFfiBlock`: one fixed-size `Rc`
allocation of `Cell<u8>` that every copy of the Region shares
(`native_region.rs`; `runtime/rs/src/ffi.rs`). The call passes
`(ptr, len)`: the Region's offset into its block and its length
(`native_foreign.rs`, `almide_rt_ffi_block_ptr`), the pair v0 and the wasm
leg hand their hosts for the same declaration. TRUSTED: while the call runs,
foreign code may read and write `[ptr, ptr + len)`; the block is fixed-size,
kept alive by the Region argument, and neither moved nor freed during the
call; the host stays inside that range and keeps no pointer after it
returns. Almide's own reads and writes of the block are bounds-checked safe
code. The ownership witness sees the block as an ordinary counted value. An
`@export(c)` fn's Region parameter (ADR-0031 amendment A2, C-452) is the same
block in the other direction: its crate-root adapter copies the C caller's
`len` bytes at `ptr` into a fresh block (`almide_rt_ffi_block_lend`), lends
the fn a Region over it, and after the call stops the process if a copy of
the Region is still held, else copies a `@region(out = p)` parameter's bytes
back to `ptr` (`almide_rt_ffi_block_lent_end`). Two things are TRUSTED there,
and nothing checks either (owner ruling 2026-11-27):
(1) the pointer and length the C caller passes describe memory that really
exists and stays alive until the call returns — readable, and writable too
for a `@region(out = p)` parameter; (2) the C caller does not read or change
that memory while the Almide fn runs — the fn works on a copy taken when the
call starts, and its writes reach the caller's memory only when it returns,
so a caller that looked at the buffer mid-call (from a callback, another
thread) would see the old bytes. A C Region return (`@region(len, release)`), a Region inside
another value, a returned, written-back or callback Region, and a host call
that takes the address itself are refused, so these are the places a block's
address or bytes cross the boundary. Target-priority tests use deliberately different fallback bodies so
an inliner cannot silently substitute them for the selected foreign call.

**Native test harness.** Checked test bodies and their reachable helpers enter
the ordinary native MIR pipeline, with separate internal function identities
and libtest display names. The certificate bundle binds the whole generated
Rust artifact, including its libtest wrappers, but the witnesses prove only
their modeled MIR properties. The wrappers, test selection, completion ledger,
per-file process isolation, global initialization and libtest's unwinding are
trusted, not proved by the ownership checker. Test assertion helpers retain
the frontend's diagnostic and source line. Raw `panic` messages pass through
a compiler-created typed identity helper; the original caller still contains
the checked Die operation. The renderer uses that provenance to unwind an
ordinary test and to preserve controlled termination in an abort-probe child.
It never chooses this behavior from a user's message prefix. Ordinary
controlled aborts and explicit process exits retain their termination behavior.
`compile_driver_native_tests` checks independent artifact-bound certificates
and compares native v1/v0 test verdicts, diagnostics, completion records and
abort-child stderr. The CLI harness suites cover filtering, merged compilation,
file isolation and refusal to count a premature exit as completed tests.
These tests do not establish full language coverage or a proof of Rust's
panic/unwind implementation; those remain separate acceptance obligations.

**Fan arms on threads (#4006 family H).** A `fan { … }` block of two or more
arms renders on the certified native path as the standard codegen renders it:
each arm on a scoped thread of the shipped fan runtime
(`crates/almide-codegen/src/prelude_fan.rs`, emitted verbatim), with one output
timeline per arm and a trap waiting for every arm below it (ADR-0024 D5/D6).
Each arm is lifted into a function of its own (`crates/almide-mir/src/fan_native.rs`)
that is lowered, verified and witnessed like any other — `proofs/native-wall.sh`
judges its ownership certificate — and the MIR that calls them is sequential.
TRUSTED: that running the arms of one block concurrently is observation-equal
to that sequential order, which is what the certificate judges. Its
preconditions, each checked by the lift (a program that fails one keeps the
standard codegen; `fan_native::tests` refuse each): every arm is a direct
call of a user function, or an expression of literals, operators, `if`,
`??`, pure module calls and direct calls, or a zero-argument scope returning
an explicit Result. Free immutable locals (no `var` reaches a threaded arm,
and no top-level value) become the lifted function's parameters;
every argument and result is of
a type that may cross a thread (scalars, `String`, and lists, options,
results, tuples and records of them; no function value); the program has no
metered region. Callback literals created inside an arm remain local to that
arm; captured free values still pass the same threadability checks. Native values DO carry
counts: a `String` is an `AlmideStr` block with a reference count, so every
heap value an arm receives is marked thread-shared before the spawn
(`almide_str_mark_reachable`, ADR-0013 design point 3), after which its count
changes only atomically. Also trusted: the fan runtime text itself and the
glue that routes this render's output and exits through it
(`crates/almide-mir/src/render_native_fan.rs`).
The fan runtime text includes the shared offer pool's gate
(`runtime/rs/src/list.rs`, `almide_fan_deal` .. `almide_fan_steal`), whose
`unsafe` is checked, not proven: Miri samples its schedules
(`scripts/miri-fan-gate.sh`) and loom enumerates its protocol's interleavings
within stated bounds (`scripts/loom-fan-gate.sh`). Until #4452 a helper held
the gate through a reference parameter, which the aliasing model keeps live
until the call returns, so a caller freeing the gate right after the last
helper's leaving decrement was undefined behaviour (Miri run 41854359018);
the helper now holds a raw pointer and leaves through the counter alone, and
loom models a reference parameter to the gate as read at its function's
return. Still trusted: aliasing-model rules other than that protector, which
loom does not model, and schedules neither sampled nor enumerated.

Element-wise fan calls whose callbacks the shared product parallel selector
keeps ordered are lowered through the ordinary certified self-hosted traversal.
That traversal runs every element and preserves the lowest-index error. Selected
parallel map sites keep a fresh registered wrapper and their literal callback;
the input is evaluated at the original call site before captured values. The
wrapper and the linked registry call identify the runtime site independently of
source spans or user-spelled prefixes. Its mandatory runtime adapter uses the
compiler builtin callback/result schema shared with frontend constraints for
fan.map, or the actual bundled declaration for list callbacks, and checks it
against the actual parallel runtime ABI. The shared product selector accepts
early module calls through their declared intrinsic and its existing runtime
pair table. Registered wrappers bypass sequential loop defunctionalization;
the native declaration fallback may retain the checked base registry call. The adapter records the
actual runtime symbol in the native-calls witness, marks typed closure captures'
reachable strings before the call, and emits the fan output/trap glue. Rust
rechecks Send/Sync at this boundary. A refused adapter cannot silently take the
sequential self-host body. Metered regions and mutable/global captures retain
walls; mutable-global reachability includes these wrappers. Higher-order list
calls inside fan blocks retain selected runtime sites, including a single arm.
Tests require each declared parallel list family member to appear exactly once
in the native runtime call records, distinguish ordered
callbacks from selected parallel sites, check registry reset/name collisions,
and compare captures, all-elements-on-error, first-error ordering and aborts on
four routes. Schedule equivalence and the runtime remain trusted as above.

The native runtime index carries a conditional function family only when it
has exactly two definitions with identical complete function heads and exactly
complementary `cfg(P)` / `cfg(not(P))` guards. Both guarded definitions travel
together; the compiler host never chooses the emitted target's branch. Runtime
scanning preserves existing `unsafe impl` qualifiers and distinguishes callback
bounds from the actual function parameter list. The native string header exports
the same reachable-string sharing hook the runtime's blanket `AlmideShare` impl
uses. A separate parallel-runtime harness closes dependencies under the actual
fan header, compiles them, and tests ordered output, every-element/first-error,
shared strings and trap prefixes in threaded and forced-sequential modes. This
isolated harness complements source-level certificates and execution comparisons;
it does not itself establish source coverage. Lifted callbacks' declared heap
Result signatures are included in carrier discovery, so a returned record is
kept as its typed Result rather than mistaken for a String-Ok allocation window.

Lazy fallback expressions inside Option/Result constructors are materialized
once through the normal binding path before wrapping their value. Nested Result
values delivered to an owned loop slot likewise use a fresh owned binding,
then the existing drop-old/SetLocal discipline. Native concatenation of the
remaining admitted heap-element families takes its recursive drop from the same
classification used by list construction. Both operands are owned snapshots,
evaluated left to right before the concatenation; a right-side slot replacement
cannot change the saved left operand. These reuse the existing ownership witness
rules and do not add a writable-borrow theorem. Execution comparisons exercise
lazy fallback effects, Result[(List[Value], Int), String] payloads, nested Map lists,
and aliases retained before loop updates.

Program heap slots are thread-local cells. They may coexist with threaded
arms only when a MIR reachability check, before slot rewriting, proves no
arm reaches a slot address. It follows named calls and function references
transitively and rejects unknown indirect/imported calls. This check is a
trusted rendering precondition, not a new certificate theorem. The negative
controls cover direct, transitive, closure and unknown accesses; a program
whose slots are used only outside its arms exercises the admitted case.

Fan blocks classified for inline execution by the shared
`pass_fan_lowering::mark_inline_fans` decision retain that decision here.
Their ordinary MIR lowering settles all arms in source order before
propagating the first error; they do not use the threaded-arm lift. The
shared classification and the preservation of that evaluation order remain
trusted lowering steps, covered by the fan output/error regressions.

**Typed native cells.** Shared captured variables use the existing owned
cell operations: read an owned snapshot, take and release an old occupant,
then transfer the new occupant into the cell. The native representation is
`Rc<RefCell<Option<T>>>`, with `T` derived from the checked binding type.
Native-only `CellClass::NativeOwned` admits recursive occupants whose
release Rust performs by type; it does not admit a writable borrow across
a call or change the wasm cell layout classes. Ownership and bounds
certificates cover the MIR operations. The Rust representation and its
recursive destructors remain trusted, checked by execution comparisons.

**Native typed library bodies and aggregate values.** When no native floor
serves a call, a reached primary Almide library body takes precedence over
a representation-specific self-host implementation. It is checked,
monomorphized, namespaced and lowered through the same MIR path as user
code. Intrinsic calls retain their declaration checks and native-call
witnesses. This selection is a trusted lowering decision, not an additional
semantic theorem. Typed Result fields are constructed without fabricated
Default values; native moves retain a copy when a surviving symbolic
address still reads the source. Captured mutable parameters are copied into
owned local storage before the existing shared-cell lowering, while the
existing move-mode return carries changes back to the caller.

Native static global/member receivers of declared plain mutators are
copied into an owned temporary and published back immediately after that
call. Other arguments evaluate before reading the current receiver, as in
the ordinary runtime's cell borrow. Read-only global projections stay in
their operand scope, so sibling mutations are visible in source order.
Indexed mutation places and callback-bearing mutators keep their separate
admission checks. This uses existing copies, field updates and witnesses;
it adds no writable-borrow proof rule. Regression comparisons cover aliases,
consecutive pops, sibling reads, nested calls, branches and loops.

Literal defaults on admitted runtime declarations are materialized with
their declared type before native lowering. Integer tokens use the same
decoder as the frontend, preserving large literals exactly. Unsupported
default expressions retain the existing refusal. Float enum slots and
unconstrained generic scalar arguments preserve IEEE bits across the
native scalar/slot boundary. Generic comparison bounds cannot use that
conversion to compare Float bits as integers. These conversions remain
trusted rendering; the tests cover signed zero, NaN and finite payloads.

Nested native sequence patterns are normalized into typed length/tag tests
and guarded payload reads before MIR lowering. The subject is evaluated
once, then each arm's guard runs only after its shape matches. This
normalization is trusted semantic lowering; the ordinary MIR witnesses
still cover its operations. Differential tests include subject and guard
side effects and heap values retained after the match.
Boolean tuple refinements may omit a final wildcard only when bounded
enumeration covers every Boolean combination; other fields stay abstract,
and guarded rows cannot establish coverage. Disjoint Option tags can be
selected first, retaining payload-row order and guards. Tuple payloads in
native Option constructors retain their declared field types and recursive
Rust drop. These transformations add no independent semantic proof rule.

Bundled native modules retain their checked primary function bodies with
their nominal type declarations. The legacy self-host registry filter is
not applied to those bodies: mixing its String-based Path implementation
with the primary tuple-based Path declaration would violate the ABI.
Native floor calls still require their existing site checks and witnesses;
retained Almide bodies pass ordinary MIR verification. Differential tests
exercise path construction through folds, lookup, removal and retained
aliases; the linking and representation choice remain trusted lowering.

**Bundle coverage.** (Decision row verify.bundle-coverage, 2026-11-26.) A
version-8 certificate bundle over a wasm module names, per defined body of
the artifact, the source functions whose sealed body it is, or `*`; and the
certified functions whose body was pruned. `almide-verify` (`coverage.rs`)
counts the artifact's code-section entries itself and refuses a record of
another length, a name no witness or `uncertified` record covers, and a
certified function the record places nowhere, so a source function the
producer dropped from the bundle while its body shipped under its name is
refused, not left out of the verdict. NEWLY TRUSTED: that a `*` body is a
runtime routine the emitter writes (an allocator, a release, a helper), not a
source function, and that a function placed as unshipped was pruned. The
producer reads both off the bodies it sealed (`witness_anchor.rs` names a
body at its seal; the bundle finds it in the shipped module by the digest the
seal took and the function map of `to_wasi_mapped`); the verifier, which links
no wasm decoder, cannot check either.

## FFI: an `@extern`'s declared purity is the author's claim

An `@extern(wasm, ..)` import is code outside the program, and the
capability certificate cannot see into it. Every call of one records
FOREIGN (`cert_project::cap::FOREIGN`), so the report always shows that
foreign code is reachable. Whether that code has host effects is what the
extern's declaration says: a plain `fn` extern records FOREIGN alone, which a
plain `fn`'s bound admits, as the checker does, and an `effect fn` extern
also records FOREIGN_EFFECT, which only an `effect fn` admits. The purity of a
plain `fn` extern is trusted, not checked. It is the author's declaration,
the same trust every FFI boundary takes. Pinned by
`witness_decls::tests::a_plain_caller_of_an_effect_extern_is_refused` and
`tests/verify_shim_test.rs::a_plain_fn_calling_a_pure_extern_builds_under_the_verifier_and_reports_foreign`.

## Native argument and iteration snapshots

Native tail-loop conversion stages changed arguments in source order as owned
MIR bindings before replacing carried slots. This includes cyclic heap carries;
Bytes result slots begin with a genuine empty Bytes value. A for-in source whose
place may be written by its body is similarly captured once, using the shared
call-write analysis for direct assignments, globals and closure captures. These
copies and releases remain ordinary MIR ownership events. The native map view
uses an entry count and separate key/value windows; wasm retains the physical
map layout selected for each key/value pair. The native renderer and this view
mapping remain trusted code, not a new source-to-Rust equivalence theorem.

Library-local calls retain their declaring module even when the chosen runtime
route excludes the library body. Generic runtime constructors bind result-only
types from the checked source call; empty string lists keep that type through
joins. Float32 library arithmetic explicitly promotes its binary32 operands and
demotes its result once. Targeted certificates and execution comparisons cover
these changes; full-corpus acceptance is still required before raising coverage.


Synthesized equality functions retain their checked operand type on both MIR
parameters. Native list-of-tuple comparisons call the typed field comparison
helper rather than interpreting tuples as wasm list storage. A generic runtime
call specialized consistently to Float by its registered declaration converts
MIR Float bits to runtime f64 values; comparisons therefore preserve signed-zero
and NaN semantics. These declaration and representation mappings remain trusted
renderer logic. Independent ownership certificates and differential execution
checks do not establish a general semantic-preservation theorem for the mapping.


Native narrow exponentiation fuses a sole-use `int.pow` result and its declared
width rewrap into a scalar operation. Multiplication stays at that width; the
exponent and the negative-exponent abort are preserved. This is trusted numeric
lowering, with no ownership events and no new ownership rule. Native fan arm
capture checks recurse into maps, sets and variant fields as well as records;
function values remain excluded from threaded captures. Eligible arms retain
the scoped-thread runtime, with reachable strings marked before spawning.

## Use-relativized completeness

Completeness is declared per model and use, not absolutely. The historical
eager-copy result concerns its ownership fragment; it is not the shipping
structural runtime's current completeness boundary. The trace-model theorems,
runtime refinement and per-artifact certificate checks have distinct
hypotheses and coverage. None is a proof of full source-to-artifact semantics
or of `MemorySafe` for every shipped program. The receipt names the claims
and remaining trusted assumptions for its certified artifacts.

The native call-operand snapshot uses that same write analysis to bind an
affected argument prefix in source order before a later operand can change
it. Block arguments use ordinary MIR bindings, including scalar copies and
owned heap shares. Structural-to-named aggregate conversion also applies to
owned parameters; it rebuilds the declared representation without admitting
borrowed arguments to move parameters or equating distinct nominal records.

Loop guard return normalization preserves one result and an exit flag through
nested statement blocks, branches and loops. A set flag suppresses following
statements and further while-condition evaluation. This normalization remains
trusted semantic lowering; independent ownership certificates check the MIR
it produces, not the correctness of the source transformation. The regression
checks compare native, v0, structural wasm and interpreter observations,
including guard exits before later effects and argument rebinding order.

Unit fields and list elements retain the MIR zero-valued lane; a Unit function
return remains void. Native runtime Map arguments copy matching Option/Result
carriers and do not require a fabricated Default for aggregate keys or values.
Map equality helpers now use typed entry iteration, lookup and value equality;
Set helpers use cardinality and subset operations. Native nested Set equality
uses these same declared runtime operations, restricted to recursively admitted
Int/String/Bytes/List/Set representations and aggregates whose declared fields
have the same equality. The runtime equality contracts and
semantic lowering remain trusted; independent certificates cover the resulting
MIR ownership and call boundaries, not full source equivalence.

Native collection routing retains checked key and member types before wasm
storage normalization. Structural-to-named keys and Set inputs are rebuilt by
their checked field mapping; distinct nominal records remain distinct. Tuple
ordering is admitted only for source fields whose order agrees with the native
representation. Named records and variants additionally require an explicit
`Ord` derivation, including every named node in a recursive comparison. Region
handles, floating bit lanes and unsigned order remain excluded from this generic
route. Float sort/min/max instead name their typed runtime declarations, and
Float sort keys use the canonical total-order transform. Both sort-by runtimes
evaluate a key once per element, including a singleton. These are trusted
representation and runtime semantics, tested against the other execution routes.

A scalar Option join is ownership-neutral only when both incoming arms were
rewritten to value-only Option constructors. Its copies then use `OptCopy`,
and no heap release is emitted for the value-only join. An arm with a call's
ownership credit prevents that classification. The ordinary ownership checker
and independent certificate rules are unchanged.

Result payload binding retains the checked tuple/list read shape and recognizes
its existing recursive drop descriptor when borrowing the Err payload. The four
heap-and-Int tuple Result families accept an already-owned payload copy as well
as a literal. Wrapping consumes that copy and preserves the original binding;
its recursive drop descriptor stays attached to the Result. Constructor retries
must change the expression shape: a variable payload is never rebound into
another identical retry. These are lowerer fixes, not additional proof rules.

Native typed display expansion includes sized integer/Float lists and Bytes
lists, keeping UInt64 unsigned digits and Float32's declared rounding. Sized
integer Set members use canonical integer lanes with bit-exact equality; this
does not admit floating-point Set/Map keys through integer equality. Nested
integer-list and Bytes comparisons use their existing declared equality bodies.
Result comparison emits an explicit guard for each operand before reading either
payload. The resulting MIR goes through the unchanged ownership and call checks;
formatter equivalence and the source-level comparison transformation remain
trusted and are tested across the four execution routes.

Only minted scalar Options lose their Consume during the native value rewrite.
Call-returned Options retain their transfer credit, and a declared heap Option
keeps its handle even when this frame only stores/passes it. Checked String-list
allocations retain that type when payload reads inside a Result arm cannot be
inferred by the flow-insensitive slot prepass. Optional-chain heap fields take
an owned snapshot within the selected arm before wrapping it in Some; the arm
frees its other temporaries and transfers that snapshot through the existing
ownership rules. No new proof rule or fallback exemption is introduced.

Native value-producing branches can terminate the process instead of yielding a
value. The producer emits the existing format-v6 `t` event only when a MIR
`Die` or `ProcExit` primitive immediately precedes a valueless `Else` or
`EndIf` belonging to a value-producing join. A type annotation or ordinary
function call is not evidence of termination. The surviving branch must still
balance its ownership, and invalid accesses before termination remain rejected.
The native renderer takes the join type and value only from a surviving arm.
This uses the existing abort checker rule; it adds no ownership rule. The
compiler's association of this event with process termination and the generated
Rust's semantics remain trusted, rather than proved by the trace checker.

Native borrowed tail calls may be rendered as parameter rebinding and a loop
when the MIR frame has no owned parameters, moves, allocations, or reference-count
changes, and the self-call's result flows through every enclosing join to
the actual return. Arguments are staged before any parameter is changed and
must keep their exact borrowed native types. The MIR and its call witnesses
remain unchanged. A branch-local variant tag fact, including equality between
two input tags, permits borrowing the actual payload without a temporary
Default value. Facts are scoped to the selected arm and the declared variant
case must contain the requested slot/type. No writable-borrow rule is added.
These native transformations and their correspondence to the checked MIR are
trusted code generation; the trace checker does not prove Rust semantics or
constant stack usage. A certified source regression exercises recursive
comparison, NaN, signed zero and retained inputs; a generated-code harness
checks 100000 levels at opt-level 0 on a 128KiB stack, isolating destruction.

Typed errors coerced to a String failure channel use ordinary typed display
helpers prepared before MIR lowering. A compilation-scoped table connects the
later propagation desugar to those helpers, including recursive variant and
scalar-carrier payload types. The helpers are lowered, ownership checked and
witnessed like other functions. This is not a proof exemption for formatting;
observable text is checked against v0 and the other supported execution legs.

Native Float32 Map keys/values and Set members use Rust `f32` at the runtime
container boundary, with bit-preserving conversion from and back to MIR's
binary32 lane. Lookup and insertion therefore preserve signed-zero equality
and NaN non-reflexivity; iteration keeps insertion order and returns lane bits.
This admission is for direct Float32 elements, not arbitrary nested float
fields whose Rust representation remains integer lanes. Float32 map equality
expands into ordinary typed lookup/iteration IR, preserving operand order.
The existing MIR witnesses remain checked; these boundary bit casts and the
runtime container implementation are trusted code generation/runtime, not a
new theorem about Rust floating-point semantics. The certified regression
covers zero, NaN, retained values, updates, removals, iteration and equality.
Its native/v0/WASI observations agree. The extra regression's interpreter
route explicitly refuses a Float collection scalar core, so that route is an
abstention rather than an equality result; the fixed corpus is unchanged.

## SDK modules: the trust debt (ADR-0046 D2)

What follows is trusted of the standard SDK's own native code: the modules a
package could have written (`fs`, `unix`, `process`, `http`, …), as opposed
to the runtime core above. ADR-0046 D2 makes it a debt, not a boundary. These
modules owe the same declarations and evidence as any package (D3–D5), and
until a module's evidence lands, what is trusted of it is written here and
nowhere else.

Every trusted statement in this section is one row of
[sdk-trust-debt.tsv](./sdk-trust-debt.tsv): an id, the module, what is
trusted, and the paragraph below that says it. The list may not grow, and its
`debt_ceiling` only comes down. `scripts/check-sdk-trust-debt.py` (CI `Emit &
Format`) refuses a row the base commit did not have, a ceiling above the
base's, a paragraph here that no row names, and a runtime-core paragraph that
names an SDK module's runtime file or host symbol. A new native function in
the standard SDK meets D3–D5 instead of being added here. When a module's
evidence lands, its rows and its words here leave together, the ceiling comes
down in a commit of its own, and the dated record goes to
[TRUSTED_BASE-HISTORY.md](./TRUSTED_BASE-HISTORY.md).

**Native fs host calls (#4006 class E).** A program on the certified native
render calls the runtime's own fs functions as trusted host calls, as the wasm
leg calls its host's fs imports: the certificate covers how the program hands
each call its arguments and takes its result (borrowed arguments, a fresh owned
result, the call's capabilities counted), not what the host does on the
filesystem. The render carries those functions' code from the runtime's `fs`
module (`runtime/rs/src/fs.rs` with the rt-core files it includes), the text
the standard build compiles, each `#[cfg]` twin under its own gate
(`crates/almide-mir/src/native_floor_host.rs`). The named set, in witness-id
order: `almide_rt_fs_read_text`, `almide_rt_fs_read_bytes`, `almide_rt_fs_read_lines`, `almide_rt_fs_read_text_if_exists`, `almide_rt_fs_list_dir`, `almide_rt_fs_exists`, `almide_rt_fs_is_dir`, `almide_rt_fs_is_file`, `almide_rt_fs_is_symlink`, `almide_rt_fs_walk`, `almide_rt_fs_glob`, `almide_rt_fs___root_read_text`, `almide_rt_fs___root_read_bytes`, `almide_rt_fs___root_list_dir`, `almide_rt_fs___root_exists`, `almide_rt_fs_temp_dir`, `almide_rt_fs_write`, `almide_rt_fs_write_bytes`, `almide_rt_fs_mkdir_p`, `almide_rt_fs_remove_all`, `almide_rt_fs___root_write_text`, `almide_rt_fs_rename`, `almide_rt_fs_copy`, `almide_rt_fs_append`, `almide_rt_fs_append_bytes`, `almide_rt_fs_remove`, `almide_rt_fs___root_remove`, `almide_rt_fs_create_temp_dir`, `almide_rt_fs_create_temp_file`, `almide_rt_fs_read_bytes_if_exists`, `almide_rt_fs_read_lines_if_exists`, `almide_rt_fs_stat`, `almide_rt_fs_fold_lines`, `almide_rt_fs_for_each_line`, `almide_rt_fs_fold_lines_effect`, `almide_rt_fs_for_each_line_effect`, `almide_rt_fs_fold_lines_range`, `almide_rt_fs_fold_lines_chunked`, `almide_rt_fs_append_synced` (#5132), `almide_rt_fs_append_private` (#5200, owner ruling 2026-12-11). Every call to one is recorded as a host call in the program's
`native-calls` witness, and `NativeCalls.hosts_ok` (the extracted checker,
the Rocq kernel and almide-verify) refuses a host call outside the set; a
floor body outside the set that would carry fs code is refused by the render.
The runtime's generated Send-free twin is another implementation of its named
operation, with the same host witness id and capabilities. The native adapter
uses this sequential implementation when it cannot establish an effect-free
callback, preserving the accepted closure-value route's observable order.
The twin's signature and dependency closure are checked separately; its host
semantics are those of the runtime implementation, which the review record `stdlib/review/fs.toml` covers.
Under `[permissions] fs`, both native generators use the same source-derived
scoped twin and path guards (`almide-codegen::fs_scope`). The certified render
includes their runtime dependencies before binding the generated artifact.
The named host identity and ownership witness are unchanged; descriptor-relative
path traversal and access refusals remain trusted host behavior, checked by
`tests/fs_scope_test.rs` and the runtime's deterministic symlink-race tests.
`tests/native_fs_host_calls_test.rs` holds this list, `host_ops::NATIVE_FS_HOST_CALLS`,
`NativeCalls.native_fs_host_calls` and almide-verify's copy to one list.
The runtime fs code itself is not trusted here: it is held to the review record `stdlib/review/fs.toml`
(ADR-0046 D3), signed by the SDK maintainers' key, as any package's native code
is held to its own. The optional raw-byte read extends this named set using the same host-call
contract as the optional text read: one borrowed path, a fresh owned
`Result<Option<Bytes>, String>`, and `FsRead`. Its runtime keeps NotFound as
None, raw bytes unchanged, and other errors labelled with the actual API.
The filesystem operation and those host error semantics are the runtime's,
covered by the review record `stdlib/review/fs.toml`; this does not claim a proof of the native
filesystem implementation.
The optional line reader and metadata query extend that same named host
boundary: borrowed path, fresh owned Result, and FsRead. Optional lines keep
absence distinct from an empty file and other errors, using the bounded UTF-8
reader and its line semantics. Metadata maps the runtime record to the checked
four scalar slots (size, is_dir, is_file, modified), with booleans encoded as
0/1 and modified in Unix seconds. Field labels, types, order and the runtime
return type must agree. Filesystem behavior in both additions is the runtime's,
covered by the review record `stdlib/review/fs.toml`.
The four streaming callback entries use the existing declared runtime adapter
contract: the path and captured environment are borrowed; a runtime-owned
accumulator and each fresh line are lent to the checked callback, which
returns an owned result. The host does not retain the environment or borrowed
arguments after returning. Its selected runtime symbol is recorded in the
native-calls host set, and capability reach includes FsRead and the retained
callback's transitive effects. Only the callback definition gets a static
adapter; the fs module and its platform gates remain intact. The runtime
keeps incremental reads, line-ending semantics and first-error termination.
Host IO and callback scheduling are the runtime's, covered by
the review record `stdlib/review/fs.toml`, not proved by the ownership checker; callback bodies and call adapters still undergo their existing checks.
A program built under `[permissions] fs` takes the
standard build, whose fs calls the scope wraps.
The range and chunked line folds use the runtime's existing generic `Fn`
parameter directly after checking its full argument and result signature. The
original runtime generic constraints, including chunked Clone/Send/Sync,
remain in the generated Rust. Range ownership of lines, byte partitioning,
worker scheduling and IO behavior are the runtime's, covered by
the review record `stdlib/review/fs.toml`. The selected original host symbol is retained in the
native-calls witness.

**Native unix host calls.** (Owner ruling 2026-11-10, moved before rc1 on
2026-11-13.) A program on the certified native render calls the runtime's
own unix functions (Unix-domain sockets, descriptor passing and shared-memory
files) as trusted host calls, under the same contract as the fs class above:
the certificate covers how the program hands each call its arguments and takes
its result (borrowed arguments, a fresh owned result, `Net` counted), not what
the host does with the descriptors. The render carries those functions' code
from the runtime's `unix` module (`runtime/rs/src/unix.rs` with the rt-core
files it includes: `net_unix_core.rs` and its one sanctioned `unsafe` syscall
module `net_unix_sys.rs`), the text the standard build compiles, each
`#[cfg(unix)]` / `#[cfg(not(unix))]` twin under its own gate and the
descriptor table's gated impls with it (`crates/almide-mir/src/native_floor_host.rs`).
NEWLY TRUSTED here is nothing the project did not already trust: the embedded
wasm host serves this same core (`net_unix_core.rs`) as its interim ops
104..=116, and the standard native build compiles it unchanged. The named set,
in witness-id order after the fs set's: `almide_rt_unix___os_connect`, `almide_rt_unix___os_listen`, `almide_rt_unix___os_accept`, `almide_rt_unix___os_send`, `almide_rt_unix___os_recv`, `almide_rt_unix___os_close`, `almide_rt_unix___os_wait`, `almide_rt_unix___os_take_fds`, `almide_rt_unix___os_shm_create`, `almide_rt_unix___os_shm_resize`, `almide_rt_unix___os_shm_write`, `almide_rt_unix___os_shm_read`. Every call the render makes to
one of them is recorded by that id in the `native-calls` witness;
`NativeCalls.hosts_ok` accepts an id below the length of
`native_host_calls` (the fs set, then this set), and a floor body outside the
set that would carry unix code is refused by the render, as is a body that
would carry the other class's module. `tests/native_fs_host_calls_test.rs`
holds this list, `host_ops::NATIVE_UNIX_HOST_CALLS`,
`NativeCalls.native_unix_host_calls` and almide-verify's copy to one list.
TRUSTED: the runtime unix code itself (descriptor bookkeeping, `sendmsg` /
`recvmsg` / `poll` / `fcntl` system calls), tested on both legs by the
`spec/embedded_cross/net_unix_*.almd` and `net_huge_read_lengths.almd`
fixtures, not proven.

**Native row host calls.** (Decision row verify.native-calls-hosts, 2026-11-26.)
Every other capability module's host ops (`process`, `http`, `net`, `env`,
`io`, `kv`, `datetime`, `random`, `testing`, `uuid`) are called by a program on the
certified native render as the runtime functions their host-op rows name —
the code the standard native build compiles, carried as ordinary floor
bodies. NEWLY TRUSTED is nothing the project did not already trust: these
are the same runtime bodies, and their capabilities are counted at the call
as before. What changes is that each such call is now RECORDED: the set is
DERIVED from the host-op table (`host_ops::native_row_host_calls`: per module
of `CAP_MODULES` with no class above, in that order, each row's runtime
symbol once), a call is recorded by its row's id after the fs and unix sets'
ids, and `NativeCalls.hosts_ok` accepts an id below the length of
`native_host_calls` (fs, unix, then this set). A host call no set names gets
the out-of-range id and is refused. `tests/native_fs_host_calls_test.rs`
holds `NativeCalls.native_row_host_calls` and almide-verify's copy to the
derivation. TRUSTED: the runtime code of those modules (tested on both legs
by the cross-target corpus, not proven).

**Native HTTP values.** Native HTTP request, response and call values retain
their declared runtime types, including the response's raw byte buffer and the
call's shared cancellation owner. Intrinsic argument/return signatures are
checked against those nominal types; a wasm string-list representation is not
used on native. Runtime type impls, including retained native-only TLS impls,
travel through the generated dependency index. Runtime behavior, Rust
Clone/Drop and scoped thread Send/Sync checking remain trusted. Guarded
payload reads may move into the common branch containing all their uses before
ownership verification; the renderer still checks the carrier tag at the read.
This supplies no fabricated default handle and introduces no new certificate
rule. HTTP raw byte/alias tests and the call lifecycle tests require the
native v1 route.

**Native host I/O.** Native host I/O uses std's line-buffered stdout alongside
the rendered print shims. Raw stdout and stderr writes retain their bytes,
including invalid UTF-8; stdin reads and explicit prints retain their flush
points. In threaded fans both byte sinks join the same per-arm timelines as
formatted output. These sinks and the OS I/O implementations remain trusted;
the existing host-op capability accounting and ordinary call witnesses cover
their call sites. `tests/native_io_routes_test.rs` checks raw bytes, text
decoding, output ordering and traps against the ordinary native and structural
wasm routes.

**Native OS entropy.** Unconditional named runtime modules can also travel as
whole scoped items, with their nested cfg alternatives intact. Only a glob
re-export makes their members available as unqualified runtime names;
unresolved parent dependencies still refuse. This carries the existing OS
entropy wrappers from `random.rs` and `sys.rs` for `random.bytes`. The foreign
implementation and OS entropy quality remain trusted, with the existing
`Entropy` host-op accounting retained. Tests cover zero length, the 256-byte
chunk boundary, negative-length aborts and UUID v7's fixed observable
properties, without substituting deterministic bytes for the OS source.

**Native matrix kernels.** The declared native floor can carry the same
embedded `almide_kernel` module as the ordinary runtime. Its target-feature
dispatch and cfg twins travel intact, with no external kernel dependency or
replacement scalar implementation. Native-call certificates cover the declared
matrix calls, not SIMD machine-code semantics; the Rust kernels, their
dispatch, and rustc remain trusted. Matrix execution comparisons check
observable results, including the existing no-FMA and signed-zero cases.

## Retained history

The brick-by-brick progression of the MIR certificate pipeline and the retired
incumbent wasm renderer, the 2026-07-03 proven-vs-trusted boundary map of that
pipeline, and the five trusted-zone bug classes of that day are in
[TRUSTED_BASE-HISTORY.md](./TRUSTED_BASE-HISTORY.md). They are dated evidence,
not current guarantees. The current boundary map is
[docs/contracts/proven-vs-trusted.md](../docs/contracts/proven-vs-trusted.md).
