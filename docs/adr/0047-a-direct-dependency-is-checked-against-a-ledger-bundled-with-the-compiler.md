# ADR-0047: A direct dependency is checked against a ledger bundled with the compiler

- **Status**: Accepted, 2026-12-12. Implemented in #5278. The owner ruled decisions C and H of the charter on 2026-12-12, and D4 and D5 as proposed (○ ○) the same day.
- **Date**: 2026-12-12
- **Scope**: the first fetch of a direct git dependency, and what the build says about the direct dependencies nothing checked. Also rows 4 and 12 of the charter, which close in the same work. Not in scope: an online ledger (decisions D, N), version numbers against interface diffs (row 7), withdrawals (row 8).
- **Related**: ADR-0035 (D4, the lock's `sum`; "What stays trusted", the host on the first fetch); ADR-0045 (the chain: a package required through another one is checked against the requiring package's lock); the [dependency trust charter](../roadmap/active/dependencies-checked-not-trusted.md), rows 4, 5 and 12, decisions C and H; `src/trust.rs` (`[trust] owners`, #4093).

## Context

ADR-0045 checks every package that another package requires: the requiring package's own lock knows the hash. One fetch is still believed as the host answers it: the first fetch of a **direct** dependency. The root has no earlier lock, and nobody upstream of it wrote anything down.

Decision C of the charter answers it with a ledger of `(source, tag, tree hash)` bundled with the compiler. The compiler itself is checked against a public signature log, so a ledger inside it needs no new key and no new service. Decision H says what happens outside the ledger: it passes only for what the root wrote, the build says how many, and `--profile critical` refuses it.

Measured on 2026-12-12, over the 22 packages of the embedded name table (`src/almide_packages.txt`):

| | tags |
|---|---|
| tags on the 22 repositories | 43 |
| locked by almide 0.71.1 in an empty cache | 25 |
| refused by the package format (17 tags of `porta`, v0.3.0 to v0.6.11, hold a file over 16 MiB; `vscode-almide` v0.3.0 names its package with a hyphen) | 18 |

13 of the 22 packages had no tag at all, so they were required by branch (this ADR first said 15; that was a miscount). A ledger of tags covered only part of the packages people used. That is the reason for D4.

On 2026-12-13, 12 of the 13 were tagged at their `main` (`v0.1.0`, or `v0.2.0` for `almide-bindgen`, `almide-wasm-bindgen` and `almide-lander`, as their manifests say), and the ledger grew to 37 rows. The 13th, `almide-dojo`, is an application, not a library, and holds a file name the package format refuses, so it cannot be fetched as a package.

## Decision

### D1. The ledger is a file in the compiler

`src/almide_ledger.txt` holds one line per tag: the repository under `github.com/almide`, the tag, and the `h1:` tree hash of the package at the repository root. The compiler reads it with a typed reader: the repository by the source grammar, the tag by the ref grammar, the hash by `TreeSum::parse`. A line that does not read fails the compiler's own tests, never a user's build.

`scripts/gen-almide-ledger.sh` writes it: for every repository of the name table and every tag, it locks the tag in an empty cache with the almide it is given and copies the `sum` of the lock. A tag the package format refuses is left out, so the ledger never vouches for content the compiler would not take. It runs at release time, next to `scripts/gen-almide-packages.sh`. A row is never edited by hand.

The commit is not in the ledger. The tree hash is what is checked, and the commit number is SHA-1 (decision K).

### D2. A tag the ledger records has one content

Every resolution compares the content a tag resolves to with the ledger, the same way ADR-0045 D2 compares it with every lock in the walk. The ledger is one more lock, the one that ships with the compiler. A difference is refused, naming the source, the tag, both hashes, and the almide version whose ledger it is. Nothing is written to `almide.lock`.

This covers the first fetch of a direct dependency, a root lock that recorded the other content earlier, and a published lock that did. There is no setting that picks one side.

### D3. "Outside the ledger" is a direct dependency the ledger does not record

A direct git dependency is outside the ledger when the ledger has no row for its `(source, tag)` at the repository root: a branch, a tag newer than the compiler's ledger, a subdirectory package, and every source outside `github.com/almide`.

A package required through another one is not counted. ADR-0045 checks it against the requiring package's lock, starting from the direct dependency, and marks it `unchecked` when it cannot. A `path =` dependency is not counted: nothing is fetched.

### D4. What passes outside the ledger

A direct dependency outside the ledger passes when the root's `[trust] owners` covers its owner, `github.com/almide` included by default, as today. The source of a dependency from any other owner is refused before any network access, as today (`trust.source-owner`).

The alternative, dropped, was to stop trusting `github.com/almide` by default outside the ledger, so that the root writes it in `[trust] owners` to use a branch or a newer tag of an almide package. That would have stopped most projects on their next build: 13 of the 22 packages had no tag.

### D5. The build says the number

The command that writes a lock entry for a direct dependency outside the ledger says so once, with the number of direct dependencies outside the ledger and their names:

```
note: 2 direct dependencies are outside the ledger bundled with almide 0.72.0, so their first fetch was taken as the host served it: `bonsai` (https://github.com/almide/bonsai-almide main), `foo` (https://github.com/me/foo v1.0.0)
```

A later build that writes nothing says nothing, as an `unchecked` mark is said once (ADR-0045 D4). `almide deps` lists them at any time. `--profile critical` refuses them, as it refuses an `unchecked` entry.

The alternative, dropped, was to print the line on every build. A line that repeats on every build is skipped by its readers, people and models alike.

### D6. A changed cache entry is never used (row 4)

A cache entry is hashed again on every use (#5102). One whose files no longer hash to its sum is not used: in cache-only mode the command fails, otherwise the entry is removed and fetched again, with a warning naming the dependency. This already holds for a package required through another one; it gets the gate it lacked.

### D7. The readers of fetched bytes are fuzzed in CI (row 12)

The functions that read bytes another party wrote, the lock reader (the root's and a dependency's), the ledger reader, the pkt-line reader and the pack reader, run on generated and mutated input in the CI test suite. The gate asserts two things: no input panics, and nothing a reader accepts exceeds the budgets it enforces (object size, inflated total, object count, delta chain, packet length). The second half is what makes a removed limit fail the gate, not only a crash.

## Gates and negative controls

| Part | Gate | Negative control |
|---|---|---|
| D2 | the local git host answers for `github.com/almide/sha1` at a tag the ledger records, with other content; an empty cache, no root lock: refused, nothing locked | skipping the ledger comparison lets it through |
| D2 | a root lock that recorded the other content for that tag is refused the same way | — |
| D4, D5 | a direct dependency outside the ledger: the lock-writing command names it with the count, the next one says nothing, `almide deps` lists it, `--profile critical` refuses it; one from an owner the root does not trust is refused before any fetch | dropping the critical check lets it through |
| D6 | root → A → B: one file of B's cache entry is changed; the next command does not use it, and in cache-only mode fails naming B | skipping the re-hash uses the changed file |
| D7 | generated and mutated input to every reader above | raising one budget fails the gate |

On probe #5284 (the four patches applied on top of #5278), exactly the tests they name failed, with `a_package_no_published_lock_records_is_let_through_and_marked` (the critical half) and the check that every control applies; the same tests passed on #5278.

The negative controls are patches in `proofs/ledger-controls/`, each naming the test it turns red; `tests/ledger_test.rs` keeps every one applicable to the tree. They are not rows of `proofs/decision-sites.toml`: like ADR-0045's checks, these sites emit no diagnostic code the decision-site detector finds.

The fuzz gate found one defect before it landed: a pack whose object header points past the end of the pack made the reader index out of bounds and panic, where it now refuses the pack as truncated.

## What this does not cover

- A tag published after the compiler was released, until the next release carries its row. It is outside the ledger and counted (D3, D5).
- An author who published bad content under a tag the ledger records. The ledger says "the content that was there when the ledger was made", not "good content".
- The ledger itself is as old as the compiler. Saying so on a fetch is decision M, not this ADR.

## Considered and dropped

**The ledger as an `almide.lock`.** A lock has one entry per package name, and the ledger has many tags of one package (`porta` has 7 in it). The line format keeps one row per tag and the same typed fields.

**Asking the host for the ledger.** That is the online ledger of decision D, deferred until there are ten outside packages. A ledger the compiler carries needs no network access and no key.
