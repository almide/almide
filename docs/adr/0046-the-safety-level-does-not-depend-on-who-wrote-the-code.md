# ADR-0046: The safety level does not depend on who wrote the code

- **Status**: Accepted, 2026-12-13 (proposed 2026-12-12). The owner set the direction: two layers, the standard SDK and every other package, held to one safety level; trust comes from evidence bound to a hash, never from who wrote the code. D1–D9 write that direction out.
- **Date**: 2026-12-12
- **Scope**: what may be in the standard SDK, what evidence any code must carry to be trusted, and which of the standard SDK's present privileges are opened to every package or removed. Not in scope: the package registry and its distribution (ADR-0035), the ledger of first fetches (ADR-0045).
- **Supersedes**: [ADR-0043](./0043-a-program-hosts-wasm-through-the-stdlib.md) (a program hosts wasm through the stdlib) and the module half of [ADR-0044](./0044-a-linux-only-module-and-the-linux-target.md) (the `linux` module). The `linux` target word and the `System` capability kind of ADR-0044 stay (D7).
- **Related**: ADR-0041 (a dependency with no grant reaches nothing); ADR-0042 (a wasm artifact states its permissions); `proofs/TRUSTED_BASE.md`; `proofs/stdlib-inspection.toml`; the design note `stdlib-boundary.html` that this ADR condenses.

## Context

Moving Nautra's engine into Almide put a wasm runtime (`wasmhost`: wasmtime, hyper, tokio-rustls in the runtime) and a PID 1 module (`linux`) into the standard library (#5194, #5218, #5245). Neither is used by most programs, and `wasmhost` ties the language's release to wasmtime's monthly major versions. Some of its entry points ran without the native certificate (#5249). They were removed before v0.72.0 was released (the removal PR; the state before it is kept on `archive/wasmhost-in-stdlib`).

They went in for a reason that will recur: today the standard library is the only place where code gets the language's guarantees. Only standard-library code:

1. passes Almide functions to native code and is called back (`@intrinsic`);
2. declares a native function's effects and places one function at a time (a package's native code is granted whole, `native = ["."]`);
3. declares that an argument is a place, judged at check time for a literal and at run time otherwise (`@place_judge`);
4. is measured and certified (`proofs/stdlib-inspection.toml`, the certificates);
5. declares its targets (`@targets`) and reaches the embedded host's entry points (E085 elsewhere).

The census in `proofs/stdlib-branch-census.tsv` (2026-12-12) shows the five are families, not single features:

- **Refused outside the stdlib (E085, `RuntimeReach::of`)**: `@intrinsic`, `@wasm_intrinsic`, `@prim_op`, `@sized_by`, `@caller_package`, `@instance_factory`, `@spread_record`, `@targets`, wasm imports from host modules, and `prim`.
- **Silently ignored outside the stdlib**: about 25 attributes take effect only when read from bundled source, among them `@place_judge`, `@ordered`, `@memory_unsafe`, `@spawns_process`, `@signals_process`, the `@fs_*` family, `@input_sink`, `@header_write`, `@store_name`, `@key_read`, `@category`, `@halts` and `@value_op`. A package that writes one is neither refused nor obeyed.
- **Exemptions for stdlib sources**: E100 (no `import ffi` needed), E118, and the outside-guarantee ledger (`intrinsic_authority::record_outside_guarantee`).
- **Effects by declaration**: a stdlib callee's effects come from its declaration, a package callee's from its scanned body, and a package's `@extern` or `@inline_rust` collapses into one whole-package native grant (`effect_flow`, `pass_effect_inference::foreign_code`).

So the heavier a feature, the stronger the pull to put it in the standard library. A boundary drawn by taste does not hold against that pull; removing the reason does.

Trust in the standard library is itself not proof. Its Rust is trusted on evidence: `TRUSTED_BASE.md`, the runtime `unsafe` allowlist, the owner's rulings, the inspection stamps. That evidence can be asked of anyone.

The census sorts 258 sites (one per function, repeats folded) in non-test compiler code that depend on code being the stdlib's:

| Class | Sites |
|---|---|
| safety (permission, effect, place, certificate, inspection) | 82 |
| distribution (where a module comes from, how it is loaded) | 48 |
| other (type naming, lints, hints, bench harnesses) | 75 |
| codegen for stdlib modules such as `fs` and `http` | 36 |
| privilege gate (refusing a stdlib-only attribute) | 9 |
| codegen for the runtime core | 8 |

A name pattern (`is_stdlib|from_stdlib|in_stdlib|stdlib_only|is_bundled`) finds 129 of the 377 lines these sites hold, and touches only 104 of the 258 sites; the rest read through `bundled_source()`, `BUNDLED_MODULES`, the module-name lists or the declaration readers. The stdlib is identified by origin in `stdlib_authority` (the bundled flag, `--stdlib-authority`, or a `stdlib/` file equal to the embedded text); most other sites compare module names, which is sound only because `refuse_library_name` keeps a package from taking a stdlib name.

### What other languages do

