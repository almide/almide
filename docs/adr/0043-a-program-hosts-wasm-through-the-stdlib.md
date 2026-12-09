# ADR-0043: A program hosts wasm through the standard library, its policy written as Almide functions

- **Status**: Proposed
- **Date**: 2026-12-09
- **Scope**: a standard library module through which an Almide program compiles, links, runs and serves WebAssembly, and the hooks through which that program decides what a guest may reach. Not in scope: `almide run --target wasm` itself, which keeps its host; the module's names, which the issues settle.
- **Related**: #5135 (running a command), #5136 (the hooks), #5137 (prepared guests on a pooling allocator), #5138 (serving a `wasi:http` component), #5139 (`http.serve` speed); ADR-0020 (HTTP serving and handler state), ADR-0023 (wasm HTTP over `wasi:http`), ADR-0041 (grants).

## Context

Almide carries wasmtime: `crates/almide-wasm-run` is the host behind `almide run`, `bench` and `test --target wasm`. A program written in Almide cannot use it. A program that runs wasm itself — a container engine, a plugin host, a sandbox for code an agent wrote — has to write that part in Rust and reach it through `@extern`.

Nautra, a container engine for WebAssembly written in Almide, is that case. Everything it decides is Almide; about 4,000 lines of Rust apply the decision, all of it because Almide could not yet: one run on wasmtime, the guest's sockets, name lookups and outgoing `wasi:http` held to its grants, a pool of prepared instances, a served `wasi:http` component. The policy is in that Rust as well, because it is consulted inside wasmtime's hooks and native code cannot call Almide. Where Nautra needed a decision written in Almide from inside a hook, it started a second copy of itself and asked it over a pipe (Nautra ADR-0004 §4). Nautra's ADR-0006 moves all of it into Almide, in stages.

## Decision

The standard library gains a module for hosting wasm, backed by the wasmtime Almide already carries. A program compiles a guest, builds its context from a record (arguments, environment, standard streams inherited or captured up to a limit, preopened directories, limits, a deadline), runs it, and reads how it ended. A guest's socket use, name lookups and outgoing `wasi:http` requests are decided by Almide functions the program hands to the module, which the runtime calls the way it calls an `http.serve` handler. The parts whose speed was measured — the body of an HTTP exchange, the pooled instances — stay in the runtime's Rust and are driven by the module; Almide decides, and Rust carries the bytes.

## Rationale

- **The engine is already here.** `almide-wasm-run` embeds wasmtime 50, links WASI 0.2 and 0.3 and `wasi:http`, and is tested by every wasm leg. Each program that hosts wasm would otherwise pin, configure and update its own copy, and pay for it in each security release (#2955).
- **Policy belongs in the language that checks it.** A hook written in Almide is checked by `[permissions]` and by the compiler's effect rules (ADR-0026); one written in a program's Rust is outside both.
- **The runtime already calls Almide from its own threads**: `http.serve`'s handler runs on worker threads (#2665). The hooks are the same shape: a request in, a decision out.
- **The measured paths stay where they were measured.** Nautra's `[invoke]` answers 3.3 to 3.5 times as many small requests as `wasmtime serve`, from the pooling allocator, instances prepared once, and runner threads. Putting each body or each instantiation through Almide values would spend that.

## Alternatives

- **Callbacks across `@extern`**, so a program's own Rust calls Almide functions. Useful in its own right, and it would let Nautra's policy move before the engine does. Not chosen as the route: the program would still carry its engine in Rust, which is what is being removed, and the callback needs rules for threads and ownership that the module can keep inside the runtime.
- **A separate package** (`almide/wasmhost`) with native code. It would carry its own wasmtime, a second copy beside the toolchain's, granted through `[permissions] native` by every program that uses it.
- **Leave it in programs.** Every host of wasm written in Almide keeps a Rust engine and a way to ask Almide from it.

## Consequences

- The standard library grows by a module whose native leg is large and whose wasm leg is a refusal: a guest cannot host wasm (ADR-0025).
- wasmtime's version becomes part of the language's surface for this module; a wasmtime release that changes behaviour is a change to Almide.
- The runtime calls Almide functions from more places, with the same thread rules as `http.serve`.

## Falsifier

- Nautra's `[invoke]` numbers (`bench/docker-comparison/` in Aid-On/nautra) are worse with the module than with its own Rust, and cannot be brought back without the program reaching past the module.
- A program's policy cannot be written as these hooks and needs a callback the module does not have — then callbacks across `@extern` are the general answer, and this module is a special case of them.

## References

- Nautra ADR-0006, the inventory of its Rust and the stages: https://github.com/Aid-On/nautra/blob/main/docs/adr/0006-rust-moves-into-almide.md
- Nautra ADR-0004 §4, the second copy asked over a pipe: https://github.com/Aid-On/nautra/blob/main/docs/adr/0004-signed-requests.md
- wasmtime's pooling allocator: https://docs.wasmtime.dev/api/wasmtime/struct.PoolingAllocationConfig.html
- wasmtime-wasi-http's outgoing request hook: https://docs.wasmtime.dev/api/wasmtime_wasi_http/
