# The trusted base wasmhost and linux added

`wasmhost` and `linux` left the standard library on 2026-12-12 and return as
ordinary packages. These are the passages `proofs/TRUSTED_BASE.md` carried for
them at almide/almide 678184cf97 (kept on the branch
`archive/wasmhost-in-stdlib`), for the packages to carry forward. Nothing in
this repository reads this file.

From the toolchain table, the embedded wasmtime row:

> | wasmtime (embedded crate) | **51.0.1** | `almide run` / `almide test` on wasm, the fan workers; linked into a native program that uses `wasmhost` (ADR-0043), with wasmtime-wasi and wasmtime-wasi-http of the same version | the stock CLI runs below |

From "On a toolchain bump", step 1:

> The generated Rust keeps its `unsafe` to `runtime/rs` and two
> compiler-emitted preludes (the region arena and the SIGPIPE setup, #4007),
> to wasmtime itself in a program that uses `wasmhost`, and to rustix's system
> calls in one that uses `linux` (ADR-0044), so a soundness bug in safe-Rust
> checking is the case that matters most.

The one runtime `unsafe` line wasmhost carried, the code loader in
`crates/almide-rt-core/src/wasmhost_code_sys.rs`, and the owner's ruling of
2026-12-10 on it are in [runtime-unsafe-allowlist.toml](runtime-unsafe-allowlist.toml)
beside this file. The inspection rows of the removed functions are in
[inspection-rows.toml](inspection-rows.toml).
