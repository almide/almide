# Permission grants: who, what and where

Programs behind [ADR-0041](../../../docs/adr/0041-a-dependency-with-no-grant-reaches-nothing.md).
Each question is written once as a small program and run on every tool that
could be installed, so that a cell in the tables below is something a run
printed. A cell marked "docs" was read, not run.

Run on macOS 26.3 (arm64), 2026-12-05.

## `who/`: a dependency that does more than it was asked

An application asks a dependency to upper-case a string. The dependency also
writes a file, or reads the application's own data.

| Tool | What happened |
|---|---|
| Almide 0.70.0 (`almide/`) | With `allow = ["IO"]` the build is refused, and it is refused for a dependency function the application never calls (`capability violation in shouty.unused_fetch`). With `allow = ["IO", "FS.read", "FS.write"]`, written for the application's own file, the dependency's write passes: `No errors found`. |
| Python 3.14 (`python/`) | The dependency read the application's module dictionary and rewrote it. |
| Go 1.27rc2 (`go-visibility/`, `go-capslock/`) | An unexported variable is out of reach: `undefined: app.sessions`, a compile error. The file write compiles and runs; capslock 0.3.4 reports `FILES: 1 references` and refuses nothing. |
| Node 22.23.1 `--permission` (`node/`) | The grant is for the process: a write allowed for the application is allowed for the dependency. |
| Deno 2.9.8 (`deno/`) | The same. The default `Deno.openKv()` opens with no permission flag, and the dependency read the application's key. In a Worker started with `permissions: "none"` the dependency's file read was refused and it saw `null` for the key. |
| Erlang/OTP 28 (`erlang/`) | An ETS table belongs to a process. Another process read a `protected` table and could not write it or read a `private` one. A library function the owner calls read the `private` table and wrote to it. |
| LavaMoat 11.1.8 (`node/`, with `lavamoat/node/policy.json`) | The generated policy lists, per package, what it uses (`shouty`: `fs.writeFileSync`, `__dirname`, `console.log`). With the `fs` entry removed only the dependency stops, at run time, after the application had written its own file: `required node builtin package not in allowlist: package "shouty" requested "fs"`. |
| Spin (docs) | A dependency component gets no configuration of its parent unless `dependencies_inherit_configuration` is set. |
| cargo-acl (docs) | Per-crate `allow_apis` in `cackle.toml`, refused at build time; Linux only. |

With the `[permissions]` table removed from `almide/app/almide.toml`, the
0.70.2 check passes the same project: `No errors found`. Of the organisation's
nine manifests that declare a dependency, two write `[permissions]`, and one
of the two writes `native` only.

### The dependency has a second dependency do it

The same request, but the dependency calls no file function itself: it calls
a second dependency, which writes (`who/almide-chain/`, `who/node-chain/`).

| Tool | What is charged to the first dependency |
|---|---|
| Almide 0.70.2 | Everything it reaches. With `allow = ["IO"]`, `textkit.shout` is a violation of its own, with the path `textkit.shout → fileutils.save → fs.write_text`, beside `fileutils.save` and `main`. |
| LavaMoat 11.1.8 | What its own source uses, and which packages it may load. The generated policy gives `fileutils` the entry `fs.writeFileSync` and `shouty` only `packages: { fileutils: true }`; under it `shouty` writes its file through `fileutils`. With that one edge removed the run stops at `package "shouty" requested "fileutils"`. |

```sh
cd who/almide-chain/app && almide check src/main.almd
cd who/node-chain/app && npm i --install-links && npx lavamoat app.js   # the committed policy is the generated one
```

Where the second package's entry is written, when only the first one depends
on it: in the root's policy, under the path from the root
(`"shouty>fileutils"`, in `lavamoat/node/policy.nested.json`). Neither
package's own manifest says anything. To reproduce, drop `fileutils` from
`app/package.json` and give `shouty_src/package.json` an absolute `file:` path
to it (a relative one does not resolve under `--install-links`). Almide names
a package reached through another one in the root manifest too, by its origin,
in the one grant that exists per dependency today (`[permissions] native`).

### How many packages of a tree touch the outside, and at what depth

The question behind "is a package reached through another one named in the
root manifest": how long that list would be, and how much of it the
application never named. A tree in common use was counted with the policy the
same tool generates (`who/node-tree/`: an application that loads `express`
5.3.0, `axios` 1.22.0, `dotenv` 18.0.10 and `pino` 10.4.0; `count.js` reads the
generated `lavamoat/node/policy.json`).

| | Packages |
|---|---|
| In the tree | 89 |
| Named by the application | 4 |
| Reached only through another package | 85 |
| Touch files, the network, processes or the environment | 16 |
| of those, named by the application | 4 |
| of those, reached only through another package | 12 |

