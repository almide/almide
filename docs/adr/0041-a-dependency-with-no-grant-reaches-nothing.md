# ADR-0041: A dependency with no grant of its own reaches nothing, and a category that has a place is granted with its place — where a project writes `[permissions]`, what is not written is not allowed

- **Status**: Proposed. D1, D2 and D3 were ruled by the owner on 2026-12-05, D4 to D17 on 2026-12-06. D8 amends ADR-0026 D2. D12 is ruled with a condition that must be met before it is implemented. By the owner's direction of 2026-12-06 the rulings are the design of a first implementation and are put again once it has been built and used ([below](#built-once-then-put-again-direction-of-2026-12-06)). Everything under [Open](#open) is undecided and is put to the owner one question at a time; nothing there may be implemented as if it were ruled.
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

Each part of that exists somewhere already: a per-package policy at run time, places on a runtime's flags, a place that must be written, a refusal at build time for categories. Joining them makes the manifest say more than any one of them, and no more than that. What the manifest is for is a reader who does not read the code: **what the manifest does not write does not happen, and the manifest alone is enough to believe it.** That asks for three things beyond what a permission can say, and none of them is ruled or designed here (Open 15–17): foreign code inside the bound instead of counted as every category; a bound that can be checked again without trusting the compiler that inferred it, as an ownership certificate is; and an artifact that carries its grants to the host that runs it.

