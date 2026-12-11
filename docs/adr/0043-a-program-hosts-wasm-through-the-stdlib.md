# ADR-0043: A program hosts wasm through the standard library, its policy written as Almide functions

- **Status**: Proposed
- **Date**: 2026-12-09
- **Scope**: a standard library module through which an Almide program compiles, links, runs and serves WebAssembly, and the hooks through which that program decides what a guest may reach. Not in scope: `almide run --target wasm` itself, which keeps its host; the module's names, which the issues settle.
- **Related**: #5135 (running a command), #5136 (the hooks), #5137 (prepared guests on a pooling allocator), #5138 (serving a `wasi:http` component), #5139 (`http.serve` speed); ADR-0020 (HTTP serving and handler state), ADR-0023 (wasm HTTP over `wasi:http`), ADR-0041 (grants).

## Context

Almide carries wasmtime: `crates/almide-wasm-run` is the host behind `almide run`, `bench` and `test --target wasm`. A program written in Almide cannot use it. A program that runs wasm itself — a container engine, a plugin host, a sandbox for code an agent wrote — has to write that part in Rust and reach it through `@extern`.

Nautra, a container engine for WebAssembly written in Almide, is that case. Everything it decides is Almide; about 4,000 lines of Rust apply the decision, all of it because Almide could not yet: one run on wasmtime, the guest's sockets, name lookups and outgoing `wasi:http` held to its grants, a pool of prepared instances, a served `wasi:http` component. The policy is in that Rust as well, because it is consulted inside wasmtime's hooks and native code cannot call Almide. Where Nautra needed a decision written in Almide from inside a hook, it started a second copy of itself and asked it over a pipe (Nautra ADR-0004 §4). Nautra's ADR-0006 moves all of it into Almide, in stages.

## Decision

The standard library gains a module for hosting wasm, backed by the wasmtime Almide already carries. A program compiles a guest, builds its context from a record (arguments, environment, standard streams inherited or captured up to a limit, preopened directories, limits, a deadline), runs it, and reads how it ended. A guest's socket use, name lookups and outgoing `wasi:http` requests are decided by Almide functions the program hands to the module: a request in, a decision out, as an `http.serve` handler is. The parts whose speed was measured — the body of an HTTP exchange, the pooled instances — stay in the runtime's Rust and are driven by the module; Almide decides, and Rust carries the bytes.

