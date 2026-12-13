# ADR-0044: What only the Linux kernel has is a module named for it, declared on a target named for it

- **Status**: Proposed; the module `linux` is superseded by [ADR-0046](./0046-the-safety-level-does-not-depend-on-who-wrote-the-code.md) (the target word `linux` and the capability `System` stay)
- **Date**: 2026-12-10
- **Removed**: the module `linux` this ADR describes was removed from the standard library on 2026-12-12 and returns as a package; the target word `linux` of `@targets` and the capability `System` stay. The state before the removal is on the branch `archive/wasmhost-in-stdlib`.
- **Scope**: the target word `linux` of `@targets(...)`; the standard library module `linux` (being a system's first process, mounts, network interfaces, power); the capability `System`. Not in scope: other operating systems' own modules, and choosing code by platform inside one program.
- **Related**: #5140, #5141; #5149 (declared target availability); #5148 (a module registers itself); #5128 (`process.spawn_detached`); ADR-0026 (effect categories); ADR-0043 (hosting wasm)

## Context

A program started by a Linux kernel as process 1 must do what no other process does. A signal whose default action ends a process does nothing to it. A process whose parent has ended becomes its child, and stays a zombie until it is waited for. The kernel panics when it exits. Nautra runs this way in small virtual machines. The Rust that does it (`native/engine/init.rs`) forks before any thread exists: the parent stays process 1, waits for every child and passes signals on, and the child runs the command line. It also mounts `/proc`, `/sys` and `/dev`, and brings up the network.

Two questions follow for the standard library. None of this means anything on macOS, on Windows or on wasm, and the declaration of #5149 had no word for that: `native` is every operating system. And a fork is safe only before the first thread starts, a rule a function's signature cannot hold.

## Decision

**A fourth target word, `linux`**: the native build for Linux, and no other native build. `native` includes it, so naming both is an error, as `embedded` beside `wasm` is. Which system a build is for is the one its target triple names (`--target x86_64-unknown-linux-musl` on a Mac is Linux), else this machine. Everywhere else the call is refused at check time with E081. `almide test` skips a file that only its declaration keeps off this machine, and says so, as the wasm leg does.

**A module named `linux`.** Every function in it is declared `@targets(linux)`:

| Function | What it does |
|---|---|
| `start_workload(program, args) -> Int` | starts the program as this process's workload; its pid |
| `wait_workload(timeout_ms) -> Int?` | passes signals on and waits for every child; the workload's exit code, or `none` when the time is up |
| `power_off()` | writes file systems to disk and turns the machine off; process 1 only |
| `since_boot_ns() -> Int` | the time since the kernel started |
| `mount(m: Mount)` | mounts a file system |
| `interface_up(interface)` | brings an interface up |
| `add_address(interface, address, prefix)` | gives it an address |
| `set_default_route(interface, gateway)` | sets the default route |

**There is no fork.** `start_workload` starts an executable, which may be this one (`/proc/self/exe`), as its child. The child is a new program from its first instruction, so nothing depends on being called before the first thread, and the unsafe order cannot be written.

**Signals are handled, not masked.** `start_workload` handles the signals it passes on, starts the workload, and `wait_workload` sleeps until a handler wakes it. A mask belongs to one thread, so `sigtimedwait` would miss a signal that another thread took. The handlers are in place before the workload starts, so a signal in between is kept for it, and they are put back when it ends or cannot start.

**Failures are values.** A panic in process 1 stops the kernel, so whatever the kernel refuses is an err.

**`power_off` is process 1's.** Any process of the root user could ask the kernel for it, and the machine would stop under its real init. From another process it is an err.

**A capability of its own, `System`.** It has no parent, and no other grant implies it. A mount hides files that no `fs` place names, an address changes what every process of the machine can reach, and power stops all of them: none of `FS`, `Net` or `Proc` says that much. It is one leaf rather than three, because a program that may mount can replace the files the other two are configured from. `start_workload` carries `Proc` too, with its program held to the manifest's `proc` list as every started program is. `since_boot_ns` is `Time`.

**The runtime adds no `unsafe`.** The system calls go through rustix's safe functions; signal handlers go through `runtime/rs/src/sys.rs`, as `http.serve`'s do. rustix is declared by the module (`// @crate`), so only a program that uses `linux` links it. A program that hosts wasm has it already, under wasmtime.

## Rationale

- **The name says where it works.** `linux.mount` in a source file tells a reader what the refusal would. An `os.linux` would need dotted standard library modules, which the import syntax has for packages only, to say the same.
- **A program for several systems keeps an entry file for each.** The refusal is about what the entry file reaches, so `src/main_linux.almd` may use `linux` beside a `src/main.almd` that does not, and each system builds its own. Choosing inside one file would need a construct the language does not have, and a call that compiles on macOS and fails there is what the declaration exists to prevent.
- **Starting this executable again costs one exec.** From `start_workload` to the first line of the child's `main` took 0.21 to 0.26 ms over eight starts of a 0.5 MB program (arm64 Linux in a virtual machine). What it costs Nautra, a larger program, is measured in its `bench/microvm` before its Rust goes.

## Alternatives

- **`linux.fork()`, documented as safe only before the first thread.** The compiler cannot hold a program to it, and the runtime starts threads (`fan`, `http`, a `process.start` child's readers) at points a program does not see.
- **`linux.supervise(f)`, the workload as an Almide function.** It is a fork underneath, with the same rule, and the closure's captures would be copies.
- **A `native` declaration and an err on other systems.** The program would build for macOS and fail when it ran.
- **ioctl for the network**, as Nautra's Rust uses. rtnetlink takes IPv6 too, replaces what is there instead of failing on it, and needs no `unsafe` structure casts.
- **Own `extern "C"` declarations in a `*_sys.rs` file**, as `proc_detach_sys.rs` has. It is about five more `unsafe` lines to own for calls a widely reviewed crate already wraps.

## Consequences

- Nautra can replace `native/engine/init.rs` with Almide. Its `[permissions]` gains `System`.
- The effect system gains a seventeenth leaf.
- A child started with `process.start` beside a workload may be waited for by `wait_workload`, as any child is, so its outcome may be lost to `process.wait`. The function's documentation says so.
- What needs a machine is not tested in this repository: a kernel with nothing mounted starting the program, the power going off, and the time to the workload. The rest runs in namespaces (`tests/linux_first_process_test.rs`).

## Falsifier

- A program built from these functions misses a signal, or leaves a zombie, that Nautra's Rust does not.
- Nautra's microVM reaches its workload measurably later than with the Rust.
- A program needs to run Almide code in the child before its executable starts. Then the fork has to be offered, and the order has to be checked.

## References

- Nautra's first process in Rust: https://github.com/Aid-On/nautra/blob/main/native/engine/init.rs
- Nautra ADR-0006, stage 5: https://github.com/Aid-On/nautra/blob/main/docs/adr/0006-rust-moves-into-almide.md
- pid_namespaces(7), rtnetlink(7), prctl(2) `PR_SET_CHILD_SUBREAPER`, reboot(2)
