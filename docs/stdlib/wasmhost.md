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
  guest knows it by. Each is an `fs.Preopen`, which only `fs.preopen_read`
  (the guest only reads it) and `fs.preopen_write` (the guest may change it)
  make.
- `memory_bytes`, `fuel`, `timeout_ms`: the ceilings. 0 is none. `memory_bytes`
  is one sum for all the guest's linear memories and tables, a table element
  counted as 8 bytes; a guest that asks for more is refused it, as when a
  machine runs out. `fuel` counts the guest's work in wasmtime's units. A
  computing guest is stopped within 10 ms of `timeout_ms`, and a waiting one at
  once. Both hold from the guest's first step, a module's start function
  included.
- `compiled_dir`: a directory of this machine the guest's compiled code is kept
  in, below.

With `wasmhost.run`, a guest has no network: a socket, a name lookup and an
outgoing `wasi:http` request are all refused. `wasmhost.run_with` gives it a
network that a `GuestPolicy` decides, below.

### What the ceilings do not hold

They hold the guest once it runs. Two things are outside them, so a program
that takes guests from people it does not trust holds these itself, by the size
of the bytes it accepts and by running in a process or container with limits of
its own:

- **Compiling.** A guest is compiled, and linked, before it runs, with no limit
  on the time or the memory that takes. Both grow with the size of the guest,
  and a module written for it makes the compiler do much more than one of that
  size usually does. The time counts against the `timeout_ms` of `run`, which
  then ends `PastDeadline` after the compiler is done and not before.
- **What the runtime keeps for a guest.** The state of its instances, its open
  handles and what it has been sent and has not read are this program's memory,
  not the guest's, and `memory_bytes` does not count them.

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

### Compiled code kept between programs

Compiling is most of a large guest's start. With `compiled_dir`, what a guest
compiles to is kept in a directory, and the next program that runs the same
guest there loads it instead.

```almd check
import fs
import wasmhost

effect fn main() -> Unit = {
  fs.mkdir_p("cache/compiled")!
  let keep = fs.preopen_write("cache/compiled", "")!
  let run = wasmhost.run(fs.read_bytes("database.wasm")!, wasmhost.GuestCommand { compiled_dir: some(keep) })!
  println("${bytes.len(run.stdout)}")
}
```

The guest itself must not be one of them: a run whose `dirs` let the guest write
the directory, a directory inside it or one it lies in is an `err`, and so are
`prepare` and `listen`. A guest given such a directory in one run and run with
this `compiled_dir` in another is not told apart, so give no guest a directory
you keep code in.

The directory is an `fs.Preopen`, so it is reached and judged by
`[permissions] fs` like one a guest sees; its guest path is not used. With one
made by `fs.preopen_read`, code is loaded and none is added.

What is loaded is native code and runs as it is, so whoever can write it can
run code as you. It is loaded only when:

- the directory and the file belong to the user the program runs as, and
  neither the group nor others can write either;
- neither is a symbolic link;
- the file holds what was written there, and wasmtime takes it as made by this
  version of itself, for this machine and for an engine with these settings.

Anything else is passed over: the guest is compiled, and the file replaced by
one of your own, written whole under another name and renamed into place. The
file is made with mode 0600. A directory others can write is not used at all,
except one of your own that is still empty, as `fs.mkdir_p` makes it under a
umask of 002: it is made 0700 first. Nothing tells the program which of these
happened, since the run is the same but for the time it takes to start. A
system without Unix owners and modes keeps nothing.

The code is found by the guest's bytes and everything the engine's code
depends on, so a new guest, a new Almide or other ceilings make a new file.
Old ones stay until the program removes them; removing any file there is safe.

## A network the program decides

### `wasmhost.run_with(wasm: Bytes, c: GuestCommand, policy: GuestPolicy) -> Result[GuestRun, String]`

Runs the guest as `run` does, and asks `policy` about everything it tries to
reach. The policy's functions are Almide functions: the runtime calls them on
the thread that called `run_with`, one at a time, while the guest waits. A
function may start a run of another guest, and one that fails is a refusal.