| Language | Boundary | Native code of a package |
|---|---|---|
| Rust | small `std`; HTTP and async runtimes are crates | no gate; `cargo-vet` records who audited which version |
| Deno, Gleam | the standard library is itself a versioned package (`jsr:@std`, `gleam_stdlib`) | Deno: `--allow-ffi` is documented to leave the sandbox |
| Go | large `std`, grown through `golang.org/x/exp` (`slices`, `maps` entered in 1.21) | — |
| Python | large stdlib; PEP 594 removed 19 modules in 3.13 | — |
| Java | incubator modules (JEP 11) | native access granted per module (JEP 472) |
| Pony | — | `--safe` lists the packages that may use FFI |

Several keep the core small or name the packages that may use native code. None holds the standard library and other packages to the same evidence. Almide can, because its compiler already judges Almide code the same way whoever wrote it.

## Decision

### D1. One invariant, counted in CI
The permission checker and the evidence checker hold no branch on whether code is the standard SDK's. Two exceptions only:
- resolving where a module is distributed from;
- code generation for performance, and only for the runtime core (D2), never for SDK modules such as `fs` or `http`. The 36 such sites today (`pass_stdlib_lowering` inlining `@inline_rust` templates for every stdlib module, `@instance_factory` for `http.serve`) are opened to packages whose native code meets D3, or removed.

The census is `proofs/stdlib-branch-census.tsv`. A CI gate keeps it current and refuses a new site that is not classed distribution or runtime-core codegen, the way `uninspected_ceiling` works. The gate counts calls into the origin test (`stdlib_authority`, `is_stdlib_module`, `bundled_source()`, `BUNDLED_MODULES` and the name lists), not a name pattern, which misses more than half of the sites. Done when the safety, privilege-gate and stdlib-module codegen counts are zero.

Until a stdlib-only attribute is opened, writing it outside the stdlib is refused, never silently ignored. This is the first change, and it needs no other part of this ADR: a package that writes `@place_judge` today believes its argument is judged, and it is not.

### D2. `TRUSTED_BASE` splits into the runtime core and the SDK modules
- **The runtime core**: the allocator, value representations, the code generator's conventions, everything the Coq development (`NativeCalls.v` and the rest) is about. This is the language's proof boundary. It is trusted as the language itself, and no package can add to it.
- **The SDK modules** (`fs`, `http`, `process`, …): the same declarations and the same evidence as any package (D3–D5). Their entries in `TRUSTED_BASE.md` become a debt list that may not grow; a CI gate refuses a new entry. A new native function in the standard SDK meets D3–D5 from the day this is accepted. Each module moves off the list as its evidence lands.

### D3. A native function declares its effects and places, and the declaration takes effect only with a review record bound to it
Any `@extern(rs, …)` function, in the standard SDK or in a package, declares its capability kinds and its place-taking arguments, and callers are judged on them as they are on a standard-SDK function today. A declaration is a promise until a review record covers it. The record names the source files of the implementation and of its locked native dependencies (`build.rs` and proc-macros included) by hash.

