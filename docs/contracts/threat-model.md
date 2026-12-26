# Threat model — the one-page summary

This page is the short answer to "what can I rely on". The boundary map is
[proven-vs-trusted.md](proven-vs-trusted.md), and the full ledger, with the
toolchain pins, the axioms and every known limitation, is
[proofs/TRUSTED_BASE.md](../../proofs/TRUSTED_BASE.md). Where this page and
those disagree, they are right and this page is stale.

## What a checked program gets

- **No silent failure path.** Effects are declared (`effect fn`), every
  fallible call is marked with `!`, a `match` covers every case (E010), and
  an unfinished hole or `todo` is reported (E132).
- **The same bytes on both targets**, for every behaviour named in the
  [contract ledger](contracts.toml), under the
  [equivalence scope](../design/EQUIVALENCE.md). Behaviour outside the
  ledger is not promised.
- **A certified wasm artifact.** `almide build --target wasm` records
  ownership, call-mode, bounds, init, fields, name and capability witnesses
  for the module it writes, and refuses to write a module whose certificate
  the linked `almide-verify` library rejects, or one it finds incomplete
  unless `--allow-incomplete-verification` is given.
  `almide verify` hands the same bundle, pinned to the file by its SHA-256,
  to the separately versioned `almide-verify` binary.

## What a certificate does not say

An accepted certificate establishes the properties its checker models, within
that witness's coverage. It does not say that the program computes the right
answer: a certified function can still print the wrong string. It is not a
proof of complete memory safety of the artifact either; what the witnesses
leave out is listed under *Known limitations* in the ledger.

Nothing is claimed about running time, memory use or side channels.

## What is trusted

- **The proof checkers' kernels**: the Rocq kernel, and Lean for the models
  in `crates/almide-edit-belt`.
- **The front end and the lowerings.** The parser, the type checker, AST → IR
  and IR → MIR are trusted, held by the spec corpus, emit baselines,
  differential fuzzing and the parity gates, not by proof.
- **`almide-verify` itself**: a Rust transcription of the proven checkers,
  gated by agreement with them, not proven.
- **The native leg.** The Rust render, `rustc` and the runtime crate are
  trusted; see the native rows of the boundary map.
- **Foreign code.** An `@extern`'s declared purity is the author's claim, and
  every call into foreign code is recorded as foreign in the capability report.
- **The host**: the wasm runtime (wasmtime is out of scope by construction),
  the operating system and the hardware.
- **That the formal semantics means what the language intends**: checked by
  the interpreter, the dojo and use, never proved.

## Known holes

- **IR → MIR lowering is where wrong-output bugs live.** All five
  output-breaking bugs of the 2026-07-03 audit were there, and the certificate
  accepted all five: the MIR was well-formed and computed something else.
  `mir_wellformed.rs` now checks the lowering's own invariants; it does not
  prove the lowering.
- **The anchor check is not run on a user's build** (#4849). It holds
  recorded witness events to the instructions in the shipped bytes on the
  fixtures of `proofs/structural-wall.sh` in CI only.
- **The source-level memory-safety theorem covers a core.**
  `typed_core_memory_safe` has no closures, records or strings, and nothing
  ties it to the compiler's lowering.
- **A fuzz run that finds nothing is not a proof.** The cross-target fuzz
  says no divergence was found in N programs.

The ledger's *Known limitations* section is the complete list, and it grows
when something new is found.

## Reporting

A way to get a wrong answer past these checks is a vulnerability. Report it
as [SECURITY.md](../../SECURITY.md) says.