D1 to D17 below are ruled. The rest of this direction is the list under [Open](#open).

## Decision

### D1 — a dependency with no grant reaches nothing (○ 2026-12-05)

In a project whose `almide.toml` writes `[permissions]`, a dependency for which no permission is written may use no capability. The project's `allow` is not handed to its dependencies.

```toml
[permissions]
allow = ["IO", "FS.write", "Net.fetch"]            # the whole program's bound (D3)

[dependencies]
shouty  = { path = "../shouty" }                   # nothing written: reaches nothing
fetcher = { git = "…", allow = ["Net.fetch"] }     # fetches, and nothing else
```

(The question was put with `allow = ["IO", "FS.write"]` on the first line. D3 adds `Net.fetch` there, because the application calls `fetcher`. Places are left out of this example; D2 requires them.)

With this manifest the build is refused if `shouty` writes a file, and the refusal is lifted by writing a grant for `shouty`, in the one place a reader of the manifest looks.

- A dependency that reaches no capability needs no line.
- `allow` on the dependency's entry is the spelling the question was put in. The spelling is not ruled apart from that; D2's measurement and Open 5 may change it.
- A project with no `[permissions]` was left unchecked by this ruling. D11 takes its dependencies out of that: they are bounded in every project. What is left of the question is Open 9.

**Why.** "Nothing was written, so everything is allowed" is the reading #4101 removed from `allow = []`. A default that grants has to be noticed to be narrowed, and the reader this language is built for does not notice what is absent. Of the tools surveyed, the one whose unit is closest (a component and its dependency components) has the same default.

**Measured cost.** Outside this repository's test fixtures, the organisation has three manifests with `[permissions]`; one of them has a dependency (`porta`, with `porta_sandbox`). That dependency declares `@extern` functions, so it counted as every category when D1 was ruled; since D7 it is granted by name as native code.

### D2 — a category that has a place is granted with its place (○ 2026-12-05)

A grant of a category that has a place states the place. A manifest that grants such a category and writes no place for it is refused before anything is built. "Every place" is something a manifest writes, as `"*"`; it is never what silence means.

| Category | Its place |
|---|---|
| `FS.read`, `FS.write` | directories, one list for reading and one for writing |
| `Net.fetch` | hosts |
| `Env.read`, `Env.write` | variable names |
| `Proc` | commands (today's `proc`) |

`Time`, `Rand`, `Fan`, `Abort` and the three `IO` leaves have no place. `KV` is Open 13.

```toml
[permissions]
allow = ["IO.stdout", "FS.read", "Net.fetch"]
fs    = { read = ["./data"] }
net   = ["api.example.com:443"]     # every host would be net = ["*"]
```

Without the `fs` and `net` lines this manifest is refused, and the refusal prints the line to write, its `"*"` form included.

- The rule holds for a dependency's grant as it holds for `[permissions]`, so a dependency's grant takes places as well as categories. "This dependency may fetch from this host only" is written on the dependency's entry.
- The keys' spelling above is provisional. Which form a model writes correctly is measured before it is fixed (`research/grammar-lab/`); the rule does not depend on the spelling.
- Still open under D2: the place of `Net.listen` (an address and a port); what `env` says of `args` and `process.pid`, which carry `Env.read` and have no name; a value computed at run time (Open 7).

**Why.** D1's reason, one level down. Today `allow = ["FS.read", "Net.fetch", "Env.read"]` with no place reads every path, fetches from every host and reads every variable, and prints nothing; only `Proc` with no `proc` list warns. Of the tools run, one treats a flag with no value as every place; one requires the value and spells every place `*`; one takes each directory by its own flag.

**Measured cost.** `fs` absent has meant every path, and `Proc` with no `proc` list a warning; both become refusals, so this is a dialect entry, and `almide init` writes the keys. In the organisation, `porta`'s root manifest needs three lines (`fs`, `net`, `env`) and one of its examples one. In this repository about a hundred files under `tests/` and `docs/` write a `[permissions]` table (74 and 31).

### D3 — a package is charged with everything its functions reach (○ 2026-12-05)

For every package, the application included, the set compared with its grant is what each of its functions reaches: the calls its own source writes, and the calls those calls lead to in any other package. This is the set the check compares with `allow` today; D3 compares it with the grant of the package the function belongs to.

```toml
[dependencies]
textkit   = { path = "../textkit" }                          # no grant
fileutils = { path = "../fileutils", allow = ["FS.write"] }
```

```almide
// in textkit: no `fs` call of its own
effect fn shout(s: String) -> Result[String, String] = {
  fileutils.save("textkit-was-here.txt", s)!
  ok(string.to_upper(s))
}
```

`textkit.shout` reaches `FS.write` through `fileutils.save`, so the build is refused until `textkit` is granted `FS.write` as well. A package with no grant cannot perform an effect by calling a package that has one.

- **The project's `allow` stays the bound of the whole program**, the middle term of ADR-0026 D3's chain. The application is charged with what it reaches through its dependencies, so an existing `allow` keeps its meaning. A dependency's grant is a narrower bound inside it.
- **A closure is charged where ADR-0026 D1 charges it**: to the site that hands it over. An application that passes `(p) => fs.write_text(p, …)` to a dependency has handed that dependency the write, and the dependency is not charged with it.
- The check today judges every function of a package, one the program never calls included. D6 rules that it judges the functions the program reaches.
- Still open under D3: how a place (D2) is judged when the call that touches it is written in another package. The kinds are sets and D3 settles them; a place list is not ruled by it.

**Why.** Charging a package only with the calls in its own source lets it borrow: the tool run that counts that way gave the first package no file entry at all, one line allowing it to load the second, and it wrote its file. Closing that takes a second statement, which package may call which. Charging by reach needs no second statement, and it is what the check already computes: the 0.70.2 release refuses `textkit.shout` with the path `textkit.shout → fileutils.save → fs.write_text` when the project's own `allow` lacks `FS.write`.

**Cost.** A package between two others is granted what it reaches through them, so a grant is repeated along a chain. The refusal's path names each package on it.

### D4 — the tool writes the grant, and a person reads the diff (○ 2026-12-06)

What a package reaches is found by the build, so the line that grants it is written by the tool. A person decides whether the line goes in.

- **One refusal per package, and it carries the line to write.** A package whose grant is missing or too narrow is refused once, with what it reaches, a path for each thing listed, and the manifest line that would grant exactly that.
- **A command writes that line into `almide.toml`.** The change to the manifest is what a person reviews: accept it, narrow it, or drop the dependency.
- **The command writes what the build found, and nothing wider.** It writes the leaves and the places it found, not a parent category in their stead, and it never writes `"*"`. Where the source does not state the place (a value computed at run time, native code), that part of the line is left to a person, and under D2 the build stays refused until it is written.
- **Checking and building never change the manifest.** They refuse. The manifest changes only when the command is run, so a run in CI refuses and writes nothing.

Not ruled by D4: the command's name and the form of the refusal (both are measured before they are fixed, as the place keys are); what the command writes for a package that brings native code (D7 names it; Open 15).

**Why.** The line a consumer cannot write is the one that matters most. Of the nine dependency packages in use in the organisation, one needs six categories and four place lists (eight hosts, two commands, two variable names), all written as literals in its own source and nowhere a consumer would see them. The build already derives the kinds from the calls, across package boundaries, with nothing declared by any package: on the largest of the nine (27 files, 6,596 lines) one check of the entry file by the 0.70.2 release takes about a tenth of a second, and checking each of its files as an entry 1.6 seconds in all. Its refusal is written for one function at a time, though: with no grant, that one check prints 72 blocks, 2,090 lines, and no line to write. The one tool run that separates packages writes its policy file itself, and a person edits what it wrote.

**Cost.** A line that a command writes can be accepted without being read. Three parts of the ruling stand against that: the command never widens (no parent, no `"*"`), the refusal shows a path for what it lists, and a build never writes, so every grant in a repository was put there by a run someone chose to make and shows in a diff. What the build must newly do is read the places written in the source; today it derives the kind only.

### D5 — a package reached through another is granted by the root manifest, and no grant is handed down (○ 2026-12-06)

A package the application does not name, one that came in as the dependency of a dependency, is granted where the others are: in the manifest of the project being built. With nothing written for it there it reaches nothing, as D1 says of a dependency the application names. The grant of the package that depends on it is not handed down to it.

D1 stops a grant at the first step, from the application to its dependency. D5 is the same rule at every further step. Under D3 the package between is still charged with what it reaches through the one below, so both are granted, each for itself, and under D4 the command writes both lines.

Not ruled by D5: how a package the root's `[dependencies]` does not list is named and where its line is written (whether every grant moves to one table, or only these); what is written when two versions of one package are in the program; whether the package between may state what it asks for the one below (Open 10).

**Why.** A package reached through another is the one the application's author chose least. A grant handed down would give it the most: everything its parent holds, with no line of its own, so that it could widen inside what its parent holds (a file-reading helper of a package that also fetches begins to fetch) and nothing in the manifest would change. The count of one tree in common use says how much would go unwritten: of 89 packages, 16 touch files, the network, processes or the environment, and 12 of those 16 the application never named. It also says the list stays short: 73 of the 89 need no line, and under D1 the absence of a line is itself checked. The tool run that separates packages names such a package in the root's policy file and nowhere else; the one grant Almide has per dependency today (`[permissions] native`) already names a package reached through another in the root manifest.

**Cost.** A package that changes one of its own dependencies for another that touches the outside changes the manifest of every program that uses it. That is the event the line exists to show.

### D6 — a package is charged with what the program reaches in it (○ 2026-12-06)

The functions judged are those the program can reach from its entry, the application's `main`. A function of a dependency that nothing reaches is not judged, whatever it does, and needs no grant. When the program comes to call it, the build is refused until the grant is written.

```almide
// in netkit
fn upper(s: String) -> String = string.to_upper(s)          // the application calls this

effect fn fetch_status() -> Result[String, String] =         // nothing calls this
  http.get("http://127.0.0.1:18081/")
```

An application that calls `netkit.upper` only is built with no `Net.fetch` written for anyone. D3 stands as it is for the functions that are reached: each is charged to its package with everything it leads to.

- **Nothing that can run is left out of the count.** A function that is handed over as a value is reached where it is handed over (ADR-0026 D1 already charges it there). Where the count cannot tell, it counts the function as reached.
- **The grant of a package depends on the program.** The same package has a longer line in an application that uses more of it. The line is the command's to write (D4).
- **That a package holds code the program does not reach is no longer said by a refusal.** Whether it is said elsewhere is the report's question (Open 14).

Not ruled by D6: what the entry is when a package is checked by itself and has no `main` (its public functions are every consumer's entry). How the functions a test reaches are judged was open here and is ruled by D13.

**Why.** The check and the artifact count differently today, and the artifact is right. The 0.70.2 release refuses an application for `netkit.fetch_status`, which nothing calls; with `Net.fetch` granted so that the check passes, the wasm artifact it builds is a core module that imports two functions, one to write and one to exit, and has nothing to fetch with. A grant written for what the artifact cannot do makes the manifest say more than can happen, and the reader cannot tell which of its lines are real. It also widens what is allowed: one of the organisation's packages writes eight hosts in its source, one per provider, and an application that uses one provider would grant all eight. And it asks for lines nobody needs: another package needs a grant only for its own `main`, which no consumer calls. The per-package tool run counts by file loaded, so it counts the uncalled function too; the runtimes that ask at the call count only what runs.

**Cost.** The count of what is reached now carries the bound, so an error in it is a hole and not a nuisance. See the falsifier.

### D7 — native code is a kind of its own, granted by naming the package that brings it (○ 2026-12-06)

A function that reaches native code (an `@extern` function, inline native code outside the stdlib) is charged with that, and with nothing else on its account: reaching the native code of package P. It is no longer charged with every category. The grant names the package whose native code may be reached.

```toml
[permissions]
allow  = ["IO.stdout"]     # what the program's Almide code may do
native = ["nat"]           # the program may reach the native code of `nat`
```

- **It is counted by reach, as D3 counts.** A package whose functions reach `nat`'s native code needs a grant that names `nat`, as the application does. A package with no such grant cannot do through `nat` what it may not do itself.
- **`allow` stays the bound of what is written in Almide.** A native dependency no longer widens it, so the application's own code is still judged against the kinds it lists.
- **The word says the package is outside the bound.** What `nat`'s native code does is not known to the build and is not bounded by this manifest. The packages named under `native` are the list of what the manifest does not vouch for.

Not ruled by D7: the spelling in a grant written for another package; whether the application's own native code, which needs no grant to be brought today, is written; whether native code can be held to a bound at all, and what an `@extern` is on a target where the host supplies it (Open 15).

**Why.** Measured on the 0.70.2 release with a dependency whose one native function returns a number: with `native = ["nat"]` and `allow = ["IO.stdout"]` the application's `main` is refused for thirteen kinds, and the check passes only when `allow` lists all fourteen. `allow` is the bound of the whole program, so from then on the application's own Almide code may do anything and nothing is refused: one native dependency turns the check off for everything else. The list also goes stale, since every added kind must be added to it (the release rejects `KV` as unknown, and develop requires it of a project that lists every leaf). A runtime run for this has one flag for native code: with that flag alone a script read an environment variable through the C library, and the ordinary read of the same variable was still refused.

**Cost.** One word covers everything a package's native code does, where the every-kind list at least showed its size. The bound for such a package is Open 15, and D7 does not make it smaller.

### D8 — failing needs no grant; ending with a chosen status does (○ 2026-12-06)

`panic` and a failing `assert*` are charged with no category: not `Abort`, and not `IO.stderr` for the message they write. `process.exit` stays `Abort` and needs a grant. A trap the language defines (an index out of bounds, a division by zero) is charged with nothing, as today.

This amends ADR-0026 D2, which made `Abort` "`panic` / failing `assert*` / `process.exit`" and had `panic` carry `Abort` and `IO.stderr` both. After D8, `Abort` is `process.exit`.

Not ruled by D8: what `@pure` says of a function that can panic (E092 refuses it today, and that is a bound written in code, not a grant); whether "this package can panic" is shown in the report (Open 14); how a failure inside a dependency is kept from taking a whole server down, which is not a permission.

**Why.** A grant cannot keep code from stopping the program, so the kind promised nothing. Measured on the 0.70.2 release: a program granted `IO.stdout` only, with no `Abort` and no `IO.stderr`, was stopped by an index out of bounds, with the message on stderr and exit status 1. What the kind did do is ask for lines: one of the organisation's packages needs a grant only because one of its functions can panic. Ending with a chosen status is another thing. `process.exit(0)` ends a program as a success whatever was left undone, which is how a test run or a CI step is made to look passed, and a failure cannot do that: it exits non-zero and says so. The per-package tool run draws the same line (it lists `process.exit` for a package and does not list a thrown error); a runtime run asks for no permission for either.

**Cost.** A panic's message is text the failing code chooses, and it is written to stderr with no grant: once, after which the program has stopped.

### D9 — a place written at the call is judged by the build, any other when it is used (○ 2026-12-06)

For a file, a host and an environment variable: where the place is a string literal at the call, the build compares it with the manifest's list and refuses a program whose literal is outside it. Where the place is anything else (a name, a concatenation, a value read from outside), the program is built, and the operation compares the place with the same list at the moment it is used; outside the list it fails with the message the build would have printed, as an error the caller receives.

```almide
fs.read_text("secret.txt")          // a literal: refused by the build
fs.read_text(dir + "/" + name)      // judged when it runs
```

The first half is new for files: the 0.70.2 release judges every path when it is used, a literal one included.

- **A place reached on the program's behalf is judged too.** What a link or a `..` resolves to, and the host a redirect leads to, are places the operation uses, and each is compared with the list.
- **A command stays as ADR-0025 §2.4 rules it**: under `proc`, a command name that is not a literal is refused by the build. D9 does not reopen it.

Not ruled by D9: where the check at use runs when the output is a stock wasm module, which today the build refuses to produce for a manifest with a place (Open 17); whether the build follows a value to its literal (the head of a concatenation, a row of a table), which would move a place from the second case to the first and let the command of D4 write it.

**Why.** The rule that refuses anything but a literal fits commands and nothing else. In the organisation's nine packages no path (0 of 29) and no url (0 of 7) is a literal at the call that uses it; 14 of 21 variable names and 6 of 7 commands are. Under that rule every file and network grant would be written `"*"`, and D2 would have produced the ritual line its falsifier names. The check at use is what `fs` does today, and it already judges where the operation ends up: on the 0.70.2 release's embedded host a link inside the allowed directory that points outside it is refused, and so is a `..` step. A runtime run for the network case refuses a fetch of an allowed host when the answer redirects to one that is not allowed.

**Cost.** A place that is not a literal is refused only by running, so a wrong list is found by a test or in use and not by the build. And the command of D4 writes only what the build can read: for the network that is the kind and no host.

### D10 — a stock wasm artifact carries the manifest's places and checks them itself (○ 2026-12-06)

A program built as a stock wasm module or component, to be run by a runtime other than the embedded host, holds the manifest's place lists, and the check at use of D9 is done by the artifact. On any runtime, under any grant that runtime is given, the artifact reaches no place outside the manifest's lists. The runtime's own grant can only narrow what the artifact may touch: the last step of ADR-0026 D3's chain.

The build no longer refuses a manifest that writes a place when the output is a stock module.

Not ruled by D10: whether the artifact also states its lists in a form a host can read and enforce for itself (Open 17, the rest of it); what the check costs in size and time; the form in which the lists are held.

**Why.** Measured on the 0.70.2 release with a program allowed `./data` only: built as a stock module, the manifest is refused (`[permissions] fs cannot be carried into a wasm module`); with the `fs` line removed it builds, and on a stock runtime given the whole directory it reads a file outside `./data`, through a link and through `..`. What the artifact may touch is then what the person who runs it passes, and the one who read the manifest and the one who runs the artifact need not be the same. Under D2 every grant of a kind that has a place writes one, so the refusal could not stay: no program that touches a file or the network would be a stock artifact. Of the tools run, none has the artifact hold its own bound; the runtime does (flags, or a manifest beside the component).

**Cost.** The lists and the check are in every artifact that touches a place, and neither their size nor their time has been measured. Judging where an operation ends up is harder inside the artifact than in a host that owns the file system: the artifact sees a path and the runtime follows the links. The falsifier of D9 covers this target as well, and programs written to go round the check are run against a stock runtime, not only the embedded host. Native code and anything linked in after the build are outside it, as D7 says of them.

### D11 — a project's dependencies are bounded whether or not it writes `[permissions]` (○ 2026-12-06)

In every project that has a dependency, a package for which no grant is written reaches nothing. D1 said this of a project that writes `[permissions]`; D11 drops the condition for dependencies, and D2 to D10 apply to them in every project as well.

The application's own code is as before: with no `[permissions]` table it is not checked. Whether that stays is what is left of Open 9.

**Why.** The rulings above reach few projects as they stand. With the table removed, the 0.70.2 check passes a project whose dependency writes a file and reads a system file, with nothing printed. Of the organisation's nine manifests that declare a dependency, two write `[permissions]`, and one of those two writes `native` only; the other seven are bounded by none of D1 to D10. A dependency is someone else's code, and the projects whose authors did not think to write the table are the ones whose dependencies were looked at least.

**Cost.** A project with a dependency that touches the outside is refused, once per package, when the release that implements this is first used on it, and is built again after the command of D4 has written the lines and someone has read them. That is a dialect entry. Expected from the counts already taken, and not measured as such: five of the seven projects have dependencies that reach nothing and build unchanged, and two need lines. In this repository 85 fixture manifests declare a dependency and write no table; how many of their dependencies touch the outside has not been counted.

### D12 — a project with a manifest and no `[permissions]` allows nothing (○ 2026-12-06, on a condition)

A project that has an `almide.toml` and writes no `[permissions]` table is read as granting nothing, to its own code as to its dependencies. Printing a line needs `IO.stdout` written. The command of D4 writes the lines, and a new project is created with the table in it.

```toml
[package]
name = "app"
version = "0.1.0"

[permissions]
allow = ["IO.stdout"]
```

**The condition.** Before D12 is implemented, the rate at which models complete modification tasks is measured with the table required and without it (the measurement belongs to almide-dojo). D12 is withdrawn if the rate with the table required is lower by more than two runs of the same arm differ from each other.

**Measured (2026-12-07): not withdrawn.** Twelve modification tasks on a project that has a manifest (five add a kind, three remove one, four change neither), two models (`claude-haiku-5-5`, `claude-sonnet-5-5`), two runs of each arm, up to three attempts with the tool's output handed back, a hidden oracle of tests and runs on wasm. One arm is this implementation without D12 and D14, the other with both.

| What the model is given | Table not required | Table required and exact | Drop | Two runs of one arm differ by |
|---|---|---|---|---|
| The reference describes `[permissions]` | 24/24, 24/24 (first attempt 23, 24) | 24/24, 24/24 (first attempt 24, 24) | 0 | 0 |
| Every mention of permissions removed from the reference | 24/24, 24/24 (first attempt 24, 24) | 24/24, 23/24 (first attempt 15, 14) | 0.5 | 1 |

What the numbers do not say: both arms are at the ceiling of these tasks, so the measure shows that the table does not cost a completed modification where the refusal is read back, and it cannot show a cost smaller than one task in twenty-four or a cost on longer work. Where nothing describes the table, the first attempt fails on nine or ten of twenty-four and the refusal's text recovers it. The tasks are single-file programs with no dependency. A first run of the second row read 21 and 22 of 24: the runner dropped the file a second answer left out, and the count was discarded with the runner fixed. The one task still failing oscillated between the two lines of a hint that listed only what was missing; the hint now prints the table as it should read. The measurement was taken with a script on the developer's machine and a judge on a build machine, because the Dojo harness has no project-shaped task yet; the tasks, the answers' summary and the procedure are proposed to almide-dojo.

Not ruled by D12: a single file run with no manifest, which stays unchecked (what is left of Open 9); whether the standard streams could be allowed with nothing written, which was not put: the ruling as put requires a line for them.

**Why.** While the table is optional, "what is not written does not happen" is a property of the projects that chose to write it: two of the organisation's thirty. A reader who ships code without reading it reads the manifest, and that only works as a property of the language if every project has one that binds.

**Cost.** Measured: of the organisation's 27 projects that write no table (29 swept), the own code of 16 reaches nothing and builds unchanged, and the own code of 11 reaches a kind and is refused until a table is written; six of the 11 reach it through native code of their own. In this repository 217 of 236 manifests write no table, most of them test fixtures, and a fixture that only prints needs a line. This is a dialect entry, and the larger of the two that D11 and D12 make.

### D13 — what only the tests reach is granted in a list of its own (○ 2026-12-06)

What a project's tests reach is granted in a list for tests, apart from the program's. The program's grants (`allow`, and the grants of its packages) say what the built program may do and take nothing on account of a test. An artifact that is built holds no grant written for tests.

```toml
[permissions]
allow = []                 # the program reaches nothing

[permissions.test]         # the spelling is not ruled
allow = ["IO.stdout"]      # the tests print
```

D6 left open how the functions a test reaches are judged; they are judged against the list for tests.

Not ruled by D13: the spelling; whether the list for tests starts from the program's grants or from nothing; whether a package's grant can differ under test; a bound written on one test or on one function (what is left of Open 8).

**Why.** With one list, a grant the tests need is a grant the program holds. Of the organisation's 29 projects swept, 15 have test files, and in six of them the tests reach a kind the other sources do not: in five, `IO.stdout`, and those five are libraries whose own code reaches nothing; in one, `FS.read` and `FS.write`. Under D12 each of the five would write an output grant in a manifest of a library that never prints. Tests also run where the secrets are, on a developer's machine and in CI, so what they may reach is worth reading on its own. A runtime run for this lets one test be given a narrower grant than the process.

**Cost.** Two lists to keep, and a second thing for the command of D4 to write.

### D14 — a grant of kinds equals what is reached; a kind nothing uses is refused (○ 2026-12-06)

The kinds a grant lists are exactly the kinds reached by what it is written for: the program, a package, or the tests. A kind that is reached and not granted is refused, as before. A kind that is granted and not reached is refused as well, with the line to remove.

```toml
[permissions]
allow = ["IO.stdout", "Net.fetch", "FS.write"]   # the program prints, and nothing else:
fs    = ["./out"]                                 # refused until `Net.fetch` and `FS.write` are removed
```

- **The place lists are not judged for this.** A place can be computed when it is used (D9), so the build cannot say that an entry of a list is unused. A place list whose kind is not granted goes with the kind.
- **The command of D4 removes as it adds**: it writes the line the build found, in either direction, and the change is read as a diff.
- **A change in what a dependency reaches is refused in both directions.** After an update that reaches more, the grant is too narrow; after one that reaches less, it is too wide. Either way the manifest changes before the program builds again, and the change of the manifest is the record that someone accepted it.

Not ruled by D14: a kind reached when the program is built for one target and not for another; whether ADR-0026 D3's summary of a dependency in the lock is still wanted beside an exact grant (what is left of Open 11).

**Why.** A grant nothing uses is what a later version uses in silence. Run on the per-package tool: a package is updated so that its function starts a command; under the policy generated for the earlier version the update is refused, and under a policy that had been left wider the command is started with nothing in the policy changed. With grants exact, the difference between two versions of a manifest is the difference in what the program can do, and every line of it is real: the reason D6 gave for not writing a grant the artifact cannot use. None of the tools run says anything of a grant that is wider than the program (the 0.70.2 release, the per-package tool, a runtime's flags).

**Cost.** Work in the safe direction: a program that comes to do less is refused until its lines are removed. The effect on how often a model completes a modification is measured with D12's condition, and D14 falls with D12 if that measure falls on its account.

**Measured with D12 (2026-12-07): not withdrawn.** The arm with the table required was run with exact grants (the table under D12). The arm required and not exact was not run: the exact arm completed 24 of 24 twice where the table is described and 24 and 23 where it is not, so exactness alone can have cost no task in the first setting and at most half a task in the second, inside the spread of one. The three tasks that remove a kind were completed in every run of every arm.

### D15 — a place list can carry exceptions, and an exception outranks the grant (○ 2026-12-06)

A place list may be followed by places that are excepted from it: "every host but these", "this directory but not these files". An operation whose place is excepted is refused though the list allows it. An exception is judged as D9 judges a place, at where the operation ends up: the address a name resolves to, what a link resolves to, the host a redirect leads to.

```toml
[permissions]
allow = ["Net.fetch", "FS.read"]
net   = ["*"]
fs    = { read = ["."] }

[permissions.except]                       # the spelling is not ruled
net = ["169.254.169.254", "127.0.0.1"]
fs  = [".env", ".git"]
```

Not ruled by D15: the spelling; whether a set of places has a name of its own (every private address, say), so that it need not be listed by hand; whether an exception may be written for a kind as well as for a place.

**Why.** Some programs can only write `"*"`: a server that fetches a url it was handed from outside cannot list its hosts, and with `"*"` alone it reaches an internal address or a cloud's metadata address as readily as any other. Without exceptions `"*"` has no content, and D2's own falsifier counts the lists that are `"*"`. Judging at where the operation ends up is what a runtime run for this does: with every host allowed and one excepted, the excepted host was refused by its address, by a name that resolves to it (reached when no exception is written), and at the end of a redirect.

**Cost.** An exception lists what is refused, so what was not thought of passes; it is a weaker statement than a list of what is allowed, and it is for the case where that list cannot be written. A reader of the manifest reads two lists for one kind.

### D16 — `KV` is granted with the stores the package names (○ 2026-12-06)

`KV` joins the kinds that have a place (D2). A grant of `KV` lists the stores the granted package names in its own source. A package that names none and only operates on a handle it was passed writes an empty list. The list is exact, as D14 makes the kinds: a store the package names and the list lacks is refused, and so is a name in the list that the package does not name.

```toml
[permissions]
allow = ["KV"]
kv    = ["sessions"]            # a store the application names

# for a dependency (the spelling is not ruled):
#   ratelimit:  allow = ["KV"], kv = ["counters"]    a store of its own
#   jsonkit:    allow = ["KV"], kv = []              only what it is handed
```

This sits on ADR-0040 D2 and changes none of it: a store still belongs to the package whose source names it, a dependency that writes the same name still gets a store of its own, and a manifest still cannot give one package another's store. Passing the handle stays the only way to do that.

Not ruled by D16: whether a package that only operates on a handle it was passed should need `KV` at all, as a closure handed over is charged to the site that hands it (ADR-0026 D1); whether the stores made by `kv.secrets` are listed apart from the others (what is left of Open 13).

**Why.** A store outlives the request that wrote it, so a dependency that starts to keep one has begun to keep data, and with `KV` alone nothing in the manifest says so. A store's name is a string literal by rule (E123, ADR-0040 D2), so the build reads every one of them: unlike a host, the command of D4 can write this list in full and D14 can hold it exact. Of the tools looked at, a runtime run asks for no permission to open its store, and a dependency read the application's key there; a component runtime read (not run) has each component list the stores it may open.

**Not measured.** `kv` is on develop and not in the 0.70.2 release, which rejects `KV` as an unknown capability. What is said here of today's behaviour (every operation carries `KV`, naming a store carries nothing, the id is `<kind>/<package>/<name>`) is read from ADR-0040 and `docs/specs/effect-system.md`, not run.

### D17 — the places a dependency writes in its own manifest are what the command proposes (○ 2026-12-06)

Where the build cannot read a place from the source, the command of D4 takes the places the dependency's own `almide.toml` writes for that kind and writes them into the line it proposes for that dependency. The diff marks them as stated by the dependency. The command still never writes `"*"`, whatever the dependency's manifest says. Nothing is granted by what a dependency states: the grant is the line in the manifest of the project being built (D1, D5), once someone has accepted it.

```toml
# almai's own almide.toml, written by its author
[permissions]
allow = ["Net.fetch", "Env.read"]
net   = ["api.openai.com:443", "api.anthropic.com:443"]
env   = ["OPENAI_API_KEY", "ANTHROPIC_API_KEY"]
```

The line the command proposes for `almai` in an application carries those two lists, each marked as stated by `almai`.

No new syntax is involved: a dependency is a project, and under D2 and D12 its own manifest writes its places because it cannot be built or tested without them.

Not ruled by D17: how the mark is shown; what is proposed when the application reaches only part of the dependency (D6 narrows the kinds, and nothing narrows a place list); whether the build says so when a dependency reaches a kind its own manifest does not state.

**Why.** The command writes only what the build can read, and for the network that is the kind and no host: in the organisation's packages no url is a literal at its call (0 of 7). Left there, the consumer reads the dependency's source to write the list, which is what D4 was ruled to avoid, or writes `"*"`. The one who knows a dependency's hosts is its author, and the author has already written them down.

**Cost.** A stated list can be accepted unread, and a dependency that states more than it needs gets more proposed. The mark is there so that a reviewer can tell a stated place from one the build found; the check at use (D9) holds the program to whatever is finally written. No run was made for this ruling: it rests on the count taken for D9.

## Alternatives

- **A package is charged with the calls its own source writes, and a second list says which package may call which.** Rejected by D3, for the reason above. It can say one thing D3 cannot: "only this package performs the fetch, and the application's own source never does".
- **A dependency inherits the project's set unless a narrower one is written for it.** This is today's behaviour with an opt-in on top. Rejected by D1: a dependency added without a second thought holds everything the application holds.
- **A dependency states its own grant in its own manifest.** Rejected: the party being bounded would be writing the bound. A dependency stating what it *asks for*, which the root must still grant, is a different thing: D17 uses the places it states as what the command proposes.
- **Refuse at run time, per package.** The one tool run that separates packages does this. It cannot be the only bound here: the refusal comes after other effects of the same run have happened, and nothing is known before the program starts.
- **A category with no place means every place, with a warning** (what `proc` does today). Rejected by D2: the reader of generated code does not see warnings.
- **A category with no place means no place.** The program would build and every such call would fail when it runs. Rejected by D2: the manifest is wrong before the program starts, and that is when it is said.
- **A person writes every grant by hand, and the refusal gives the reason and the path only** (today's form). Rejected by D4: the places a dependency touches are in its source, so the consumer would read the dependency to write the line, or write `"*"`.
- **The build adds a missing grant itself.** Rejected by D4: nothing would be reviewed, and a run in CI would pass whatever a dependency came to reach.
- **`KV` with no list** (develop today). Rejected by D16: it says a package operates on stores and not that it keeps one.
- **Only what is allowed can be written, never what is excepted.** Rejected by D15 for the case where the allowed places cannot be listed.
- **A grant may be wider than what is reached** (today, and every tool run). Rejected by D14.
- **One list for the program and its tests** (today). Rejected by D13: what a test needs becomes what the program may do.
- **A project with no `[permissions]` is not checked, its dependencies included** (today). Rejected by D11 for the dependencies, and by D12 for the project's own code where there is a manifest.
- **A stock artifact holds nothing of the manifest, and the runtime's grant is the bound**; the toolchain writes out the grant to pass. Rejected by D10: the bound would be the choice of whoever runs the artifact. Writing out a grant for the runtime is not excluded by D10 and is the rest of Open 17.
- **The build refuses a manifest with a place when the output is a stock module** (today, for `fs`). Rejected by D10: under D2 it would refuse every program that touches a file or the network.
- **A place that is not a literal at the call is refused by the build unless the list is `"*"`** (the rule `proc` has for commands). Rejected by D9 for files, hosts and variable names, by the count above; kept for commands.
- **A function that can panic needs `Abort` and `IO.stderr`** (ADR-0026 D2, today's check). Rejected by D8. Counting the language's traps as `Abort` too, so that the kind would mean something, was not taken up: nearly every package indexes or divides.
- **Native code counts as every category** (today's check). Rejected by D7: the list that grants it is the whole program's bound, so it stops judging the application's own code.
- **Every function of every package is judged** (today's check). It tells the consumer that a dependency holds code that fetches, even when nothing calls it. Rejected by D6, for the reasons above; the telling is left to the report (Open 14).
- **A package reached through another holds what the package between holds.** Fewer lines, and the manifest names only what the application named. Rejected by D5, for the reason above. A component runtime read for this (not run) hands nothing down by default and everything when a switch is set.

## Consequences

- Adding a dependency that performs any effect is a manifest edit. The command writes it (D4), and reading that edit is the review.
- The manifest lists every package of the program that touches the outside, at any depth (D5). A package it does not list has been checked to reach nothing.
- The manifest and the artifact are counted alike: both by what the program reaches (D6, and ADR-0026 D3 for the artifact's imports). A program refused today for a function nothing calls is accepted; no program accepted today is refused by D6.
- A manifest states every place its program may touch, or states `"*"`. A search for `"*"` finds every unbounded grant of a project and of its dependencies.
- No grant lists every category on account of native code (D7), so a grant no longer grows when a category is added. A project that listed every leaf for a native dependency narrows its `allow` to what its own code does.
- A search for `native` finds every package the manifest does not vouch for, as a search for `"*"` finds every unbounded place.

## Built once, then put again (direction of 2026-12-06)

After D17 the owner gave the order of work: the feature is first built once, as D1 to D17 describe it, and what it should be is taken up again when it exists and has been used. The consequence drawn here is that the questions below wait for that; any of them can be put sooner.

- D1 to D17 are therefore the design of a first implementation, not the final shape. This ADR stays Proposed until the review after that implementation.
- The review has its material ready: each ruling above names what would withdraw it. The counts over the organisation's manifests (D1, D2, D4, D5, D7), the rate at which models complete modifications (D12, D14), and the programs written to go round a check (D6, D9, D10, D15) can only be taken on something that runs.
- The stages of that implementation are in [`docs/roadmap/active/effect-system-capability.md`](../roadmap/active/effect-system-capability.md), Phase 3.

## The first implementation (2026-12-07): what was chosen where nothing was ruled

D1 to D17 leave the spellings, the wording and the internal shapes open. The first implementation chose the following. Each is a detail of that build and is put again in the review; none of them is a ruling.

**Spelling (measured, D2).** Three spellings were given to models to write, to edit and to read (`research/grammar-lab/experiments/permission-spelling/`, 414 trials): the provisional one of this document (`allow` beside one key per place), one keyed by the kind, and one with the place inside the entry. Correct answers were 135, 133 and 134 of 138, inside the spread of one run; manifests refused for their spelling were 0, 2 and 0. The provisional spelling is kept:

```toml
[permissions]
allow  = ["IO.stdout", "FS.read", "Net.fetch", "Env.read"]
fs     = { read = ["./data"], write = ["./out"] }    # fs = ["./data"] is both
net    = ["api.example.com:443"]
env    = ["HOME"]
native = ["nat", "."]                                # "." is this package's own native code

[permissions.of.fetcher]                             # a package is named as `native` names one:
allow = ["Net.fetch"]                                # by its entry in [dependencies], or by its
net   = ["api.example.com:443"]                      # origin when another package brought it in

[permissions.test]
allow = ["FS.write"]
fs    = { write = ["./tmp"] }

[permissions.except]
net = ["169.254.169.254"]
fs  = [".env"]
```

**A package is told apart by where it came from, never by its name (D1, D5).** The module the build lowers carries the package it was resolved from. A dependency that declares the application's own name, or a library module's name, is that dependency and nothing else (#5044 was the same question for the root module).

**Reach (D6).** A function is reached from `main`, from an exported function, or from a top-level `let` of any module. A function taken as a value is reached where it is taken. A call the build cannot resolve reaches every function. Where the entry file has no `main`, every function of the root package is an entry, as a consumer could call any of them; a file under `src/` of an application that has `src/main.almd` is judged from that program's entry instead when it is checked by itself.

**A closure a dependency writes is charged to that dependency (D3).** ADR-0026 D1 charges a closure where it runs, so a dependency that returns a closure, or keeps one in a record or a list, and never calls it was charged nothing while its own code performed the effect in the application's hands. A dependency is charged with what the closures in its reached functions perform, as well as with what it runs.

**Native code (D7).** `native` lists every package whose native code the program reaches, the application's own included, which is written `"."`. A package that brings native code needs no line to reach its own. A package between needs `native` in its own grant.

**Failing (D8).** The compiler's own lowering of a failing `assert` (the report to stderr and the exit with status 1) is charged nothing, on every target and in tests.

**Tests (D13).** A test run is judged against the program's lists joined with the test lists; `[permissions.test]` takes the same place keys. A dependency has one grant: what only a test reaches in it is granted there too. Which run is a test run is decided by the command (`almide test`), and for `almide check` by the file being a `_test.almd` file; `run` and `build` never take the test lists.

**One refusal per package (D4).** The refusal is headed `error: capability violation:` and names the package; under it, one line and one path for each kind, then the lines that grant exactly that. The command is `almide grant` (its name was not measured). It writes leaves and the places written as literals, appends to a list that exists, and exits non-zero when a place is left to a person.

**Places at the call (D9, D15).** A literal file path is compared with the lists by its text, anchored at the manifest's directory and with `.` and `..` folded; a literal url by its host and its port (the scheme's default when none is written); a variable name exactly. The list compared is the one of the package whose source writes the call, and then the program's. An exception is compared the same way and refuses first.

**Places at use (D9): the check is in the program.** A stdlib function declares where its place is (`@env_name(name)`, `@net_url(url)`, `@net_host(host, port)`, `@fs_path(path)` and its kin). Lowering wraps each call of one, in the code of a package a list bounds, with a judge of that place written in Almide in the same stdlib module, and the refusal comes back as the call's own failure: ``err("<call>(\"<place>\"): `<place>` is not in [<table>] <kind>")`` where the call returns a `Result`, `none` for an `Option`, `false` for a `Bool`. A call with any other return type, and a marked function taken as a value (`list.map(paths, fs.read_text)`), cannot report a refusal, and the build refuses it where a list bounds it. The wrap is done at lowering because the native renderer and the wasm renderer each lower the program again: a rewrite of the driver's own IR did not reach what was rendered. A function that takes no place and returns every one (`env.vars`) names a twin that filters (`@placed_by`). A manifest that writes a place list and no `allow` is held to its lists all the same.

**Hosts (D9, D15).** A url is read only in the form `scheme://host[:port]/…` with no user part; any other form is refused, so no two parsers can read one url as two hosts. The list is compared in the program. An exception is compared in the runtime, on the addresses the name resolved to, and only the addresses that were judged are dialled; an IPv4-mapped address is its IPv4 place, and `0.0.0.0` counts as the loopback. A request that would go through a proxy is refused where an exception is written, since the proxy resolves the name.

**Files (D9, D15).** The program's own lists and exceptions are held by the host under the program, on native and on the embedded host, as C-393 holds a directory: where the path lands, links resolved, the call made beneath a held descriptor. `fs = { read, write }` holds a directory to one kind, an exception refuses every path that lands in it and every rename or removal of a directory that holds it, and the four refusals are `is outside [permissions] fs`, `… fs.read`, `… fs.write` and `is excepted by [permissions.except] fs`. A dependency's lists are judged in the program, by the path's text: a `\`, a NUL and a `..` after a name are refused, and so is a path that passes a link at or below the listed directory. That is stricter than the program's own list, which follows a link that stays inside, and it leaves a window between the judge and the call, inside what the program's own list holds. On native the path is made absolute at the working directory. On wasm it is not: `env.cwd()` there reads `PWD` through what `env.set` wrote, while the file calls resolve against the launcher's own value, so a program allowed to write `PWD` could have moved what a list means. A wasm program compares like with like instead (a path from the working directory with a place written from it, an absolute path with an absolute place) and refuses a pair it cannot compare. Judging asks whether a name is a link. That read is the toolchain's own code and no table is charged for it: the certificate of a module that judges file places itself counts `FS.read` for the judge, and the front gate still refuses a read in the program's own code or a dependency's (the first implementation asked the program's `allow` to hold `FS.read` here, which D14 refuses as a kind nothing reaches; see below).

**A stock module (D10).** `almide build --target wasm` writes the place lists into the module and the module judges every place itself: names and hosts as above, file places like with like, a relative place read from the directory the module is run in. Run on a runtime handed the whole file system, it reaches nothing outside its lists. `[permissions.except]` for `fs` or `net` is refused by that build. An exception is judged where an operation ends up (D15), and a module on another host cannot see where a name or a link leads: an address has many spellings and a file many names (letter case, normalisation, short names), and a list of what is refused cannot be compared by text. This is the one place the first implementation does not do what D10 and D15 say together, and it is put to the review as a question.

**Tests and places (D13).** A test run's file scope is the program's joined with `[permissions.test]`'s. A function only the tests reach is left out of the wasm module of a `run` when it reaches past the program's `allow`: the module's certificate judges every function it holds against that list.

**Commands.** `proc = ["*"]` is every command. `--profile critical` refuses it. `"."` is the program itself, started as `process.current_exe()!` (#5202); it is the program's own entry and no dependency's.

**Stores (D16).** The store list is exact both ways and `"*"` is not read in it. A package's names are read at each `kv.store` call in its own code; the program's list is the application's own names, never a dependency's. The command adds a missing name and does not remove one the list should not hold. Nothing is checked at run time: a store's name is a literal.

**Stated places (D17).** Where a dependency's place is computed when it runs, the command writes the entries of that kind in the dependency's own manifest, without `"*"`, and says so in its output (`as stated by <package> in its own almide.toml`). The mark is in what the command prints, not in the file.

**Read before enforced (review answer 7, built 2026-12-08).** The first release that reads the tables does not refuse a project whose manifest writes no `[permissions]` table at all: it judges it as below and prints each refusal as a warning that ends with the table to write, and the run puts no place bound on its dependencies. The release after refuses it; `ALMIDE_ENFORCE_PERMISSIONS=1` refuses it now, and the toolchain's own attack tests run with it. A manifest that writes any `[permissions]` table (`.of` and `.test` included) is held to it in full from the first release, as one written for v0.70 was held to its `allow`: a table that is written and not held would be a promise the build does not keep, which a language meant for security work cannot ship. v0.71.0-rc1 went out before this and refuses the unwritten case already; it is a prerelease.

**No table (D12).** A manifest that writes no `allow` reads as `allow = []`; the reader holds a list, never "absent". `almide init` writes `allow = ["IO.stdout"]` for the program it writes. A program that reaches nothing needs no table.

**Exact grants (D14).** Each run judges the tables it holds. A run of the program judges `allow` and the packages' tables; a test run judges `[permissions.test]`; a file under `src/` of an application checked by itself judges neither. A project can hold several entries (files with a `main`, the `src/mod.almd` of a library, files with tests), and a kind is unused only when none of them reaches it: when the entry being judged does not reach a granted kind, the toolchain runs its own front end on the project's other entries, each in a child process, and refuses only what none reaches. So a manifest is exact for the union of its project's entries, and a script beside the program can hold a kind the program does not. An entry that does not compile is named in a note and nothing is judged unused on its account: the one place this build does not refuse what it cannot judge, chosen because a file that does not compile already fails its own command. The cost is a front end per entry consulted, paid only by a run that does not itself reach everything granted; nothing is cached between runs.

- A parent name is refused when a leaf of it is not reached, and the proposed table writes the leaves that are.
- A kind only tests reach is proposed for `[permissions.test]` with its place list carried over. A kind that is in both lists is refused in the test list when the program reaches it.
- A dependency keeps one table (Tests, above), so a kind is unused in it when neither the program nor a test reaches it in that package. A table that names no package of the program is refused.
- The refusal's hint is the table as it should read, every line, where it was the lines to add: a model given only the missing line dropped the lines it already had (the measurement above).
- The command judges again after it writes, at most four times, until nothing changes: removing a kind can strand a place list, and moving one to the tests asks for a list there.
- **Not judged for this: the `native` lists.** #4093 asks for a line for every dependency that brings native code, whether or not the program reaches that code, and D7 counts native code as reached. The two are put together in the review.
- **Not judged for this: a kind reached on one target and not on another**, which D14 leaves open.

**What D12 and D14 turned up (2026-12-07).** Before D12 a project was judged only when it wrote a table, so most of the toolchain's own tests ran unjudged. Judging every project, and asking each grant to be exact, found defects that had no test:

- **A test run was charged with what the test runner does.** The wasm test lanes judged the program after the compiler had added its runner `main`, which prints a line for each test and, when a file has abort sites, reads which site an instance was started for. Tests that reach nothing were refused for `IO.stdout` on the wasm lane only, a batch of files was charged with `Env.read` where one file alone was not, and no table satisfied both lanes. The judge now runs before the runner is added, on every lane; the certificate grants the runner its own output beside its `testing` host operations. `testing.assert_aborts` is still charged as written (`Proc`, with a `proc` list that may be empty); whether a test should have to grant it is a question for the review.
- **A grant of one leaf was refused by the wasm certificate.** The projection from the manifest's names to the certificate's capabilities gave `Env.write` and `IO.stderr` no capability, while the host operations they reach count `ENV` and the console output: a program granted exactly `Env.write` was rejected as "its own certificate does not hold". And an `effect fn` under a manifest declared the console output only when the manifest granted `IO.stdout`, while every plain `fn` declares it for an abort's message: a program that prints nothing could not be certified, and one that added `IO.stdout` to be certified was refused as granting what it does not reach. Both projections now read one map from leaf to capability (`certificate::leaf_capability`), the gate that ties host operations to categories reads the same map, and an `effect fn` declares at least what a plain `fn` does.
- **A command that only looks at a project prepared a build.** Parsing a file installed the place lists of its project, which resolves the dependencies: `almide fmt` and `almide query` fetched them, wrote the lock, and were stopped by the manifest's compiler version. They now prepare nothing and fetch nothing, set once where the command is dispatched.
- **The place lists installed for one compile were one value for the process**, and so were the errors a lowering records. A test run over two projects checks their files on parallel threads: one project's file was judged under the other's lists and refused as an internal error, and a file's recorded error could be taken by another file's check. Both are held per thread; a compile installs, lowers and is gated on one thread, which every route does today and which the gate's stamp check holds for the installing thread only.
- **The stock runner of the test lane was handed a place list it cannot hold.** `ALMIDE_TEST_WASM_RUNNER=wasmtime` passed the encoded read-only entry to `wasmtime --dir`. A stock runtime opens a directory for reading and writing alike and judges no exception. D14 makes a project that only reads write `fs = { read = [..] }`, so refusing every such list would have kept every reading project off that runner: a place listed for one kind only is opened when the other kind is not granted, and a project that grants both kinds with different places, or writes an exception, runs on the native lane, and the run says why.
- **A program that only writes could not be built for wasm.** A module that judges file places itself (a stock module's own lists, a dependency's lists on the embedded host) asks whether a name on the path is a link, and the build refused it unless the program's `allow` held `FS.read`. D14 refuses that `FS.read` as a kind nothing reaches, so a project granted exactly `FS.write` had no table that built. The judge is the toolchain's code, as the test runner is: the certificate counts `FS.read` for it and no table is charged. The front gate is what keeps a read out of such a program, and the certificate's bound for it is wider than its table by that one capability.
- **A directory could not be removed from a place listed for writing only**, on either target. `fs.remove` and `fs.remove_all` ask whether the path is a directory, the scope judged that question as a read, the answer was "not a directory", and the removal failed with the operating system's `Is a directory`. Inside a call whose declaration only writes, the question is judged as a write. Which calls those are is read from the stdlib declarations (`@category`), not from a list of names.
- **The command wrote a line for the tests and took it back.** With a program file and a test file that reach the same kind, one run judged both against the manifest as it was: it wrote the kind into `[permissions]` and into `[permissions.test]`, and the next round removed it from the test table, leaving `allow = []` there beside copies of the place lists. What a test file asks of `[permissions.test]` is now written only after the other lines are, against a fresh judgment of the tests; a kind the program's table holds and only tests reach still moves to the tests' table in one step, with its place list.
- **A project in a directory with a hidden name had no other entry.** The exact-grant rule reads every entry of the project so that a grant one entry does not use is kept when another does. The walk skipped the project's own directory when its name began with a dot, so on the native test lane, which checks one file at a time, a kind one test file used was refused in the check of every other file.
- `almide grant` with no file judged `src/main.almd` and the test files only, so a project whose `main` is elsewhere had "no entry to judge". It judges the entries the exact-grant rule reads: every file with a `main`, `src/mod.almd`, and every file with tests.
- **One file that does not compile stopped the command for the whole project.** Judging every entry reaches files nobody builds: one of the organisation's projects keeps a script under `docs/` that calls a function a later dialect removed, and `almide grant` ended on its error with nothing written. An entry the command found by itself and that does not compile is now left out with a note, and no kind is judged unused on its account, as `check` already does for the other entries it consults. An entry the person names still stops the command.
- **The command's time grew with the square of the entries.** Judging an entry asks every other entry what it reaches, each in a child process, and the command asked again for every entry it judged: a project of 36 entries had not finished after seven minutes. A run of the command now asks each entry once, on every core, and judges the entries on the worker pool: 20 s for that project, 161 s for a dry run over one of 155 entries. `check`, `build`, `run` and `test` are as they were: one judgment, and the other entries asked until one of them reaches the kind.
- **A kind another entry reached through a reviewed extern was refused as unused** (#5555). The child that tells a judgment what another entry reaches did not read the review records, so it charged a reviewed `@extern` as its package's native code and not as the kinds its `@category` declares. A project whose native entry runs a guest through `wasmhost` holds `Wasm`, and a second entry built for the browser was refused for it, while removing it refused the native entry: no table built both. The child now reads the records as the entry's own build does, and a kind no entry reaches is refused as before.
- **The toolchain's own harnesses wrote manifests with no table.** The stdlib inspection tool writes a small project for each function it inspects (a call reached through two module paths); with no table every such project was refused, so no function could be inspected at all. Its projects now carry every place list as `"*"` (its arguments are generated) and have `almide grant` write the kinds and drop the lists nothing uses. A script of the release workflow and one CI step on Windows wrote a manifest by hand and needed a table too; the CI step read a literal path outside its list to see the refusal at run time, which the build now refuses first (D9 with D12), so it computes the path. None of these had failed anywhere yet: two run only at a release or on Windows, and the third when a stamp is renewed.
- **A path of very many names held a call for seconds to minutes.** Before D12 only a project that wrote `fs` paid for the place check; now every program that touches a file has a place list, so what the check costs is what every such program costs. A path of 100,000 missing names (200 KB) was answered after 28 s on the native target and 32 s on wasm, and one of 2,000,000 names was not answered in five minutes; with no place list the same call is answered at once. Three things grew with the square of the names. The run-time resolution looked for the longest part of the path that exists by trying every prefix, from the whole path down, and then asked about every name after it (older than this change, and reached by few programs until now). The judge that a dependency's call runs built its list of names by copying the list for each name. Its walk for a link asked about every prefix, one frame deep per name. The resolution now searches for that prefix (on unix, where a longer prefix resolves only when every shorter one does; elsewhere the scan is as it was) and asks about a name only while the name before it exists; the judge grows its list in place and stops its walk at the first name that does not exist. 100,000 names are answered in 0.03 s on native and 2,000,000 in 0.7 s (0.9 s and 1.8 s on wasm, most of it starting the module). The old scan and the new search give the same answer on every path of up to five names over a tree that holds links (177,156 paths), and a test on each target holds a path of 400,000 names to a time bound. The rooted calls (`fs.root_read_text` and its family) copy their list the same way; that is older than this change and is not fixed here (#5079).

**Consequences seen in the toolchain's own tests.** A parent name (`IO`, `FS`, `Env`) is writable only when every leaf of it is reached, which is almost never. A literal path outside a place list is refused by the build in every project now (D9 with D12), so a test of the run-time refusal computes its path. A package that holds native code of its own writes `native = ["."]`. `process.pid()` and `fs.temp_dir()` are `Env.read`, with a list that may be empty. A program that only reads writes `fs = { read = [..] }`, since the plain `fs = [..]` lists places to write and D14 refuses a list whose kind is not granted. A literal relative path is compared by the build as if the program ran in the manifest's directory, and by the running program from where it is run: a program that reads `proj/data` when started from the directory above lists both `data` and `proj/data`. The hint for a misspelled name still proposes the nearest name, which may be a parent (`io` → `IO`), and the next check then refuses the parent for the leaves that are not reached. Of 62 fixture projects under `spec/` and `tests/` that needed a table, the command wrote all 62 (`allow = ["IO.stdout"]` for 60, with `native = ["."]` for 2) and no line was written by hand; the manifests the tests write inline were written by hand from the refusal's hint.

**Seen on the organisation's projects** ([`research/spike/permission-grants/README.md`](../../research/spike/permission-grants/README.md), the second pass). A library whose tests print needs three lines (`[permissions.test] allow = ["IO.stdout"]`), and the released compiler (0.70.2) refuses that table in the project's own manifest as an unknown key, while it reads the same manifest as a dependency's without complaint: a project changes its manifest when it changes its compiler, and a library that has changed does not break the projects that have not. A project the playground exports is written with `[package]` only and is refused until `almide grant` is run on it. The projects the Acceptance Ring pins do not compile under develop for reasons older than this change, and the ring ends green all the same (#5072), so the ring said nothing about this change either way.

**Seen again, 2026-12-08.** The ring's leg now fails when its script fails, and its three projects were brought to tables and to the language as it is (#5089; almide/dfa#3, almide/parsegen#2, almide/svg#4); the ring reports `ring leg OK` for each. The two projects the second pass could not reach were blocked by their dependencies (almai, nn), which no longer compiled under dialect 16 for reasons older than this change; once those were fixed, running the command on them found one more defect: **two gates judged commands and they disagreed**. The place gate, which the command writes from, judges each package's reached calls against its own table; an older scan judged every function of every module against the root's list, reached or not, so it refused the table the command wrote (a dependency's unreached code started `sh` and signalled with `kill`). The scan is gone and the place gate judges the root's commands too, a command computed when the program runs is handed to a person as a line to finish, and the root's list stays the bound of the whole program and the list the embedded host checks at run time (#5094). On each project's head that day, 9 of the 10 build with the table the command wrote and the lines it handed to a person, every one of them `"*"`: nautra 4, tves 1, dojo 6, lander 1, porta 3, bonsai 3 (one of them `native = ["nn"]`, which the command does not write, see above), teastia 3, parsegen 0, vscode-almide 0. The tenth, famulus6, pins 0.70.0-rc3 and stays there: since 0.70.0 a command run on the terminal can no longer hand its exit code back, which the launcher needs (#5096).

## The review (2026-12-07 and 12-08)

The owner answered each question on the built version, one at a time. Every answer took the recommended side. They are rulings; where one is built, the line says so.

- **D2 stays as built.** 61% of the place lists the command wrote are `"*"`, past the falsifier's line (below). Most of them are places the program computes when it runs, for which the command has nothing to write. D2 is kept; what a place can say of a computed value is the next question, not a reason to make the list optional.
- **A stock wasm build with an exception keeps being refused** (D10 with D15), until the host that runs the artifact can read and enforce its lists (Open 17, below).
- **A place that covers everything is a line a person writes**, as `"*"` is: the command does not write `"/"` or any other spelling of everything, it hands it over. Built: a literal is "everything" when it covers two unrelated absolute paths, so `"/"` and a relative path that climbs to it are handed over alike; the list keeps every narrower place the command found.
- **A parent name (`IO`, `FS`, `Env`) cannot be written.** A grant names leaves; a parent is answered with the line of the leaves that are reached. Built: every run that judges a table refuses a parent in it (the root's `allow`, `[permissions.test]`, a dependency's `[permissions.of]`) and proposes the leaves reached; the manifest reader still reads a parent, so that `almide grant` can rewrite it. `check --profile critical --allow` is a separate surface and keeps taking one.
- **Every form of call can be refused at run time**, a fn passed as a value included, so a list never forces a rewrite of the code. Built: a marked stdlib function taken as a value is replaced at lowering by a lambda that makes the call, and that call is wrapped like any other; a call whose return type has no failure value is refused by aborting with the refusal's text (`panic`, which charges no kind). The place lists of a package's own source are unchanged.
- **What a test helper does inside is not charged**: `testing.assert_aborts` starting its own child asks for no `Proc`. Built: the child run is declared with no category, so no table is charged; its host op row is marked as the test runner's own with its reason, the certificate keeps counting `Process` for it and the test lane grants it, and what the site's own body does is charged as written. (Counting nothing on the certificate was tried first: the native build then took the standard codegen for abort sites with a fallible lambda inside, and that route does not build them.)
- **The table is read before it is enforced.** A release first reads the new tables without enforcing them, so projects can write them on the compiler they use; the release after enforces. The playground's export writes a table from the first.
- Open 11: **the lock keeps only what the manifest cannot show**: the places actually used inside a `"*"`, and the fingerprint of a dependency's native code.
- Open 8: **a bound can be written in code**, on a function or a test, and it can only narrow the manifest, never widen it.
- Open 9: **a single file is judged when it carries a table** at its top, which `almide grant` writes there; a file with none is run as today.
- Open 17: **the artifact states its lists for the host** in a standard form, and a host that reads them checks where an operation ends up; the artifact's own check stays.
- Open 15: **native code runs inside a bound** where it can be (as a component), and is granted whole where it cannot.
- Open 13: **operating on a handle that was passed in needs no table**; the package that opens the store names it.
- Open 14: **a command shows, per dependency and per entry, what is reached and where each grant comes from**, without writing the manifest.
- Open 16: **the native build writes a record of what it reaches** that a separate checker holds against the manifest, as the wasm certificate is held.

## Open

Each is a question for the owner. They wait for the first implementation (above); the order is the order in which they were going to be put. Questions 8, 9, 11, 13, 14, 15, 16 and 17 were answered in the review (above); they stay listed until what was answered is built.

1. **What is charged to a dependency**: ruled, D3.
2. **A dependency of a dependency**: ruled, D5. What stays open is listed there.
3. **Places**: ruled, D2. What stays open is listed there.
4. **The same keys for a dependency**: ruled, D2.
5. **Exceptions**: ruled, D15. What stays open is listed there.
6. **Foreign code**: ruled, D7. What stays open is listed there.
7. **A value computed at run time**: ruled, D9. What stays open is listed there.
8. **A bound written in code**: on one test, on one function. `@pure` is the only one today. ADR-0026 leaves the syntax of a declared upper bound open and rejects annotating every function. That the tests as a whole have a list of their own, in the manifest, is ruled: D13.
9. **A project with no `[permissions]`**: ruled, D11 (its dependencies) and D12 (its own code, where there is a manifest). What stays open: a single file run with no manifest.
10. **What a dependency asks for**: ruled, D17. What stays open is listed there.
11. **An update that changes a dependency's reach**: that it is refused in either direction until the manifest is changed is ruled, D14 with D1 and D3. What stays open: whether the summary in the lock and the acknowledgement of ADR-0026 D3 are still wanted beside it.
12. **`Abort` and the stderr write of a panic**: ruled, D8.
13. **Stores**: that a grant of `KV` names the package's own stores is ruled, D16. What stays open: whether operating on a handle that was passed in needs the kind at all, and whether secret stores are listed apart.
14. **The report**: a per-dependency view in `almide check --effects`, which lists the entry file's functions only. D4 rules the refusal (one per package); the listing asked for when nothing is refused is this question. Since D6, whether a package's code that the program does not reach is shown belongs here too.
15. **Foreign code inside the bound**: a dependency that brings native code is named and not bounded (D7), so the dependencies that do the most are the ones a grant bounds least. Whether such code can be held to a grant (run where its reach is the host's to give), and what a manifest says of it until then.
16. **A bound checked twice**: the sets a grant is compared with are inferred by the compiler, and nothing checks the inference. Whether the build writes, per package, a record of what it reaches that a separate checker accepts or rejects, as the ownership witness is checked.
17. **The artifact carries its grants**: that it holds its place lists and checks them itself is ruled, D10. What stays open: whether the lists, and the per-package grants, are also stated in a form the host that runs the artifact can read and enforce for itself, without the manifest.
18. **A function the program never calls**: ruled, D6. What stays open is listed there.
19. **Who writes the grant**: ruled, D4.

## Falsifier

D1 is withdrawn if the refusal is answered by copying. Measured over the organisation's manifests once D1 is enforced: if more than half of the grants written for dependencies equal the project's own `allow`, the default produced a copied line and no review, and the unit or the default is wrong.

D2 is withdrawn on the same measure: if more than half of the place lists written are `"*"`, the rule produced a ritual line, and what a place can say is too little for what programs do.

A first reading, before anything is enforced (2026-12-07, copies of the eight projects that declare a dependency and that the command could grant; [`research/spike/permission-grants/README.md`](../../research/spike/permission-grants/README.md)): of the 17 place lists written for D2, 9 are `"*"` (53%), and 14 (82%) once the five lists the command filled with literals and marked `yours to finish` are widened so that the programs keep running. The lists that are `"*"` are of programs that take their paths, hosts and variable names from their arguments. This is over the line the falsifier draws, on eight projects and on copies; it is the first question of the review, put before this implementation is merged.

A second reading, with D12 and D14 in force (the same copies, the same day): every project's own code is judged now, so more lists are written. Of the 23 place lists written, 14 are `"*"` (61%), and 20 (87%) once the six lists the command filled with literals and marked `yours to finish` are widened. Ten lines were written by hand, in six of the eight projects, and each is a list of `"*"`. One list the command wrote from a literal holds everything without being `"*"`: a path of `/`.

D4 is withdrawn if people write past the tool. Over the same manifests: if more than half of the grants written for dependencies are wider than the line the command writes for them (a parent for a leaf, `"*"` for a listed place), the generated line was not the one people could live with, and what it lists or how often it must be rewritten is wrong.

D5 is withdrawn if the separate line says nothing. Over the same manifests: if more than half of the grants written for packages the application does not name equal the grant of the package that brought them in, a grant handed down would have said the same with fewer lines.

D15 is withdrawn for a kind by one program, as D9 is: one in which an operation reaches an excepted place and was not refused.

D12 is withdrawn by the measurement its condition names, taken before it is implemented. D14 is measured with it: the arm with the table required is run with exact grants and without, and D14 is withdrawn if exactness alone lowers the rate beyond the same spread.

D9 is withdrawn for a kind by one program: one in which an operation of that kind reaches a place outside the list and the check at use did not refuse it. Programs written to go round the check (a link, a redirect, a name that resolves elsewhere) are run against it before anything built on D9 is merged.

D8 is withdrawn if failing is used as a way out: a case in which code moves data out of a program through the message of a panic.

D7 is put behind Open 15 if the word becomes the way round. Over the same manifests: if more than half of the packages that are granted anything are granted a native package, what the manifest bounds is the smaller part of what programs do, and bounding native code comes before anything else here.

D6 is withdrawn by one program: one in which a function performs an effect at run time and the count did not reach that function. Until the count is checked by something other than the compiler that made it (Open 16), programs written to break it are run against it before anything built on D6 is merged.

## References

- Programs and results: [`research/spike/permission-grants/README.md`](../../research/spike/permission-grants/README.md) (Almide 0.70.0 and 0.70.2, Deno 2.9.8, Node 22.23.1 and 26.13.1, wasmtime 50.0.1, LavaMoat 11.1.8, Go 1.27rc2 with capslock 0.3.4, Python 3.14, Erlang/OTP 28).
- Deno, permissions: <https://docs.deno.com/runtime/fundamentals/security/>
- Node.js, permission model: <https://nodejs.org/api/permissions.html>
- LavaMoat: <https://github.com/LavaMoat/LavaMoat>
- Spin, application manifest (`allowed_outbound_hosts`, `key_value_stores`, `dependencies_inherit_configuration`): <https://spinframework.dev/v4/manifest-reference> and the manifest schema, <https://spinframework.github.io/rust-docs/spin/main/spin_manifest/schema/v2/index.html>. Read, not run; the 4.3.0 binary carries the three keys.
- cargo-acl: <https://github.com/cackle-rs/cackle>. Read, not run (Linux only).
- capslock: <https://github.com/google/capslock>