- `sockets: true` lets the guest open TCP and UDP sockets, and each use is
  asked of `socket(use, address, port)`. The use is wasmtime's name for it:
  `TcpConnect`, `TcpBind`, `TcpListen`, `TcpAccept`, `UdpBind`, `UdpSend`,
  `UdpReceive`. A connect starts with a bind to `0.0.0.0` port 0. `socket`
  answers with a `GuestSocket`:
  - `Allow` or `Deny`.
  - `BindAt(address, port)`, for a `TcpBind` or `UdpBind` the guest asks for:
    the bind is made there, and nothing is opened at the address the guest
    asked for. The guest is told its own address whenever it asks where the
    socket is, and a connection that comes in through the bind is at that
    port too, so a guest that binds `0.0.0.0:6379` can be published at
    `127.0.0.1:16379` without knowing it. `socket` is then asked about the
    socket where it really is (`TcpListen 127.0.0.1:16379`). An address of
    the other family than the socket's fails, as it would if the guest had
    asked for it. Any other use answered with `BindAt` is denied, the bind a
    connect starts with included: it is not one the guest asked for.
- `lookups: true` lets the guest look names up, and each name is asked of
  `lookup(name)`. `none` refuses it; `some(addresses)` is what the guest is
  told. The policy finds the addresses itself, with `net.lookup_host` or any
  other way, so a name is never looked up behind its back.
- Every outgoing `wasi:http` request is asked of `request`, which answers with
  a `GuestReply`:
  - `Refuse`, `NameNotFound` or `Fail(message)`: the guest gets that error.
  - `ReadBody(limit)`: the body is read whole and `request` is asked again
    with it (`BodyRead`), or with `BodyTooLarge` past the limit.
  - `Forward(f)`: the request is sent to `f.addresses` in order, never to the
    name in its URL, which is used only for TLS (the server name and the
    certificate), with `f.headers` in place of the guest's. With `f.keep` the
    response is read whole before the guest sees it. `f.replace` changes what
    the response carries back, below.
  - `Answer(response)`: the guest gets `response`, and nothing is sent.
- `sent` is told what became of a forwarded request: `Received` with the
  address, status, headers and, when kept, the body; or `NotSent` and why.

```almd check
import fs
import net
import wasmhost

effect fn socket(used: String, address: String, port: Int) -> wasmhost.GuestSocket =
  match (used, port) {
    ("TcpBind", 0) => Allow,
    ("TcpConnect", 443) => Allow,
    ("TcpBind", 6379) => BindAt("127.0.0.1", 16379),
    ("TcpListen", 16379) => Allow,
    ("TcpAccept", _) => Allow,
    _ => Deny,
  }

effect fn lookup(name: String) -> Option[List[String]] = none

effect fn request(r: wasmhost.GuestRequest) -> wasmhost.GuestReply =
  if r.host == "api.example.com" and r.scheme == "https" then {
    let addresses = net.lookup_host(r.host)! |> list.map((ip) => net.ip_to_string(ip))
    Forward(wasmhost.GuestForward { addresses: addresses, headers: r.headers, keep: false })
  } else Refuse

effect fn sent(r: wasmhost.GuestRequest, s: wasmhost.GuestSent) -> Unit = ()

effect fn main() -> Unit = {
  let policy = wasmhost.GuestPolicy { sockets: true, lookups: false, socket: socket, lookup: lookup, request: request, sent: sent }
  let run = wasmhost.run_with(fs.read_bytes("agent.wasm")!, wasmhost.GuestCommand { timeout_ms: 30000 }, policy)!
  println("${bytes.len(run.stdout)}")
}
```

### Values the guest must not have

A program can keep a secret from its guest by giving it a placeholder, and
putting the real value in `Forward`'s headers for the hosts it belongs to. A
host that sends back what it was sent would then hand the guest the value.
`replace` is the way back: each pair is a value and what is put in its place,
in the response's headers, its body and its trailers.

```almd
Forward(wasmhost.GuestForward {
  addresses: addresses,
  headers: r.headers |> list.map((h) => (h.0, string.replace(h.1, "secret-1", token))),
  replace: [(bytes.from_string(token), bytes.from_string("secret-1"))],
})
```

Neither the guest nor `sent` sees the value. The body is replaced as it
streams: only bytes a value could begin with wait for the next piece, so a
value is found wherever the body is cut. At each place the longest value is
the one replaced, and what was put there is not read again.