The record has two floors:
1. **No malice, and each `unsafe` justified.** Upstream audits may be imported (for example wasmtime's own `cargo-vet` records), and the import is recorded.
2. **Effects contained.** `cargo-vet`'s criteria such as `safe-to-deploy` speak to malice and memory safety, not to "touches no OS effect the package did not declare"; a harmless crate may read `/proc` or the environment. Containment is shown by reviewing the package's own thin wrapper (for example: it opens nothing but the preopens it was given), by turning off dependencies' unneeded I/O features, and, where wanted, by a system-call trace of the tests recorded with the measurements.

#### D3 rulings (2026-12-13)
The owner ruled on seven questions D3 left open:
1. A declaration on a native function that no review record covers is inert. The function keeps today's charge, the package's native slot, which needs `native = [pkg]`, and a warning says the declaration is not in effect. A record that is present but disagrees with the declaration refuses the build.
2. A reviewed package still needs `[permissions] native = [pkg]`. That grant is consent to code that runs at build time; the record is evidence about run time.
3. `@extern(c)` is treated as `@extern(rs)` is. A package that has a record may hold no `@inline_rust`.
4. Debt-floor records for the standard SDK are accepted by the default `--profile critical` policy, and a user's policy can refuse them.
5. Signatures are raw ed25519, written `ed25519:<b64>`.
6. A record pins the direct features only. The transitive feature tree is recorded later, as provenance.
7. One record may cover several SDK modules that share runtime files.

### D4. Evidence is split by who can check it
- **Facts anyone can re-check**: the count and position of every `unsafe` in `native/*.rs` and the locked `[native-deps]`, matched mechanically against the declaration (one difference refuses the build), and agreement across targets. A user's ordinary CI reproduces them.
- **Cost, in two steps**: pass or fail is decided on deterministic counts that do not differ between machines (allocations, wasm instructions, cachegrind instructions; the compile-time gate already uses the last, #5193). PMU measurements on real hardware are attached as provenance: the machine's description, the script, and the record bound to the hash, so a user can rerun them with one command.
- **Which signers to trust is the user's choice.** `--profile critical` takes a policy: whose reviews and measurements to accept, or only the user's own re-check. The standard SDK maintainers' key is one key in the default policy, which the user can replace or refuse.

### D5. Measurement and certificates run on any package
The inspection tool and the certificates run on any package at a version, and their results are stored by content hash. `--profile critical` can then require evidence for every package a build reaches. No package is named anywhere as trusted: there is no `trusted_packages` list and no other exception by name.

### D6. The privileges
| Privilege | Decision |
|---|---|
| `@intrinsic` (callbacks into Almide) | opened later. Policies are first passed as data and as unforgeable capability values (D8); callbacks are designed afterwards as a host and application boundary |
| native effect and place declarations | opened, with D3 |
| `@place_judge` | opened. On an Almide function, the compiler checks from the call graph that the body touches only the declared argument's place, and a false declaration is a compile error. On a native function, "touches nothing outside the given place", symbolic links and `..` included, is part of the review record (D3) |
| measurement and certificates | opened, with D4 and D5 |
| `@targets` | opened, because a package with native code is target-bound; it leaves E085's list |
| the rest of E085 (`@wasm_intrinsic`, `@prim_op`, `prim`, wasm imports from host modules, and the others) | stays refused for now: these reach the runtime core (D2). Each leaves E085's list only when its own decision opens it, `@intrinsic` with the callback design |
| the silently ignored attributes and the stdlib exemptions (E100, E118, the outside-guarantee ledger) | refused outside the stdlib at once (D1); then each is opened with the declaration and review it needs (D3), or the exemption is dropped. E100's exemption is dropped outright: a stdlib source states `import ffi` like any other |

### D7. The vocabulary of permissions is the language's floor
The capability kinds (`FS`, `Net`, `Proc`, `Env`, `KV`, `System`, …) and the target words stay a closed set the language defines. A package declares effects from that set and cannot invent a kind. `System` and the `linux` target stay although no standard-SDK function uses them now.

### D8. What belongs in the standard SDK
A feature is in the standard SDK when most programs need it and it does not tie the language's version to an outside project's. Safety is not a reason either way, since both layers meet the same rules. A feature that reduces authority (`proc = ["."]`) is welcome on the same terms.

A policy passed to a package is built from capability values whose place was judged when they were made (`fs.Preopen` is already such a value: a `mod type` made only by `preopen_read`, which judges `host`). It is not built from strings the caller's check cannot follow.

### D9. The order of work
1. v0.72.0 ships without `wasmhost`, `linux`, `http.start_to` and `fs.preopen_*`.
2. D1's census and gate, D2's debt list, and D3's declarations, `unsafe` matching and review records. These need no PMU hardware.
3. D4's cost evidence and D5's tool on packages; then `wasmhost` is published as an ordinary package from `archive/wasmhost-in-stdlib`, carrying its inspection rows and the owner's 2026-12-10 ruling on its code loader. Nautra's engine moves onto it.

Nothing transitional is added to make a step easier. Until step 3, Nautra keeps its own Rust engine rather than using `wasmhost` without evidence.

## Alternatives

- **Keep `wasmhost` and `linux` in the standard library, marked experimental.** Rejected: every user carries their weight and their trust, and a release ties them to wasmtime. Removing them after a release breaks programs.
- **A third layer of official packages, maintained by the project and trusted by default.** Rejected: it brings back trust by authorship one layer down. The maintainers' key is instead one default in a policy the user controls (D4).
- **Exempt the standard SDK's Rust from D3, trusting it as today.** Rejected: "trusted because it is standard" would survive, and the two layers would differ in trust after all. The runtime core is the exception, because it is the proof boundary itself (D2).
- **Let packages define their own capability kinds.** Rejected: `[permissions]` would fragment, and a user could not read a grant without reading the package (D7).

## Consequences

- The standard SDK stops growing for one product's needs. What a program trusts beyond it is named in its own `almide.toml`, with evidence it can check.
- The SDK modules' Rust has to be brought to D3 over time; that is review work proportional to the debt list.
- Nautra's engine waits for step 3.
- Package authors gain the standard library's means, and with them its obligations.

## Falsifier

- If D1's census shows safety branches that cannot be removed without making package code unsound, the invariant is wrong and this ADR is revisited.
- If deterministic counts cannot decide cost for a class of functions that matters, so that only PMU runs can, D4's split is revisited (the attached provenance remains).
- If, a year after step 3, no package outside the project carries D3 evidence, the obligations are too heavy and are revisited.

## References

- PEP 594: https://peps.python.org/pep-0594/
- Go 1.21 release notes: https://go.dev/doc/go1.21
- Deno standard library on JSR: https://jsr.io/@std
- Deno security and permissions: https://docs.deno.com/runtime/fundamentals/security/
- JEP 11, Incubator Modules: https://openjdk.org/jeps/11
- JEP 472, Prepare to Restrict the Use of JNI: https://openjdk.org/jeps/472
- Pony C FFI and `--safe`: https://tutorial.ponylang.io/c-ffi/
- cargo-vet: https://mozilla.github.io/cargo-vet/
- wasmtime's supply-chain audits: https://github.com/bytecodealliance/wasmtime/tree/main/supply-chain
- WebAssembly Component Model: https://component-model.bytecodealliance.org/
