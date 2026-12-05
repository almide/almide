# ADR-0041: A dependency with no grant of its own reaches nothing — where a project writes `[permissions]`, what a dependency may use is written for that dependency

- **Status**: Proposed. D1 was ruled by the owner on 2026-12-05. Everything under [Open](#open) is undecided and is put to the owner one question at a time; nothing there may be implemented as if it were ruled.
- **Date**: 2026-12-05
- **Scope**: `[permissions]` in `almide.toml`, and what the code of a dependency package may reach. Not in scope: the fifteen categories themselves (ADR-0026 D2), how a dependency is named and fetched (ADR-0035), who may bring native code (`[permissions] native`, #4093).
- **Related**:
  - ADR-0026 D2 (categories), D3 (inferred ⊆ manifest ⊆ host; a dependency's summary in the lock is its later stage), and its Rejected list, which this ADR does not reopen.
  - ADR-0025 §2.4 (`[permissions] proc`), `docs/specs/effect-system.md` §8 (`allow`, `fs`, `native`).
  - ADR-0040 D2 (a `kv` store belongs to the package whose source names it).
  - `docs/roadmap/active/effect-system-capability.md` Phase 3 and `docs/roadmap/on-hold/secure-by-design.md` Layer 4, which sketched a per-dependency grant and listed what to specify first.
  - Security table rows 14, 15, 17–19: `docs/roadmap/active/security-by-construction.md`. #4101 (`allow = []` used to grant everything).
  - Evidence: [`research/spike/permission-grants/`](../../research/spike/permission-grants/README.md).

## Context

`[permissions].allow` is one set for the whole program. The check compares every function outside the stdlib, a dependency's included, with that one set. Two runs of one small project show what that gives and what it leaves (`who/almide/`: an application, and a dependency asked to upper-case a string whose function also writes a file):

- With `allow = ["IO"]` the build is refused, and it is refused for a dependency function the application never calls. A dependency cannot reach past the project's set.
- With `allow = ["IO", "FS.read", "FS.write"]`, written because the application writes a file of its own, the dependency's write passes with no diagnostic. "The application may write, this dependency may not" has no spelling.

The same question was put to other tools by running them. Only one of those run refused the dependency alone (a per-package policy for npm), and it refused at run time, after the application had already written its file. A permission flag of a runtime (two were run) is a grant to the process, so it reaches every package in it.

A second set of runs asked what a permission can say at all: nine sentences, each written as a program (`sentences/`). Of the nine, the 0.70.2 release says two (a directory, a command), one runtime's flags say eight, another's three. The manifest has no place for a host, an environment variable's name, a split of read and write by directory, an exception, a test, or a dependency. What it has that the others lack is the time and the reason: a refusal before the program runs, and the path of calls that reached the refused operation.

## Direction (proposed, not ruled)

A permission states **who** (the project, a dependency, later a test or a function), **what** (the fifteen categories) and **where** (a directory, a host, a variable's name, a command, a store). A value written in the source is judged before the program runs; a value computed at run time is judged when it is used, with the same message. A sentence that joins the first and the third, "this dependency may fetch from this host only", is one none of the tools run could say.

Only D1 below is ruled. The rest of this direction is the list under [Open](#open).

## Decision

### D1 — a dependency with no grant reaches nothing (○ 2026-12-05)

In a project whose `almide.toml` writes `[permissions]`, a dependency for which no permission is written may use no capability. The project's own `allow` is the application's; it is not handed to its dependencies.

```toml
[permissions]
allow = ["IO", "FS.write"]                         # the application's own

[dependencies]
shouty  = { path = "../shouty" }                   # nothing written: reaches nothing
fetcher = { git = "…", allow = ["Net.fetch"] }     # fetches, and nothing else
```

With this manifest the build is refused if `shouty` writes a file, and the refusal is lifted by writing a grant for `shouty`, in the one place a reader of the manifest looks.

- A dependency that reaches no capability needs no line.
- `allow` on the dependency's entry is the spelling the question was put in. The spelling is not ruled apart from that; Open 4 and Open 5 may change it.
- A project with no `[permissions]` is not checked, as today. Whether that stays is Open 9.

**Why.** "Nothing was written, so everything is allowed" is the reading #4101 removed from `allow = []`. A default that grants has to be noticed to be narrowed, and the reader this language is built for does not notice what is absent. Of the tools surveyed, the one whose unit is closest (a component and its dependency components) has the same default.

**Measured cost.** Outside this repository's test fixtures, the organisation has three manifests with `[permissions]`; one of them has a dependency (`porta`, with `porta_sandbox`). That dependency declares `@extern` functions, so it counts as every category and needs a grant of all of them (Open 6).

## Alternatives

- **A dependency inherits the project's set unless a narrower one is written for it.** This is today's behaviour with an opt-in on top. Rejected by D1: a dependency added without a second thought holds everything the application holds.
- **A dependency states its own grant in its own manifest.** Rejected: the party being bounded would be writing the bound. A dependency stating what it *asks for*, which the root must still grant, is a different thing and is Open 10.
- **Refuse at run time, per package.** The one tool run that separates packages does this. It cannot be the only bound here: the refusal comes after other effects of the same run have happened, and nothing is known before the program starts.

## Consequences

- Adding a dependency that performs any effect is a manifest edit. The edit is the review.
- A grant for a dependency that brings native code lists every category, and grows when a category is added: the dialect entry of 2026-12-03 for `KV` already asks this of a project's own `allow`. Open 6.
- `[permissions] native` and a dependency's grant say two things about one package (it may bring foreign code; it may use these categories). Both stay required until Open 6 is ruled.

## Open

Each is a question for the owner. The order is the order they are put.

1. **What is charged to a dependency**: the calls written in its own source, or everything those calls reach (a callback the application hands it, a second dependency it calls). ADR-0026 D1 charges a closure's set to the site that hands the closure over.
2. **A dependency of a dependency**: named by the root manifest (as `[permissions] native` names a package by its origin), or handed down by the dependency between.
3. **Places**: a key for hosts (`net`) and for environment variable names (`env`), and `fs` split into what may be read and what may be written. What a category granted with no place means: every place, as `fs` and `proc` read today, or a refusal until the place is written.
4. **The same keys for a dependency**: whether a dependency's grant takes places as well as categories.
5. **Exceptions**: an entry that removes from a grant ("every host but this one", "this directory but not that file").
6. **Foreign code**: one word for "every category" for a package that brings native code, or the native grant standing for it.
7. **A value computed at run time**: refused at run time with the message the build would have printed (as `fs` does), or refused at build time unless the value is written in the source (as `proc` does).
8. **A bound written in code**: on one test, on one function. `@pure` is the only one today. ADR-0026 leaves the syntax of a declared upper bound open and rejects annotating every function.
9. **A project with no `[permissions]`**: stays unchecked, or its dependencies are bounded all the same.
10. **What a dependency asks for**: whether a package's own manifest lists the categories it needs, as a request the root answers.
11. **An update that widens a dependency's reach**: ADR-0026 D3 records a summary in the lock and requires an acknowledgement; how that meets a written grant.
12. **`Abort` and the stderr write of a panic**: whether a dependency that can fail an `assert` needs a grant for it.
13. **Stores**: whether naming a `kv` store and using a handle that was passed in are one capability or two, and whether a grant names stores.
14. **The report**: a per-dependency view in `almide check --effects`, which lists the entry file's functions only.

## Falsifier

D1 is withdrawn if the refusal is answered by copying. Measured over the organisation's manifests once D1 is enforced: if more than half of the grants written for dependencies equal the project's own `allow`, the default produced a copied line and no review, and the unit or the default is wrong.

## References

- Programs and results: [`research/spike/permission-grants/README.md`](../../research/spike/permission-grants/README.md) (Almide 0.70.0 and 0.70.2, Deno 2.9.8, Node 22.23.1 and 26.13.1, wasmtime 50.0.1, LavaMoat 11.1.8, Go 1.27rc2 with capslock 0.3.4, Python 3.14, Erlang/OTP 28).
- Deno, permissions: <https://docs.deno.com/runtime/fundamentals/security/>
- Node.js, permission model: <https://nodejs.org/api/permissions.html>
- LavaMoat: <https://github.com/LavaMoat/LavaMoat>
- Spin, application manifest (`allowed_outbound_hosts`, `key_value_stores`, `dependencies_inherit_configuration`): <https://spinframework.dev/v4/manifest-reference> and the manifest schema, <https://spinframework.github.io/rust-docs/spin/main/spin_manifest/schema/v2/index.html>. Read, not run; the 4.3.0 binary carries the three keys.
- cargo-acl: <https://github.com/cackle-rs/cackle>. Read, not run (Linux only).
- capslock: <https://github.com/google/capslock>