- **StartedRun a guest is a capability of its own**, `Wasm`, declared in `[permissions] allow`. Like `Proc` it has no parent and no other grant implies it: a guest reaches whatever its program hands it — a directory, a socket, a destination — so granting `Wasm` is granting that much. A program whose hooks let the runtime send a guest's requests on its behalf also holds `Net.fetch`, since the connection is the program's.
- **The hooks run on the thread that started the run.** The guest runs on the runtime's threads; each hook call is passed back to the thread that called `run` and answered there, one at a time, while the guest waits. A hook therefore needs no rules for sharing across threads, and it may start another run of its own — a tool call starts a run of another guest — because that thread is not inside the runtime's scheduler when it answers.
- **The module runs on wasm too, on the same engine.** A program compiled to wasm cannot carry wasmtime, so it asks its host to run the guest over one private import, `almide:wasmhost/run` (host op 158, `crates/almide-wasm-run/wit/wasmhost/run.wit`), shaped and bounded as ADR-0025 shapes `almide:process/spawn`:
  - *One engine.* The engine is `crates/almide-rt-core/src/wasmhost_core.rs`. The native runtime (`runtime/rs/src/wasmhost.rs`) and the embedded host (`crates/almide-wasm-run/src/host_wasmhost.rs`) each `include!` it verbatim, so engine settings, compilation, the WASI context, the deadline, fuel, memory ceiling, capture and every text a run ends with come from one source. What each side adds is only how the operands arrive: native's from the generated code, the embedded host's from a frame.
  - *The frame.* `stdlib/wasmhost_wasm.almd` implements `wasmhost.__os_run` on the wasm legs: it writes the operands into one `Bytes` frame of length-prefixed cells (the guest's bytes, stdin, flags, limits, arguments, environment, directories), the leaf `__wasmhost_run` hands it to the host as op 158, and the answer comes back as cells (kind, exit code, trap text, stdout, stderr). Bytes travel as bytes, so a guest's binary output reaches the program unchanged.
  - *Who serves it.* The embedded host (`almide run --target wasm`, the wasm leg of `almide test`) answers op 158 through `almide.fs_call`, and defines the import itself for an artifact that carries it. A directory handed to the guest is an `fs.Preopen` value, which only `fs.preopen_read` and `fs.preopen_write` make: making one is an fs call (a listing, and for a read-write one a write that changes nothing), so it is charged FS.read / FS.write and judged by `[permissions] fs` where it is made, on both legs alike, and a program that hands over no directory needs only `Wasm`. A guest that shares the program's stdout writes after what the program wrote before the run, on both legs: each flushes the program's stdout first.
  - *Stock runtimes refuse at load.* `almide build --target wasm` adds the import, a forwarder behind `fs_call` and `cabi_realloc` only when the op set names op 158, and says so at build time; a stock runtime refuses the module before its first instruction. A component build is refused with E081, since no component world declares the import. `proofs/target-availability.toml` classes `wasmhost.run` `host-capability` on the stock-p1 leg, beside the subprocess family; the structural leg lowers the body like any other.
- **On wasm, the program answers its own hooks, one at a time, on its own thread.** `run_with`'s hooks are closures of the program compiled to wasm, and every hook call stays an ordinary call inside the program: the program asks the host for the run's next question and answers it, over the same import (`almide:wasmhost/run`, host ops 159 to 161):
  - *Start, next, answer.* `stdlib/wasmhost_wasm.almd` starts the run (op 159: the run's frame and the policy's two switches in, a handle out) and loops: op 160 gives the next question (a socket use, a name lookup, an outgoing request, or what became of one sent on) or the run's end; the program calls the one policy function the question names and hands the answer back with op 161. Questions and answers are Bytes frames of cells, so the host reads no Almide data layout.
  - *One engine.* The engine is split into `start` and `StartedRun::next_step` (`wasmhost_core.rs`); native's `run` is the same loop with the policy answered in Rust, and both legs turn a policy's answer into a decision with the same functions (`reply_of`, `socket_reply_of`, `addresses_of`). The guest waits on the runtime's threads while the program answers, as on native.
  - *Nesting.* A hook may start runs of its own, with or without a policy: each run has its own handle, and an inner run ends before the hook that started it returns.
  - *Failure.* A function that fails refuses, as on native. A hook that traps ends the program, as a panic in a native hook does.
  - *Asking, rather than being called.* The first design had the host call a trampoline closure through the exported table. Asking for questions keeps each hook's result block with the program that frees it, and needs no table or globals exported.
- **A policy can move a bind** (#5197). Its answer about a socket use is allow, deny, or bind at another address. A container publishes a port by giving the guest a network of its own; a guest here binds sockets of the machine, so the bind itself is made where the program says (`wasmhost_bind_core.rs`):
  - *Only a bind the guest asked for moves.* Four functions of wasmtime's `wasi:sockets` are replaced in the linker, the bind and the local address of TCP and UDP, in 0.2 and in 0.3; the socket stays wasmtime's. A use wasmtime makes itself (the implicit bind of a connect, a listen, a datagram) goes through its address check, which takes allow or deny and refuses an answer that would move it. Nothing is opened at the address the guest asked for.
  - *The guest is told its own address*, for the socket and for a connection that came in through it. A port it left open (0) is told as the port the socket got.
  - *The policy sees where the socket is.* `TcpListen` is asked with the moved address, since that is what is opened.
- **A forward can replace values in its response** (#5199). The program gives the pairs with its decision (`GuestForward.replace`), and Rust applies them to the headers and to the body as it streams (`wasmhost_replace_core.rs`), so a body still never passes through Almide values (the measured path, above). A hook called with each piece was the alternative: it would put every piece through the calling thread, and leave a value cut in two to each program to find. What the engine cannot read it refuses: the response is asked for unencoded, and one that is encoded all the same fails, where passing it on would hand the guest a value it was promised not to see.
- **Compiled code can be kept between programs** (#5198). `GuestCommand.compiled_dir` names a directory; `wasmhost_code_core.rs` keeps what a guest compiles to there, under the guest's SHA-256 and a hash of everything the engine's code depends on:
  - *The directory is an `fs.Preopen`*, not a path: naming one is an fs call, charged and judged where it is made, so a program cannot reach a directory through the engine that `[permissions] fs` keeps from it. A path in the record would have been a way around the grant.
  - *Only this user's own is loaded.* The file is native code and cannot be checked against anything known before it was made, so whoever can write it runs code as the user. It is loaded only from a directory and a file that are the user's, that nobody else can write and that are no links; wasmtime refuses another version's and another engine's; and a sum at its end finds damage, which wasmtime does not look for in the code. Anything else is compiled again and replaced by a rename.
  - *One `unsafe` line* loads it (`wasmhost_code_sys.rs`), taking only a value the checks make.
  - *wasmtime's own cache* (its `cache` feature) was not used: it reads a file whoever owns it, writes with the process's umask from a thread of its own, and brings a C library (zstd) into every program that links the module.
- **A guest can be prepared once and run many times** (#5137). `wasmhost.prepare` compiles and links a guest under a name; `invoke` and `invoke_with` run it in a fresh instance from wasmtime's pooling allocator (`wasmhost_prepared_core.rs`). A run ends as `run` ends it: both go through the same `link_guest` and `run_linked`.
  - *A name, not a value in a closure.* An app handed to `http.serve` is built once per worker and cannot read a local of `main` (E095), and a guest is prepared by `main`, from what its command line says. `wasmhost.guest("agent")` is pure, so a top-level `let` holds it, and it names the calling package's guest only, as `kv.store` names its store.
  - *Which thread runs what.* `invoke` is an ordinary call and returns the finished run. Concurrency is the caller's: `http.serve` already runs each request on a worker of its own (ADR-0020 §5.5). While fewer runs than a quarter of the cores are in progress the guest runs on that very thread, so a request is accepted, read, run and answered by one thread with no hand-over. With more, runs go to runner threads, one for each core, that go from one waiting run to the next. A policy's hooks are answered by the calling thread, outside the runtime's scheduler, between two steps of the guest; a hook may invoke guests itself, and holds no core while it answers.
  - *What cannot yield is still not waited for.* Epoch checks are compiled in only for a guest with a deadline. A guest without one may hold its core for as long as it likes, so when runs wait and none has begun or ended for 10 ms, the one that has waited longest goes ahead on a thread more.
  - *A full pool and a guest that does not fit are values*: `PoolFull` from `invoke`, with nothing of the guest run, and `DoesNotFit(why)` from `prepare`. A program falls back to `run` for either. `slots` bounds one guest's instances below the pool's 1000. A 64-bit memory, which a slot cannot bound, is refused by compiling for the pool without that proposal, so no second reader of the wasm format is needed.
  - *Memory.* The first 1 MiB of each memory and table slot that has been used stays resident and is reset in place (`PAGEMAP_SCAN` where the kernel has it).
  - *Speed so far* (Apple M4 Pro, 2026-12-11, Nautra's echo and 64 KiB hash, medians of 7 runs, the machine not idle). With one request a connection, `http.serve` and `invoke` answer as many requests as Nautra's Rust engine at 1, 8 and 32 at a time. The slowest hash requests at 32 at a time are slower (p99 11.6 to 11.9 ms against 6.3 to 7.7). With connections kept open Nautra answers 1.2 to 1.7 times as many echo requests, because `http.serve` closes each one. Linux is not measured.

## Amendment: serving a component (#5138; owner decision, 2026-12-11)

```almide
let site = wasmhost.listen(wasm, wasmhost.GuestCommand { timeout_ms: 30000 }, wasmhost.GuestService { port: 8080 })!
println("on port ${site.port}")
wasmhost.serve(site, wasmhost.answers(policy()))!
```

- **Two calls.** `listen` compiles, links and binds, and everything that can be wrong is an error value there; a port of 0 asks for a free one, and the site says which. `serve` runs until a stop signal. The capabilities are `Wasm` and `Net.listen`, and `Net.fetch` for the second as for `run_with`.
- **The bytes stay in Rust.** The engine binds, and hands each request to wasmtime-wasi-http's `ProxyHandler`: a fresh instance for each request of a 0.2 component, from the pool prepared guests use; one instance side by side for 0.3; a deadline for each request, and an instance whose requests are all past it dropped from outside its event loop. No request or body becomes an Almide value.
- **A policy for each of several threads answers.** Requests ask at once, and a hook may take seconds. Two forms were on the table:
  - *(a) The calling thread, one question at a time.* Closures could read `main`'s locals. A slow hook would hold up every other request's questions.
  - *(b) A policy for each thread*, built by the factory `http.serve` uses for its app (`@instance_factory`). A slow hook holds up only its own request. Threads are added as questions find none waiting, up to 64.
  - **The owner chose (b).** A Nautra tool call runs a guest inside a hook: under (a) one slow hook would hold up every request.
- **What (b) costs.** A policy reads top-level items only (E095), so what `main` read from its command line reaches it through `kv`.
- **The embedded host answers one question at a time.** A program compiled to wasm has one thread. It serves with the same engine, over two ops (bind, start) and the existing next-question and answer ops; its requests are side by side and the answers are native's, but a slow hook there does hold up the other questions.
- **Why `answers(policy)`.** The runtime can hold a function value for each thread but knows nothing of the record type `GuestPolicy`. `answers` turns the policy into one function, from a question's bytes to an answer's, so the reading of both is Almide code the two targets share.
- **A limit on requests in flight**, `max_in_flight`, 1000 unless given: as many as the pool has places for instances, so that a 0.2 request past it waits instead of failing for want of one. One that waits longer than a request may take is answered 503. Connections themselves are not counted; one that does not finish a request's head in 10 s is closed, and so is a kept one on which nothing arrives for as long.
- **Stopping** is `http.serve`'s: the first SIGTERM or SIGINT stops accepting and lets the requests in flight end, for no longer than a request may take, and the call returns. A second signal, then or after the call returned, writes out stdout and ends the program with exit 1.
- **Persistent connections are asked for** (`keep_alive: true`), as in `http.serve`. Nautra's own server always keeps them.
- **Measured** on a 14-core Mac (2026-12-11) against `nautra run -p` with the same two 0.3 components, echo and a SHA-256 of 64 KiB, at 1, 8 and 32 connections, with and without a deadline, with a connection for each request and with connections kept: all 24 medians of 5 runs lie within the spread of the two servers' runs or better (echo with kept connections at 32: 157,136 requests a second against 157,946; the hash: 18,492 against 18,469). The policy was asked nothing there; a hook that takes 50 ms, asked by 16 requests at once, answers all of them in 0.06 s natively and in 0.87 s on the embedded host, one at a time.

## Rationale

- **The engine is already here.** `almide-wasm-run` embeds wasmtime 50, links WASI 0.2 and 0.3 and `wasi:http`, and is tested by every wasm leg. Each program that hosts wasm would otherwise pin, configure and update its own copy, and pay for it in each security release (#2955).
- **Policy belongs in the language that checks it.** A hook written in Almide is checked by `[permissions]` and by the compiler's effect rules (ADR-0026); one written in a program's Rust is outside both.
- **The runtime already calls Almide closures it was handed**: `fs.for_each_line` calls its function for each line, and `http.serve` its handler for each request. The hooks are the same shape: a request in, a decision out. Answering them on the calling thread keeps them as plain closures, where `http.serve`'s worker threads need each handler built once per thread (#2665).
- **The measured paths stay where they were measured.** Nautra's `[invoke]` answers 3.3 to 3.5 times as many small requests as `wasmtime serve`, from the pooling allocator, instances prepared once, and runner threads. Putting each body or each instantiation through Almide values would spend that.

## Alternatives

- **Callbacks across `@extern`**, so a program's own Rust calls Almide functions. Useful in its own right, and it would let Nautra's policy move before the engine does. Not chosen as the route: the program would still carry its engine in Rust, which is what is being removed, and the callback needs rules for threads and ownership that the module can keep inside the runtime.
- **A separate package** (`almide/wasmhost`) with native code. It would carry its own wasmtime, a second copy beside the toolchain's, granted through `[permissions] native` by every program that uses it.
- **Leave it in programs.** Every host of wasm written in Almide keeps a Rust engine and a way to ask Almide from it.

## Consequences

- The standard library grows by a module whose engine is large and shared: native and the embedded host run the same file, and a cross fixture (`spec/embedded_cross/wasmhost_run.almd`) holds their output byte for byte.
- A second private `almide:*` interface exists beside `almide:process/spawn`. It is admitted on ADR-0025 §3's four conditions: selected by the op set, loud at load, bounded by the manifest (`Wasm` in `[permissions] allow`, directories by `[permissions] fs`), and one closed interface.
- The embedded host links wasmtime-wasi's preview 1 and 0.2 support and a timer, which it did not need before.
- wasmtime's version becomes part of the language's surface for this module; a wasmtime release that changes behaviour is a change to Almide.
- The runtime calls Almide functions from more places, always on the thread that handed them over.
- Programs that use the module link wasmtime, so its `unsafe` and its Rust version floor become part of what such a program is built from (`proofs/TRUSTED_BASE.md`); a program that does not use the module links none of it.
- The effect system gains a sixteenth leaf, `Wasm`.

## Falsifier

- `spec/embedded_cross/wasmhost_run.almd`, or the component and directory runs of `tests/wasmhost_run_test.rs`, print differently on native and on the embedded host. The one-engine claim is then false.
- A stock runtime runs an artifact that carries `almide:wasmhost/run` without defining it.

- Nautra's `[invoke]` numbers (`bench/docker-comparison/` in Aid-On/nautra) are worse with the module than with its own Rust, and cannot be brought back without the program reaching past the module.
- A program's policy cannot be written as these hooks and needs a callback the module does not have — then callbacks across `@extern` are the general answer, and this module is a special case of them.

## References

- Nautra ADR-0006, the inventory of its Rust and the stages: https://github.com/Aid-On/nautra/blob/main/docs/adr/0006-rust-moves-into-almide.md
- Nautra ADR-0004 §4, the second copy asked over a pipe: https://github.com/Aid-On/nautra/blob/main/docs/adr/0004-signed-requests.md
- wasmtime's pooling allocator: https://docs.wasmtime.dev/api/wasmtime/struct.PoolingAllocationConfig.html
- wasmtime-wasi-http's outgoing request hook: https://docs.wasmtime.dev/api/wasmtime_wasi_http/