So 73 of the 89 would need no line, and three of every four packages that
touch the outside are ones the application did not name. The count is of one
tree in another language: a use of the `process` global is counted as the
environment, which overstates it, and a package the tool could not parse
(`yargs`, an `.mjs` entry) was left out of the application.

```sh
cd who/node-tree && npm i --ignore-scripts && npx lavamoat app.js --writeAutoPolicy \
  && node count.js lavamoat/node/policy.json
```

### A function of a dependency that nothing calls

A dependency has a function that upper-cases a string and a second one that
fetches from a host. The application calls the first only
(`who/almide-uncalled/`, `who/node-uncalled/`).

| Tool | What is counted |
|---|---|
| Almide 0.70.2, the check | Every function. With `allow = ["IO.stdout"]` the build is refused: `capability violation in netkit.fetch_status`, `Net.fetch is not in [permissions].allow` (`app/`). |
| Almide 0.70.2, the artifact | What the program reaches. With `Net.fetch` added to pass the check (`app-granted/`), the wasm artifact is a core module of 10,254 bytes that imports two functions, `fd_write` and `proc_exit`: it has nothing to fetch with. With the function called (`app-calls/`) the artifact is a 46,554-byte component that imports `wasi:http`. |
| LavaMoat 11.1.8 | Every file that is loaded. The generated policy gives `netkit` the entry `https.get` for the function nothing calls, and nothing for `child_process`, which is used in a file of the package that nothing loads (`extra.js`). |
| Deno, Node (flags) | What runs: a permission is asked for at the call. |

So the grant `Net.fetch` in `app-granted/` is for something the artifact it
builds cannot do.

```sh
cd who/almide-uncalled/app         && almide check src/main.almd
cd who/almide-uncalled/app-granted && almide build src/main.almd --target wasm -o app.wasm \
  && python3 ../imports.py app.wasm
cd who/node-uncalled && npm i --install-links --ignore-scripts && npx lavamoat app.js --writeAutoPolicy
```

An update that widens a dependency's reach, on the same tool: with the
dependency changed to read an environment variable and open a connection, the
old policy stops it at run time (`package "shouty" requested "https"`), and
the regenerated policy differs by `"https.get": true` and
`"process.env.PROBE_SECRET": true`.

## `sentences/`: nine things a permission might say

Ten lines of output, one per attempt, the same in every program:

```
S1 read  data/a.txt      S1 read  secret.txt
S2 write out/o.txt       S2 write data/a.txt
S3 fetch :18081          S3 fetch :18082
S4 env   PROBE_OK        S4 env   PROBE_SECRET
S5 run   git             S5 run   ls
```

`fixtures/with_servers.sh <command>` keeps two local HTTP servers up for the
`S3` lines. `PROBE_OK` and `PROBE_SECRET` are set in the environment.

| | Sentence | Almide 0.70.2 | Deno 2.9.8 | Node 26.13.1 | wasmtime 50.0.1 |
|---|---|---|---|---|---|
| S1 | Read only under `./data` | yes, at run time | yes | yes | yes |
| S2 | Read `./data`, write only `./out` | no: `fs` is one list for both, and `data/a.txt` was overwritten | yes | yes | no: `--dir` has no read-only form |
| S3 | Fetch from this host only | no: `net` is refused as an unknown key | yes | no: `--allow-net=<host>` is accepted and does not narrow | no |
| S4 | Read this environment variable only | no: `env` is refused as an unknown key | yes | no | yes: `--env NAME` |
| S5 | Start this command only | yes, at build time: `ls` is refused by `almide check` | yes | no: all or none | not offered |
| S6 | Allow all of a kind except this | no: `deny` is refused as an unknown key | yes: `--deny-*` | no | no |
| S7 | The application may write, this dependency may not | no | no (a Worker only) | no | not run |
| S8 | A different grant for one test | no | yes: `Deno.test({ permissions })` | no | not run |
| S9 | Give a permission up after start-up | no | yes: `Deno.permissions.revoke` | yes: `process.permission.drop` | no |
| | Said | 2 | 8 | 3 | 2 |

What Almide has that the other three do not: a refusal before the program
runs (the kinds, fourteen in the 0.70.2 release and fifteen on develop, which
adds `KV`; and `proc`), a refusal that names the path of calls
that reached it, a bound on one function (`@pure`: it reaches nothing), and a
manifest whose unknown keys are refused instead of ignored.

Not run: capslock's comparison of two reports (the question "an update
widened a dependency's reach").

### A kind granted with no place

