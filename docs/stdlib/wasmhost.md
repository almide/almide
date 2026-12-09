# wasmhost

Runs a WebAssembly guest from this program, on the wasmtime the toolchain
already carries. `import wasmhost`.

A guest is a WASI command: a core module that exports `_start` (WASI 0.1), or
a component that exports `wasi:cli/run` (WASI 0.2 or 0.3, chosen by what the
component imports). The design is recorded in ADR-0043.

```almd check
import fs
import wasmhost

effect fn main() -> Unit = {
  let wasm = fs.read_bytes("hello.wasm")!
  let run = wasmhost.run(wasm, wasmhost.GuestCommand { args: ["hello"], capture: 65536, timeout_ms: 5000 })!
  match run.ended {
    Exited(code) => println("exit ${code}: ${bytes.to_string_lossy(run.stdout)}"),
    PastDeadline => println("stopped at its deadline"),
    OutOfFuel => println("stopped: its fuel is used up"),
    Trapped(why) => println("trapped: ${why}"),
  }
}
```

## What a guest is given

A guest's settings are one record, `GuestCommand`, and each field opens one
thing. A field left at its default opens nothing, so a guest given only its
bytes runs with no arguments, no environment, a closed stdin, no directory, no
network and no limit.

- `args`: the guest's argument list. The first is its own name, as for any
  command.
- `env`: its environment, as name and value pairs. This process's own
  environment is never passed on.
- `stdin`: bytes the guest reads as its stdin. `inherit_stdin: true` gives it
  this process's stdin instead.
- `capture`: 0 gives the guest this process's stdout and stderr. Above 0, each
  is kept in memory, up to that many bytes, and returned in the `GuestRun`.
- `dirs`: directories of this machine the guest sees, each at the path the
  guest knows it by. `readonly: true` keeps the guest from changing anything
  in it.
- `memory_bytes`, `fuel`, `timeout_ms`: the ceilings. 0 is none. A guest that
  asks for memory past `memory_bytes` is refused it, as when a machine runs
  out. `fuel` counts the guest's work in wasmtime's units. A computing guest is
  stopped within 10 ms of `timeout_ms`, and a waiting one at once.

A guest has no network: a socket, a name lookup and an outgoing `wasi:http`
request are all refused.

## How a run ends

### `wasmhost.run(wasm: Bytes, c: GuestCommand) -> Result[GuestRun, String]`

Runs the guest to its end and says how it ended in `GuestRun.ended`:

- `Exited(code)`: the guest ended itself, with this exit code. A component
  whose `run` returns its error has exit code 1.
- `PastDeadline`: it was stopped at `timeout_ms`.
- `OutOfFuel`: it used up its `fuel`.
- `Trapped(why)`: it trapped, and `why` is wasmtime's account of where.

Every one of these is `ok`. An `err` is a run that could not start: bytes that
are not a guest, a guest that is not a WASI command, a directory that cannot
be opened.

A guest is compiled once per process and found again by the SHA-256 of its
bytes, so running the same guest again starts without compiling it.

## Permissions

Running a guest is the `Wasm` capability, granted in `[permissions] allow`. It
has no parent and no other grant implies it: a guest reaches what its command
opens to it, so granting `Wasm` grants that much.

A directory handed to a guest is a directory the program reaches. Under
`[permissions] fs`, a read-only directory needs the read scope and a
read-write one the write scope too, as `fs.read_*` and `fs.write_*` do; one
outside is refused before the guest is compiled, with the refusal any fs call
gives (`fs: "<dir>" is outside [permissions] fs.write`), on native and on wasm
alike.

**Targets.** Native and wasm, on one engine. A program compiled to wasm runs
its guest on its host's wasmtime: it asks over the private
`almide:wasmhost/run` import, and the host answers with the code native runs
(`crates/almide-rt-core/src/wasmhost_core.rs`), so exit codes, trap texts,
fuel, deadlines, memory ceilings, directories and captured output are the same
on both.

- `almide run --target wasm` and `almide test --target wasm` (the embedded
  host) serve the import.
- `almide build --target wasm` writes a core module that carries the import
  and says so. A stock WASI runtime refuses it at load, before the program's
  first line runs; a host that implements `almide:wasmhost/run` runs it.
- A component build (`--component`) is refused at build time (E081): no
  component world declares the import.

<!-- BEGIN GENERATED SIGNATURE INDEX (make stdlib-docs) — do not edit by hand -->

## Signature index (1 functions)

```
// Runs the guest `wasm` to its end under `c`. Any ending is ok, a trap included; err when the run cannot start: bytes that are not a guest, a guest that is not a WASI command, a directory that cannot be opened.
// @since unreleased
effect wasmhost.run(wasm: Bytes, c: GuestCommand) -> GuestRun
```

## Type index (4 types)

```
// A directory of this machine that a guest sees at `guest`; readonly keeps the guest from changing anything in it.
// @since unreleased
type wasmhost.GuestDir = { host: String, guest: String, readonly: Bool }

// A guest's settings. Each field opens one thing and its default opens nothing: no arguments (args[0] is the guest's own name), no environment, a closed stdin, no directory, no limit. capture 0 gives the guest this process's stdout and stderr; above 0 each is kept, up to that many bytes, and returned. memory_bytes, fuel and timeout_ms 0 mean no ceiling.
// @since unreleased
type wasmhost.GuestCommand = { args: List[String], env: List[(String, String)], stdin: Option[Bytes], inherit_stdin: Bool, capture: Int, dirs: List[GuestDir], memory_bytes: Int, fuel: Int, timeout_ms: Int }

// How a guest's run ended: its own exit code, its deadline, its fuel used up, or a trap and what it says.
// @since unreleased
type wasmhost.GuestEnd = Exited(Int) | PastDeadline | OutOfFuel | Trapped(String)

// A finished run: how it ended, and what the guest wrote when the command captured it (empty otherwise).
// @since unreleased
type wasmhost.GuestRun = { ended: GuestEnd, stdout: Bytes, stderr: Bytes }
```

<!-- END GENERATED SIGNATURE INDEX -->