What cannot be read cannot be replaced, so with a `replace` that is not empty
the request asks for an unencoded response (`accept-encoding: identity`) and
for all of it: the guest's `range`, `if-range`, `a-im` and `te` are left out,
since a value taken in two parts is whole in neither. A response whose body is
compressed, or a part of one (206, 226, a `content-range`), all the same fails,
for the guest and in `sent`. A header whose name holds a value is left out, and so is
`content-length` where a replacement has another length than its value. A value
a host changes before it sends it back, in base64 or split over two headers,
is no longer the value and is not found, and neither is one it hands out piece
by piece because the URL or the body asks it to.

## A guest prepared once and run for each request

Compiling, linking and setting up an instance is most of the time a small
guest takes. A program that runs the same guest again and again, a server for
one, prepares it once and gives each request an instance of its own:

```almd check
import env
import fs
import http
import wasmhost

let AGENT = wasmhost.guest("agent")

effect fn answer(req: HttpRequest) -> HttpResponse =
  match wasmhost.invoke(AGENT, wasmhost.GuestCall { stdin: some(http.body_bytes(req)) })! {
    Finished(run) => http.response(200, run.stdout),
    PoolFull => http.response(503, "busy"),
  }

effect fn main() -> Unit = {
  let wasm = fs.read_bytes(list.get(env.args(), 0) ?? "agent.wasm")!
  let c = wasmhost.GuestCommand { args: ["agent"], capture: 1048576, timeout_ms: 25000 }
  match wasmhost.prepare(AGENT, wasm, c, 0)! {
    Ready => (),
    DoesNotFit(why) => panic("the guest does not fit the pool: ${why}"),
  }
  http.serve(8080, (req) => answer(req)!)!
}
```

### `wasmhost.guest(name: String) -> Guest`

The handle of the calling package's guest called `name`. It is pure, so a
top-level `let` can hold it, where a handler given to `http.serve` reaches it.
A package names its own guests only.

### `wasmhost.prepare(g: Guest, wasm: Bytes, c: GuestCommand, slots: Int) -> Result[GuestFit, String]`

Compiles and links the guest. Every run of `g` is then under `c`, its limits,
its directories and its `capture` included; only stdin comes with each call,
and the `stdin` and `inherit_stdin` of `c` are not used. At most `slots` runs
of it may be in progress at once, 0 for as many as the pool holds (1000
instances, shared by all guests). Preparing `g` again replaces the guest for
the runs after it.

`DoesNotFit(why)` is a guest that can run but whose instances the pool cannot
hold: one with a 64-bit memory, or with larger tables than a slot has. Run it
with `run`. `err` is a guest `run` could not start either.

### `wasmhost.invoke(g: Guest, call: GuestCall) -> Result[GuestInvoked, String]`

Runs the guest in a fresh instance, with the stdin in `call` and its `env`
added to the environment in the command. Nothing of one run is seen by the
next. `Finished(run)` says how it ended, as `run` does. `PoolFull` means as
many of its instances as there may be were in use, and nothing was run.

It returns when the run has ended, so guests run at once when the program
calls it from several threads, as `http.serve` calls its handler. As many
guests run at a time as there are cores and the rest wait. A guest with no
deadline cannot be interrupted, so when runs wait and none has begun or ended
for 10 ms, one more is started: a guest that computes for long holds up the
others no longer than that. A guest's deadline is counted from when it starts.

An instance that has been used keeps up to 1 MiB of its memory resident, and
the next run starts from it without faulting its pages in again.

### `wasmhost.invoke_with(g: Guest, call: GuestCall, policy: GuestPolicy) -> Result[GuestInvoked, String]`

The same, with the network `policy` decides, as `run_with` has it decided. Its
functions are called on the thread that called `invoke_with`, one at a time,
and may invoke guests themselves.

## A component served on an address

A component that exports a `wasi:http` handler (`wasi:http/incoming-handler` 0.2 or `wasi:http/handler` 0.3, what `almide build --target wasm` makes of a program that calls `http.serve`) can be served by the program itself. No request or response becomes a value of the program: what it decides is the guest's network.