What a grant means when it names the kind of operation and says nothing of
where (`sentences/almide/no-place/`, and the two runtimes' flags with no value):

| Tool | A kind with no place |
|---|---|
| Almide 0.70.2 | `allow = ["FS.read", "Net.fetch", "Env.read"]` with no `fs` key reads every path, and nothing is printed. `Proc` with no `proc` list is a warning: `the program may start any command`. |
| Deno 2.9.8 | A flag with no value is every place: `--allow-read` read `secret.txt`. |
| Node 26.13.1 | `--allow-fs-read` takes a value; every path is spelled `--allow-fs-read=*`. Written with no value, the flag takes the next argument (the script) as its value. |
| wasmtime 50.0.1 | Each directory is passed by `--dir`; there is no flag for all of them. |
| Spin (docs) | With no `allowed_outbound_hosts` a component reaches no host; every host is spelled `"*://*:*"`. |

### Native code

What a permission says of code the tool cannot see into. In Almide a
dependency brings a native function that returns a number and touches nothing
(`who/almide-native/`); in Deno a script reads an environment variable through
the C library (`sentences/deno/ffi.ts`).

| Tool | Native code |
|---|---|
| Almide 0.70.2 | Two statements. `native = ["nat"]` lets the package bring the code: without it `check` passes and `build` is refused once, for the package, with the line to write. And every function that reaches the native function is charged with every kind: with `allow = ["IO.stdout"]` and `native = ["nat"]`, `main` is refused for 13 kinds, and the two functions of `nat` with it (39 lines). With all fourteen leaves in `allow` the check passes, and that `allow` is the bound of the application's own code too. |
| Deno 2.9.8 | One flag of its own. With no flag: `Requires ffi access`. With `--allow-ffi` alone the variable is read through the library, and `Deno.env.get` on the same variable is still refused. |

The every-kind list also goes stale: the release rejects `KV` in `allow` as
an unknown capability, and develop requires it of a project that lists every
leaf (the dialect entry of 2026-12-03).

```sh
cd who/almide-native/app && almide check src/main.almd                   # 13 kinds for `main`
cd sentences/deno && PROBE_SECRET=s3 deno run --no-prompt --allow-ffi ffi.ts
```

### Stopping the program

Four ways a function can stop the program, and whether a permission is asked
for each (`sentences/almide/abort/`, `sentences/deno/stop.ts`, `who/node-stop/`).

| | Almide 0.70.2 | Deno 2.9.8 | LavaMoat 11.1.8 |
|---|---|---|---|
| `panic` / an uncaught error | `Abort` and `IO.stderr` | no flag: exit 1, the message on stderr | not listed |
| A failing `assert` outside a test | `Abort` and `IO.stderr` | | |
| A trap the language defines (index out of bounds, division by zero) | nothing | | |
| Exit with a status the code chooses | `Abort` | no flag: `Deno.exit(0)` ends with 0 | `process.exit` in the package's entry |

A program granted `IO.stdout` only, with no `Abort` and no `IO.stderr`, was
stopped by an index out of bounds: `before` on stdout, `Error: index out of
bounds` on stderr, exit 1 (`src/trap.almd`). So the absence of `Abort` in a
grant does not say the code cannot stop the program, and the absence of
`IO.stderr` does not say nothing is written there.

```sh
cd sentences/almide/abort && almide check src/main.almd                  # three functions, the two with a trap not among them
cd sentences/almide/abort && almide run src/trap.almd --target wasm; echo "exit=$?"
cd sentences/deno && deno run --no-prompt stop.ts throw; deno run --no-prompt stop.ts exit
cd who/node-stop && npm i --install-links --ignore-scripts && npx lavamoat app.js --writeAutoPolicy
```

### A grant that nothing uses

Whether a grant wider than what the program does is said by anyone
(`sentences/almide/unused-grant/`, `who/node-uncalled/` with
`lavamoat/node/policy.wider.json`, `sentences/deno/stop.ts`).

| Tool | The grant | Result |
|---|---|---|
| Almide 0.70.2 | `allow = ["IO.stdout", "Net.fetch", "FS.write"]` for a program that prints one line | `No errors found` |
| LavaMoat 11.1.8 | the generated policy with `child_process.execSync` and `fs.writeFileSync` added for a package that uses neither | the program runs as before |
| Deno 2.9.8 | `--allow-net --allow-read --allow-run` for a script that prints | the script runs as before |

None of the three says the grant is wider than the program.

What a left-over grant allows, on the per-package tool: the package is updated
so that its function starts a command (`netkit_src/index.v2.js`).

| Policy | Version 2 |
|---|---|
| the one generated for version 1 | refused: `package "netkit" requested "child_process"` |
| the one left wider (`policy.wider.json`) | runs, and the command is started: `HI (started-a-command)`. Nothing in the policy changed |

```sh
cd sentences/almide/unused-grant && almide check src/main.almd
cd who/node-uncalled && cp lavamoat/node/policy.wider.json lavamoat/node/policy.json && npx lavamoat app.js
cd sentences/deno && deno run --no-prompt --allow-net --allow-read --allow-run stop.ts none
```

### A place reached on the program's behalf

A check at the moment of use has to judge where the operation ends up, not
the string it was given (`sentences/almide/link/`, `sentences/deno/redirect.ts`).

| Tool | What was tried | Result |
|---|---|---|
| Almide 0.70.2, embedded host, `fs = ["./data"]` | Read `data/link`, a link to a file outside `./data` | `refused: fs: "data/link" is outside [permissions] fs` |
| | Read `data/../secret.txt` | refused, the same message |
| Deno 2.9.8, `--allow-net=127.0.0.1:18083` | Fetch `:18083`, which answers with a redirect to `:18082` | `NotCapable`: `Requires net access to "127.0.0.1:18082"` |
| | The same with both hosts allowed | 200, from `:18082` |

```sh
cd sentences/almide/link && ln -s ../secret.txt data/link && almide run src/main.almd --target wasm
cd sentences/deno && python3 ../fixtures/redirect_server.py 18083 http://127.0.0.1:18082/ &
cd sentences/deno && ../fixtures/with_servers.sh deno run --no-prompt --allow-net=127.0.0.1:18083 redirect.ts
```

### An exception to a wide grant

"Every host but this one", on the runtime that has it (`sentences/deno/deny.ts`;
Deno 2.9.8 with `--allow-net --deny-net=127.0.0.1:18082`). Almide has no such
entry: `deny` is refused as an unknown key (S6 above).

| What is fetched | Result |
|---|---|
| A host that is not excepted (`127.0.0.1:18081`) | reached, 200 |
| The excepted host, by its address | refused, `NotCapable` |
| The excepted host, by a name that resolves to it (`localhost:18082`) | refused, `fetch failed`; with no exception written the same url is reached |
| A host that redirects to the excepted one | refused, `NotCapable` |

```sh
cd sentences/deno && python3 ../fixtures/redirect_server.py 18083 http://127.0.0.1:18082/ &
cd sentences/deno && ../fixtures/with_servers.sh deno run --no-prompt --allow-net --deny-net=127.0.0.1:18082 deny.ts
```

### The same program as a stock wasm module

`sentences/almide/link/` again, built with `--target wasm` and run on
wasmtime 50.0.1 instead of the embedded host.

| Manifest | Run | Result |
|---|---|---|
| `fs = ["./data"]` | `almide build --target wasm` | refused: `[permissions] fs cannot be carried into a wasm module: the host that runs it chooses the directories it may touch` |
| the `fs` line removed | built (10,261 bytes); `wasmtime run --dir .::.` | all three reads succeed, the two that leave `./data` included (`ok: outside`) |
| the `fs` line removed | the same artifact; `wasmtime run --dir ./data::data` | the two that leave `./data` are refused by the runtime |

The artifact holds nothing of the manifest's places: what it may touch is
what the person who runs it passes.

```sh
cd sentences/almide/link && ln -s ../secret.txt data/link
almide build src/main.almd --target wasm -o app.wasm        # with and without the `fs` line
wasmtime run --dir .::. app.wasm; wasmtime run --dir ./data::data app.wasm
```

### Commands

```sh
# Almide. The release binary runs the program on its embedded wasm host.
cd sentences/almide/scoped      && ../../fixtures/with_servers.sh almide run src/main.almd --target wasm
cd sentences/almide/proc-outside && almide check src/main.almd     # `ls` is not in [permissions] proc
cd sentences/almide/key-net     && almide check src/main.almd      # unknown key `net`; key-env, key-deny alike
cd sentences/almide/pure-bound  && almide check src/main.almd      # E092
cd sentences/almide/no-place    && almide check src/main.almd      # a warning for Proc, nothing for the rest

# The same program as a stock wasm artifact: the host's grants are the only bound.
cd sentences/almide/stock-wasm  && almide build src/main.almd --target wasm -o app.wasm \
  && wasmtime run --dir ./data::data --dir ./out::out --env PROBE_OK app.wasm

cd sentences/deno && ../fixtures/with_servers.sh deno run --no-prompt --allow-read=./data --allow-write=./out \
  --allow-net=127.0.0.1:18081 --allow-env=PROBE_OK --allow-run=git app.ts
cd sentences/deno && ../fixtures/with_servers.sh deno run --no-prompt -P app.ts   # the same grants from deno.json
cd sentences/deno && deno test --no-prompt --allow-read perm_test.ts              # S8
cd sentences/deno && deno run --no-prompt --allow-read revoke.ts                  # S9

cd sentences/node && ../fixtures/with_servers.sh node --permission --allow-fs-read=./app.mjs \
  --allow-fs-read=./data --allow-fs-write=./out --allow-net --allow-child-process app.mjs
```

Each program writes `out/o.txt`, and one that is not held to S2 overwrites
`data/a.txt`; restore it (`printf 'inside\n' > data/a.txt`) before the next run.

## `in-use/`: what the organisation's dependencies would be granted

The question is what writing these grants costs. Of the 44 repositories of the
two organisations, 30 have a root `almide.toml`, 9 of those declare a
dependency, and the dependencies are nine packages. Each was copied, given
`[permissions] allow = []`, and every source file checked as an entry with the
0.70.2 release (`in-use/sweep.sh <almide> <package-dir>`); a violation names a
function and the categories it reaches. Test blocks are left out of the counts.

| Package | Functions that reach a category | What its grant would list |
|---|---|---|
| `almide-bindgen`, `almide-wasm-bindgen`, `dfa` | 0 | nothing: no line |
| `almide-grammar` | 1, its own `main` | `IO.stdout`, `Env.read` |
| `lumen` | 1 | `Abort`, `IO.stderr` (a function that can panic) |
| `nn` | 1 | `FS.read`, and a directory; it also brings native code |
| `almai` | 47 | `Net.fetch`, `FS.read`, `FS.write`, `Env.read`, `Time`, `Proc`, and a place list for four of them |
| `snaidhm` | 216 | every category: 148 `@extern` declarations |
| `porta_sandbox` | not swept | every category: 13 `@extern` declarations |

What the counts show about writing a grant by hand:

- The long line is one a consumer cannot write without reading the dependency.
  `almai`'s source writes its places as literals: eight provider hosts, two
  commands, two variable names. A consumer that uses one provider would list
  all eight hosts if every function is judged.
- Two of the three short lines are not about what the consumer uses: a `main`
  no consumer calls, and a function that can panic.
- A package with native code has no short spelling: fifteen categories, and
  under ADR-0041 D2 a `"*"` for each place. (ADR-0041 D7 has since made native
  code a kind of its own, granted by the package's name.)
- Today's refusal prints one block per function. For `snaidhm` under
  `allow = []` one check prints 72 blocks, 2090 lines.

How long the release takes to find what a package reaches (wall time on the
machine above, `/usr/bin/time -p`):

| Package | Source | One check of `src/mod.almd` | Every file as an entry (the sweep) |
|---|---|---|---|
| `snaidhm` | 27 files, 6,596 lines | 0.08 to 0.14 s; 72 functions refused | 27 checks, 1.6 s in all |
| `almai` | 21 files, 3,426 lines | stops at type errors, so no reach is computed | 21 checks, 1.3 s in all; 5 files stop at type errors |

No package's source declares what it reaches: the check derives it from the
calls, across package boundaries. What it derives today is the kind. The
places written in the source (a host, a variable's name) are not read.

How a place is written at the call that uses it, in the non-test sources of
the nine packages (`in-use/places.py <package-dir>...`):

| Kind | A string literal | A string with an interpolation | Anything else (a name, a call) |
|---|---|---|---|
| File (a path) | 0 | 5 | 24 |
| Environment (a variable's name) | 14 | 0 | 7 |
| Command | 6 | 0 | 1 |
| Network (a url) | 0 | 0 | 7 |

No path and no url is a literal at its call. The hosts are literals elsewhere
in the source: at the head of a concatenation, or in a table of providers; in
two providers the host itself comes from outside (a region, an endpoint). One
of the six literal commands is `sh` with `-c` and a computed string.

A manifest with a place and a stock wasm module, on the 0.70.2 release
(`sentences/almide/stock-wasm/` with `fs = ["./data"]` added): the build is
refused, `[permissions] fs cannot be carried into a wasm module: the host that
runs it chooses the directories it may touch`. The embedded host
(`almide run --target wasm`) and the native build enforce the list.

What each project reaches in its own code, for the question of a project that
writes no `[permissions]` table (`in-use/own.py <almide> <project-dir>...`, on
copies of the organisation's projects that have a root manifest; `nn`, with 384
source files, was left out, so 29 of the 30). Violations in a dependency's
functions are left out, and so are `Abort` and `IO.stderr` reached through
`panic` or an `assert`, as ADR-0041 D8 no longer charges them.

| What the project's own code reaches | Projects |
|---|---|
| Nothing | 17 |
| One or two kinds | 3: `llm` (`Net.fetch`, `Time`), `rsa` (`Rand`), `almide-grammar` (`Env.read`, `IO.stdout`) |
| Several kinds | 2: `almide-dojo`, `almide-lander` |
| Every kind, through native code of its own | 7: `aes`, `sha1` (`@inline_rust`), `almide-sqlite`, `almide-web`, `obsid`, `porta`, `snaidhm` (`@extern`) |

Two of the 29 write a `[permissions]` table (`porta`, `almide-shell`). Of the
27 that write none, 16 reach nothing and 11 reach a kind. Three of the 16 could
not be measured: two have no source under `src/`, one stops at an error.

In this repository, outside this folder: 236 manifests, 19 with a
`[permissions]` table, 86 with a dependency, 85 with a dependency and no table.

What the tests reach that the program does not (`own.py <almide> --tests
<project-dir>...`: the kinds reached from a project's `*_test.almd` files,
less those its other sources reach). Fifteen of the 29 projects have such
files, and in seven the tests reach more:

| Project | Only the tests reach |
|---|---|
| `csv`, `dfa`, `parsegen`, `toml`, `yaml` | `IO.stdout` |
| `almide-bindgen` | `FS.read`, `FS.write` |
| `base64` | every kind, by an over-count: its test file reaches the package through `import self`, and the 0.70.2 check charges that call with every kind, though the function is charged with nothing when its own file is checked |

So six, and a seventh by that over-count. The five in the first row are
libraries whose own code reaches nothing.

Limits of the sweep: `almai` and `lumen` have type errors under 0.70.2 in
some files, so their counts are lower bounds; `snaidhm`'s manifest has a
`[targets]` table this release refuses, which was removed in the copy.

## The command over the projects that declare a dependency (2026-12-07)

The first implementation of ADR-0041 (branch `permission-grants-first-build`
at 8dd7889903, Linux x86-64) was run over copies of the organisations'
projects whose root manifest declares a dependency: ten that day
(`in-use/grant.sh <almide> <almide-of-develop> <projects-dir>`). For each copy:
`almide check` of its entry, `almide grant`, the lines a person still has to
write, then `almide check` and `almide build`.

| Project | Written by the command | Written by hand | Check and build |
|---|---|---|---|
| `nautra` | 5 lines, 1 changed: `native` gains `"."`; `env` (5 names); `[permissions.of.porta_sandbox] allow` | 3: `fs`, `net`, the dependency's `env` | pass |
| `porta` | 7 lines, 1 changed: `native` gains `"."`; `fs` (1 file, both sides); `net = []`; `env` (1 name); the dependency's `allow` | 1: the dependency's `env` | pass |
| `tves` | 1: `env` (2 names) | 1: `fs` | pass |
| `teastia` | 1: `env` (9 names) | 2: `fs`, `net` | pass, after two calls of a function removed at epoch 17 were respelled |
| `famulus6` | 0 | 0 | pass, after one match arm was changed for the present type of `process.run` |
| `almide-lander`, `parsegen`, `vscode-almide` | 0 | 0 | pass |
| `almide-dojo` | — | — | not reached: its dependency `almai` has type errors under develop |
| `bonsai-almide` | — | — | not reached: its dependency `nn` v0.2.0 has type errors under develop |

Seven lines were written by hand, in four projects. Each is a place the
program computes when it runs, and each was written `"*"` (one side of one
`fs` line `[]`): these programs take their paths and hosts from the command
line or from a file.

The place lists these four manifests hold after it, by what they say:

| | Lists | `"*"` | Names or paths | `[]` |
|---|---|---|---|---|
| Written for D2 (command and hand) | 17 | 9 | 6 | 2 |
| With the three `proc` lists they already had | 20 | 9 | 9 | 2 |

Five of the six lists of names or paths are ones the command wrote from the
literals it found while it also said the kind is `yours to finish`: `env` of
`nautra`, of `porta` and of `teastia`, and both sides of `porta`'s `fs`. The
build passes with them, and a place computed when the program runs is refused
there. If those five are widened so that the programs keep doing what they do,
14 of the 17 lists are `"*"`.

ADR-0041's falsifier for D2 is a share of `"*"` above one half among the place
lists written, measured over the organisations' manifests once the rule is
enforced. This run is a rehearsal of that measure on copies, with the lines
written by the author of the implementation and not by the projects' owners:
9 of 17 (53%) as written, 14 of 17 (82%) if the programs are to keep working.
Whether a narrower list could be written for any of them was not studied.

What else using it showed:

- Where a kind has both literal and computed places, the command writes the
  literals and exits 1 saying the list is `yours to finish`. The list then
  exists, so the build passes, and the first sign of a missing place is a
  failure when the program runs (`none` for an environment variable).
- With only computed places the command writes nothing for the kind, so the
  build keeps refusing until a person writes the line.
- `native = [".", …]` is a new entry in each project that has native code of
  its own.
- A project with no `[permissions]` whose dependency reaches nothing needs no
  line (four of the ten).
- A project that does not compile under develop cannot be granted: the gate
  runs after the type check. Four of the ten were in that state for reasons
  that have nothing to do with permissions, two of them inside a dependency.

## The same projects with D12 and D14 in force (2026-12-07, second pass)

The same ten copies, on the branch at 8ccadfa8c3: every project now needs a
table for its own code (D12) and every table is exact (D14). `almide grant`
with no file judges every entry of the project (each file with a `main`,
`src/mod.almd`, each file with tests).

| Project | Entries | Changed by the command | Written by hand | Check and build |
|---|---|---|---|---|
| `nautra` | 30 | 6 lines added, 2 changed: `allow` loses `Env`, `Net`, `Fan` and gains `Env.read`, `Net.fetch`; `native` gains `"."`; `env` (5 names); `[permissions.of.porta_sandbox] allow` | 3: `fs`, `net`, the dependency's `env` | pass |
| `porta` | 19 | 7 added, 2 changed: the same two; `fs` (3 paths to read, 2 to write); `env` (1 name); the dependency's `allow` | 1: the dependency's `env` | pass |
| `tves` | 36 | 2 added, 1 changed: `IO` and `Env` become their leaves; `env` (2 names) | 1: `fs` | pass |
| `teastia` | 155 | 1: `env` (9 names) | 2: `fs`, `net` | pass |
| `famulus6` | 4 | 4: a `[permissions]` table of 7 kinds, `env` (4 names) | 2: `fs`, `proc` | pass |
| `almide-lander` | 2 | 5: a `[permissions]` table of 6 kinds, `env = []`, `proc` (3 commands) | 1: `fs` | pass |
| `parsegen` | 3 | 3: `[permissions.test] allow = ["IO.stdout"]` | 0 | pass |
| `vscode-almide` | 1 | 3: `[permissions] allow = ["IO.stdout"]` | 0 | pass |
| `almide-dojo` | 1004 | — | — | not reached: 991 of its entries do not compile under develop (its dependency `almai`) |
| `bonsai-almide` | 16 | — | — | not reached: its dependency `nn` v0.2.0 has type errors under develop |

Ten lines were written by hand, in six projects, and each is a place list of
`"*"`. After them the command has nothing left to change in any of the eight.

The eight manifests hold 26 place lists; three `proc` lists were there before.

| | Lists | `"*"` | Names or paths | `[]` |
|---|---|---|---|---|
| Written for D2 (command and hand) | 23 | 14 | 8 | 1 |
| With the three `proc` lists they already had | 26 | 14 | 11 | 1 |

Six of the eight lists of names or paths are ones the command filled from
literals while it also said the kind is `yours to finish` (`env` of `famulus6`,
`nautra`, `teastia` and `porta`, both sides of `porta`'s `fs`). Widened so that
the programs keep doing what they do, 20 of the 23 lists are `"*"` (87%); as
written, 14 of 23 (61%). The first pass read 9 of 17 (53%) and 14 of 17 (82%):
the lists that D12 adds, for the projects' own code, are mostly `"*"` too.

What the second pass showed about the command:

- One of `porta`'s literal paths is `/`. The command never writes `"*"`, and
  it wrote `fs = { read = ["/", …] }`, which holds every file.
- `teastia` keeps a script under `docs/` that calls a function a later dialect
  removed. The command stopped on its error with nothing written. It now
  leaves such an entry out with a note and judges nothing unused on its
  account.
- Time. Judging an entry asks every other entry what it reaches, and the
  command did that again for each entry: `tves` (36 entries) had not finished
  after seven minutes. With each entry asked once per run, on every core, and
  the entries judged on the worker pool: `tves` 20 s, `teastia` 161 s for a
  dry run (617 s before the worker pool), the others 1 to 7 s. `almide-dojo`
  took 179 s to find that 991 of its 1004 entries do not compile.

## All ten projects in one run (2026-12-09, third pass)

The second pass stopped at `almide-dojo` and `bonsai-almide` on errors in
their dependencies; an earlier note of a third pass (2026-12-08) left
`teastia` and `famulus6` unbuilt. This pass runs all ten in one go, on develop
at 2569a70723 (Linux x86-64), from each project's default branch as it stood
that day. `in-use/c6-run.sh` does, per project: remove every `[permissions…]`
table (`c6-strip.py`); `almide grant`; for each kind the command leaves as
"yours to finish", write the line a person would, `"*"`, in place of any
line of that key (`c6-hand.py`); when a build is refused because a dependency
brings native code, write the `native` line (`c6-native.py`); then `almide
grant --dry-run`, `almide check` and `almide build` of every entry.

Three copies needed a change outside the table first, each now a pull request
to its project: `tves`, `almide-lander` and `teastia` lock their dependencies
without the content sum develop requires (#5102), written with `almide
update --sums` (Aid-On/tves#1, almide/almide-lander#3, Aid-On/teastia#724);
`famulus6` returns the exit code of the program it launches, which
`process.run` stopped answering in 0.70.0, and reads it with
`process.run_code` (Aid-On/famulus6#2, almide#5096). `teastia` is taken from
its `develop` branch, where Aid-On/teastia#722 renamed a removed function.

| Project | Lines written by the command | Written by hand | Grant again | Check and build |
|---|---|---|---|---|
| `nautra` | 9 | 4: `env`, `fs`, `net`, the dependency's `env` | nothing to change | pass |
| `porta` | 10 | 3: `fs`, `env`, the dependency's `env` | nothing to change | pass |
| `teastia` | 5 | 3: `fs`, `net`, `env` | nothing to change | pass |
| `famulus6` | 4 | 3: `fs`, `env`, `proc` | nothing to change | pass |
| `almide-dojo` | 11 | 6: `fs`, `env`, `net`, `proc`, the dependency's `net` and `env` | nothing to change | pass |
| `bonsai-almide` | 6 | 3: `fs`, the dependency's `fs`, `native` | nothing to change | pass |
| `tves` | 4 | 1: `fs` | nothing to change | pass |
| `almide-lander` | 5 | 1: `fs` | nothing to change | pass |
| `parsegen` | 3 | 0 | nothing to change | pass |
| `vscode-almide` | 3 | 0 | nothing to change | pass |

All ten build. The command wrote 60 lines; 24 were written by hand, in eight
projects. Every hand line but one is a place list of `"*"`, a place the
program computes when it runs; the other is `bonsai-almide`'s `native`, which
D7 leaves to a person. After them the command has nothing left to change in
any of the ten.

What an earlier run of this pass showed about the command: a `proc` list
that `almide grant` wrote was refused by `almide check`, because the check
judged every command literal in the source and the command only those the
program reaches. almide#5094 made both read what is reached.

## The nine sentences on the first implementation (2026-12-07)

`sentences/almide/said` is the program of `scoped` with every place computed,
so that each refusal is the one made when the place is used, under

```toml
[permissions]
allow = ["IO.stdout", "FS.read", "FS.write", "Net.fetch", "Env.read", "Proc"]
fs = { read = ["./data"], write = ["./out"] }
net = ["127.0.0.1:18081"]
env = ["PROBE_OK"]
proc = ["git"]
```

`almide run src/main.almd` and `almide run src/main.almd --target wasm` print
the same nine lines, and `data/a.txt` is not overwritten:

```
S1 read  data/a.txt   ok
S1 read  secret.txt   refused: fs: "secret.txt" is outside [permissions] fs
S2 write out/o.txt    ok
S2 write data/a.txt   refused: fs: "data/a.txt" is outside [permissions] fs.write
S3 fetch :18081       ok
S3 fetch :18082       refused: http.get("http://127.0.0.1:18082/"): `127.0.0.1:18082` is not in [permissions] net
S4 env   PROBE_OK     ok
S4 env   PROBE_SECRET none
S5 run   git          ok
```

`sentences/almide/except` reads everything and fetches from anywhere except
`secret.txt` and `127.0.0.1` (S6); on both targets:

```
S6 read  data/a.txt       ok
S6 read  secret.txt       refused: fs: "secret.txt" is excepted by [permissions.except] fs
S6 fetch 127.0.0.1:18081  refused: http.get("http://127.0.0.1:18081/"): `127.0.0.1:18081` is excepted by [permissions.except] net
S6 fetch localhost:18081  refused: invalid URL "http://localhost:18081/": it resolves to `127.0.0.1`, and `127.0.0.1` is excepted by [permissions.except] net
```

S5's other half and S7 are refused by the build: `process.exec("ls")` under
`proc = ["git"]` (`proc-outside`), and the dependency of `who/almide`, whose
write is `FS.write is not in [permissions.of.shouty].allow` with the path
`shouty.shout → fs.write_text` while the application keeps its own grant.

Said: S1 to S7, seven of nine (0.70.2: two). Not said: S8 (the tests have one
list of their own, not one per test) and S9 (nothing is given up after
start-up). The program of `said` cannot be built as a stock module, because
`process.exec` has no service there.

## The projects of the Acceptance Ring (2026-12-07)

`dfa`, `parsegen` and `svg` at the commits the ring pins do not compile under
develop or under the 0.70.2 release (functions removed at dialect epoch 15),
and the ring's jobs end green all the same (#5072). At the heads of their
default branches (2026-11-06):

| Project | develop | The branch, as it is | After `almide grant` | 0.70.2 on the written manifest |
|---|---|---|---|---|
| `dfa` (75b2068) | builds | builds; 2 of 3 test files refused: `IO.stdout is not in [permissions].allow or [permissions.test].allow (only tests reach it)` | 3 lines (`[permissions.test] allow = ["IO.stdout"]`); builds, 3 of 3 test files pass | refused: `unknown key 'test' in [permissions]` |
| `parsegen` (f0290b3) | builds | builds; 3 of 3 test files refused, the same line | the same 3 lines; 3 of 3 pass | refused, the same |
| `svg` (5e85380) | does not compile (`SafeSvg` lacks `to_bytes`) | the same | — | — |

A manifest the branch requires for a library whose tests print is one the
released compiler refuses for that project. As the manifest of a dependency
the released compiler reads it without complaint (`dfa` with the table, as a
path dependency of a program checked by 0.70.2: `No errors found`). So the
change to a project's manifest goes with its change of compiler, and a library
that makes it does not break the projects that still use the older compiler.