```almide
import fs
import wasmhost

effect fn forward(r: wasmhost.GuestRequest) -> wasmhost.GuestReply =
  if r.host == "api.example.com" then Forward(wasmhost.GuestForward { addresses: ["192.0.2.10"], headers: r.headers })
  else Refuse

fn policy() -> wasmhost.GuestPolicy = {
  sockets: false,
  lookups: false,
  socket: (_, _, _) => wasmhost.Deny,
  lookup: (_) => none,
  request: forward,
  sent: (_, _) => (),
}

effect fn main() -> Unit = {
  let site = wasmhost.listen(fs.read_bytes("web.wasm")!, wasmhost.GuestCommand { timeout_ms: 30000 }, wasmhost.GuestService { port: 8080 })!
  println("on port ${site.port}")
  wasmhost.serve(site, wasmhost.answers(policy()))!
}
```

### `wasmhost.listen(wasm: Bytes, c: GuestCommand, at: GuestService) -> Result[GuestSite, String]`

Compiles and links the component and binds the address; connections wait until `serve`. `GuestService` is the port (0: one the system picks, which the site's `port` tells), the host, an IP address (`127.0.0.1` when not given), `keep_alive`, whether a client may send more than one request on a connection, and `max_in_flight`, how many requests are in flight at once (1000 when not given, the places the pool has for instances). One more waits for a place, and is answered 503 when it has waited as long as a request may take. There are never more instances than places, so a guest that still computes after its client was answered keeps its place until it is stopped. A client that does not finish a request's head in 10 s is let go, as is a kept connection on which nothing arrives for as long. The size of a body is not limited: it streams to the guest, whose `memory_bytes` bounds what it keeps.

`c` is what each request runs under, as for `run`; its `timeout_ms` is the time one request may take, its instance's start and its response's body included. Past it the client is answered 500, or its response ends where it is, and the guest is stopped within 250 ms. `capture`, `stdin` and `inherit_stdin` are not used: what a guest writes goes to this program's stdout and stderr. A 0.2 handler has a fresh instance for each request. A 0.3 handler is async and one instance takes requests side by side, so what a request leaves in the guest's memory the next one finds.

### `wasmhost.serve(site: GuestSite, answers: GuestAnswers) -> Result[Unit, String]`

Serves until SIGTERM or SIGINT: accepting ends, the requests in flight are answered, and the call returns. A second signal, then or after the call has returned, writes out stdout and ends the program with exit 1, as for `http.serve`. A site is served once.

### `wasmhost.answers(policy: GuestPolicy) -> GuestAnswers`

The network `policy` decides, as `serve` takes it.

Guests ask at once. Natively their questions are answered on several threads, up to 64, each with a policy of its own, so a function that takes long holds up only the request it answers for. Each thread evaluates the argument of `serve` again for itself, as `http.serve` does with its handler, so **a policy reads top-level items only**, never a local of the function that calls `serve` (E095); what `main` read from its arguments reaches it through `kv`.

**Compiled to wasm, the program answers one question at a time.** It has one thread, so a function that takes long holds up the questions of every other request, though not the requests that ask nothing.

## Permissions

Running a guest is the `Wasm` capability, granted in `[permissions] allow`. It
has no parent and no other grant implies it: a guest reaches what its command
opens to it, so granting `Wasm` grants that much. `run_with` also needs
`Net.fetch`: the runtime sends what the policy forwards, so the connection is
the program's.

A directory handed to a guest is a directory the program reaches, and the
program reaches it when it makes the `fs.Preopen`: `fs.preopen_read` reaches
FS.read and `fs.preopen_write` FS.read and FS.write, granted and judged by
`[permissions] fs` like any fs call, with the same refusal, on native and on
wasm alike. A program that hands a guest no directory needs only `Wasm`.

**Targets.** Native and wasm, on one engine, `run` and `run_with` alike. On
wasm the program itself answers `run_with`'s policy: it asks the host for
the run's next question and hands each answer back, on its own thread, one
at a time (ADR-0043). A program compiled to wasm runs its guest on its host's wasmtime: it asks over the private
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

## Signature index (9 functions)

```
// Runs the guest `wasm` to its end under `c`. Any ending is ok, a trap included; err when the run cannot start: bytes that are not a guest, a guest that is not a WASI command, a directory that cannot be opened.
// @since unreleased
effect wasmhost.run(wasm: Bytes, c: GuestCommand) -> GuestRun

// Runs the guest `wasm` as `run` does, with the network `policy` decides. The runtime sends a request the policy forwards, so a program that uses this holds Net.fetch as well as Wasm.
// @since unreleased
effect wasmhost.run_with(wasm: Bytes, c: GuestCommand, policy: GuestPolicy) -> GuestRun

// The calling package's guest called name. Pure: a top-level `let` can hold it, where a served app reaches it; `prepare` puts a guest there.
// @since unreleased
wasmhost.guest(name: String) -> Guest

// Compiles and links the guest `wasm` once, to be run under `c` by each `invoke` of `g`: at most `slots` at a time, 0 for as many as the pool holds. Its stdin comes with each call, not from `c`. Preparing `g` again replaces its guest for the runs after it. err when `run` could not start it either.
// @since unreleased
effect wasmhost.prepare(g: Guest, wasm: Bytes, c: GuestCommand, slots: Int) -> GuestFit

// Runs the guest prepared as `g` to its end in a fresh instance, with no network. It runs on the calling thread, so a server that handles requests on several threads runs as many guests at once. err when no guest is prepared as `g`, or the run cannot start.
// @since unreleased
effect wasmhost.invoke(g: Guest, call: GuestCall) -> GuestInvoked

// Runs the guest prepared as `g` as `invoke` does, with the network `policy` decides, as `run_with` has it decided: each question is answered on the calling thread.
// @since unreleased
effect wasmhost.invoke_with(g: Guest, call: GuestCall, policy: GuestPolicy) -> GuestInvoked

// Compiles and links the component `wasm`, which exports a `wasi:http` handler, and binds the address of `at`. Connections wait there until `serve`. Each request runs under `c` with an instance of its own (a WASI 0.3 handler, which is async, takes requests side by side in one); its timeout_ms is the time one request may take. err when the component cannot be served or the address cannot be bound.
// @since unreleased
effect wasmhost.listen(wasm: Bytes, c: GuestCommand, at: GuestService) -> GuestSite

// The network `policy` decides, for `serve`.
// @since unreleased
wasmhost.answers(policy: GuestPolicy) -> GuestAnswers

// Serves `site` until a stop signal (SIGTERM, SIGINT), then answers the requests in flight and returns; a second signal, then or later, ends the program, as for `http.serve`. No request or response becomes a value of this program. What a guest asks of its network is asked of `answers`: natively on several threads, each evaluating the argument again for itself as `http.serve` does with its handler, so it reads top-level items only.
// @since unreleased
effect wasmhost.serve(site: GuestSite, answers: GuestAnswers) -> Unit
```

## Type index (18 types)

```
// A guest's settings. Each field opens one thing and its default opens nothing: no arguments (args[0] is the guest's own name), no environment, a closed stdin, no directory (dirs takes fs.preopen_read / fs.preopen_write values), no limit. capture 0 gives the guest this process's stdout and stderr; above 0 each is kept, up to that many bytes, and returned. memory_bytes, fuel and timeout_ms 0 mean no ceiling. compiled_dir keeps the guest's compiled code in a directory of this machine (its guest path is not used), so the next program that runs the guest loads it: only from a directory and a file that are this user's and nobody else's to write.
// @since unreleased
type wasmhost.GuestCommand = { args: List[String], env: List[(String, String)], stdin: Option[Bytes], inherit_stdin: Bool, capture: Int, dirs: List[Preopen], memory_bytes: Int, fuel: Int, timeout_ms: Int, compiled_dir: Option[Preopen] }

// A request sent on: to these addresses in order (never to the name in its URL, which is used for TLS only), with these headers in place of the guest's. keep reads the response whole and gives it to the sent hook before the guest sees it; otherwise it streams to the guest. replace puts something else in place of each value (value, replacement) in all the response carries, its headers and its body, however the body is cut as it arrives, before sent or the guest sees it: for a value the program put in the request and the guest must not have. The response is then asked for unencoded, and one whose body is encoded all the same fails.
// @since unreleased
type wasmhost.GuestForward = { addresses: List[String], headers: List[(String, String)], keep: Bool, replace: List[(Bytes, Bytes)] }

// How a guest's run ended: its own exit code, its deadline, its fuel used up, or a trap and what it says.
// @since unreleased
type wasmhost.GuestEnd = Exited(Int) | PastDeadline | OutOfFuel | Trapped(String)

// A finished run: how it ended, and what the guest wrote when the command captured it (empty otherwise).
// @since unreleased
type wasmhost.GuestRun = { ended: GuestEnd, stdout: Bytes, stderr: Bytes }

// A guest's outgoing HTTP request: what it asked for, and its body when the policy asked to read it.
// @since unreleased
type wasmhost.GuestRequest = { method: String, scheme: String, host: String, port: Int, path: String, query: String, headers: List[(String, String)], body: GuestBody }

// A request's body as the policy has seen it: not read yet, read whole, or larger than the policy's limit.
// @since unreleased
type wasmhost.GuestBody = BodyNotRead | BodyRead(Bytes) | BodyTooLarge

// A response the policy gives the guest itself.
// @since unreleased
type wasmhost.GuestResponse = { status: Int, headers: List[(String, String)], body: Bytes }

// What a policy decides about one outgoing request: refuse it, fail it as a name that does not resolve or with a message, ask again with the body read whole up to a limit, send it on, or answer it.
// @since unreleased
type wasmhost.GuestReply = Refuse | NameNotFound | Fail(String) | ReadBody(Int) | Forward(GuestForward) | Answer(GuestResponse)

// A response that arrived for a request sent on: the address it came from, and its body when the forward kept it.
// @since unreleased
type wasmhost.GuestReceived = { address: String, status: Int, headers: List[(String, String)], body: Option[Bytes] }

// What became of a request sent on: its response arrived, or it was not sent and why.
// @since unreleased
type wasmhost.GuestSent = Received(GuestReceived) | NotSent(String)

// What a policy decides about one socket use: deny it, allow it, or make a bind ("TcpBind", "UdpBind") at this address and port instead. The guest is told the address it asked for, and nothing is opened there. BindAt for any other use denies it.
// @since unreleased
type wasmhost.GuestSocket = Deny | Allow | BindAt(String, Int)

// A guest's network, decided by Almide functions. sockets opens TCP and UDP, each use asked of socket (its wasmtime name such as "TcpConnect", the address, the port), which may make a bind somewhere else; lookups opens name lookup, each name asked of lookup (none refuses it, some gives the addresses the guest is told); every outgoing wasi:http request is asked of request, and sent is told what became of one sent on. A function that fails refuses.
// @since unreleased
type wasmhost.GuestPolicy = { sockets: Bool, lookups: Bool, socket: (String, String, Int) -> Result[GuestSocket, String], lookup: (String) -> Result[Option[List[String]], String], request: (GuestRequest) -> Result[GuestReply, String], sent: (GuestRequest, GuestSent) -> Result[Unit, String] }

// Whether a guest was prepared: it is ready to be invoked, or it does not fit the pool its instances would come from and why (a 64-bit memory, or more memories, tables or instances than a slot has). One that does not fit can still be run with `run`.
// @since unreleased
type wasmhost.GuestFit = Ready | DoesNotFit(String)

// What one run of a prepared guest is given besides its command: its stdin (none: empty), and variables added to its environment.
// @since unreleased
type wasmhost.GuestCall = { stdin: Option[Bytes], env: List[(String, String)] }

// What came of invoking a prepared guest: a finished run, or nothing was run because as many of its instances as there may be are in use.
// @since unreleased
type wasmhost.GuestInvoked = Finished(GuestRun) | PoolFull

// Where a component is served: port (0 for one the system picks), host (an IP address), whether a client may send more than one request on a connection, and how many requests are in flight at once (0: 1000, the places there are for instances); one more waits for a place, and past timeout_ms is answered 503.
// @since unreleased
type wasmhost.GuestService = { port: Int, host: String, keep_alive: Bool, max_in_flight: Int }

// A component bound to its address by `listen`, not yet served; port is the one it is bound to.
// @since unreleased
type wasmhost.GuestSite = { id: Int, port: Int }

// A policy as `serve` takes it; `wasmhost.answers(policy)` makes one.
// @since unreleased
type wasmhost.GuestAnswers = (Bytes) -> Result[Bytes, String]
```

<!-- END GENERATED SIGNATURE INDEX -->
