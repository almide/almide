# ADR-0045: A first fetch is checked against the lock of the package that requires it

- **Status**: Accepted, 2026-12-11. Implemented in #5233, except the ledger half of D4 and D6, which waits for the ledger. The owner ruled the direction (the hash comes from the lock a dependency publishes, never from `almide.toml`) and D2–D6; D1 is that direction written out.
- **Date**: 2026-12-11
- **Scope**: how a package required through another one is resolved and checked when the root's `almide.lock` does not name it yet. Not in scope: the first fetch of a direct dependency (decision C of the charter, the ledger), what enters the ledger (decision E).
- **Related**: ADR-0035 (D4, the lock's `sum`; "What stays trusted", the host on the first fetch); the [dependency trust charter](../roadmap/active/dependencies-checked-not-trusted.md), rows 4 and 5, decision B; #5102 (the lock names every walked package); #5205 (`almide update` advances a branch required through another package).

## Context

The root's lock holds the commit and the tree hash of every package the walk reached, and each use is checked against it. The entry is written from the first fetch, and the first fetch believes the host.

For a package `B` required by `A`, somebody knew the right hash earlier: whoever locked `A`. `A` publishes its own `almide.lock` in its tree, and since #5102 a lock names every package its walk reached. Version selection takes the maximum of the requested versions, so a selected version is always written in some package's manifest, and that package's lock has its entry. The compiler does not read it today.

Measured on 2026-12-11, over the 22 packages of the embedded table:

| | packages |
|---|---|
| no git dependency, so nothing to chain | 17 |
| git dependencies and a published lock, every entry with a `sum` | 5 |
| git dependencies and no published lock | 0 |

Of the five, two require a tag (`bonsai`, `parsegen`) and three a branch (`almide_editors`, `dojo`, `lander`). A rule that covers tags only would leave the majority unchained.

### What other tools do when the requiring package gives no hash

| Tool | Uses a record published by the requiring package | When there is none |
|---|---|---|
| Nix 2.34.7 (run) | yes: with the branch moved on, the root took the commit in the dependency's `flake.lock` | takes the branch head and writes it to the root's lock; does not say it was unchecked |
| Zig 0.17.1 (run, on the root's own manifest) | the hash is in the manifest | stops: `dependency is missing hash field`, and prints the value to write |
| Cargo 1.98.1 (run) | no: took the branch head although the dependency published a `Cargo.lock` | passes, says nothing |
| npm (read) | a `package-lock.json` "will be ignored if found in any place other than the root project"; a published `npm-shrinkwrap.json` exists, and our runs did not show it taking effect | — |
| Go 1.27rc2 (run, 2026-12-07) | no: checks the public checksum database instead | a module exempted from the database passes, and nothing records that it did |
| Bazel (read) | the hash is in the rule | may be omitted; the reference calls it "a security risk" |

Zig can stop because the person it stops can write the hash. Here the missing record belongs to another package's author. Go shows the other failure: an exemption nobody can see afterwards.

## Decision

### D1. The lock of the requiring package answers for what it requires

When the root's lock has no entry for a request `(git, ref, subdir)`, the entry for the same triple in the requiring package's own `almide.lock` gives the `sum` the content has to have. Content with another hash is refused before the root's lock is written.

The commit in that entry is not fetched on the publisher's word alone. GitHub and other hosts keep a repository and its forks in one object store and serve a fork's commit under the repository's URL. A package could name such a commit in its lock, and its own code would enter under another package's name, with that package's grants. So a tag is still resolved by the host and then compared (D2), and a branch commit is used only when it is in the branch's own history (D3).

`almide.toml` does not change, in the root or in a package.

The requiring package's lock is inside its hashed tree, so its content is held by the package's own `sum`. From a checked direct dependency on, every link is checked.

A dependency's lock is only looked up for a request that a manifest in the walk makes. An entry in it never causes a fetch, and it grants no trust: `[trust] owners` is still read from the root alone.

### D2. For a tag, every lock in the walk has to agree

One tag at one source has one content. When two locks in the walk, the root's included, name different sums for the same tag, the build is refused, naming both packages and both values. Two commits with one tree are one content and pass.

This is checked on every resolution, not only on a first fetch. The locks are already on disk, so it costs no network access, and it finds a tag that was moved before the root locked it.

There is no setting that picks one side. An author who re-creates a tag in good faith stops the projects that see both contents, until one of the requiring packages publishes a version with the other lock. A switch would let a substitution through the same way.

### D3. For a branch, the published entry is the starting point, not a constraint

A branch moves by design. On a first fetch the requiring package's entry gives the commit, the one its author built with, when that commit is in the history of the branch on the host. The history is read as commits only and re-hashed. When it is not there, or the host cannot send a history without files, the remote head is taken and D4 applies. After that the root's entry stands, and `almide update` advances it to the remote head as it does today.

When the packages that require one branch publish different commits, none is preferred over another: the branch is resolved to its remote head and marked under D4. A package that requires the branch and publishes no commit for it (no lock, no entry, no `sum`) counts as one that disagrees. It asked for the branch, and the record of another package must not take it back to an older commit, one with a fault since repaired for instance.

Once `almide update` has moved such a branch past what the requiring packages publish, no lock answers for its content, and it is marked under D4.

This changes one behaviour: today the first lock of such a branch takes the remote head.

### D4. What the chain cannot check is let through, and the lock says so

The chain cannot check a package when the requiring package publishes no lock, its lock has no entry for the request, the entry has no `sum`, or no requiring package's lock has the content in use (D3). Then:

1. The build is not stopped. The package is fetched as today.
2. Its entry in the root's lock carries a mark, `unchecked = true`, and the command that writes the entry names the package and the one that requires it. `almide deps` shows the mark at any later time.
3. `--profile critical` refuses a marked entry.
4. The ledger does not accept a package whose lock is missing or incomplete (decision E). That is where the person who can repair it is stopped.

The mark is a function of the locked trees: whether the requiring package's lock answers for the request is fixed by that package's own commit. It is recomputed on every resolution, `--locked` compares it like any other field, and it goes away when the requiring package moves to a version whose lock has the entry. Editing the mark out by hand is a lock that does not match.

A package the root, or a local `path =` package of the root, requires is not marked: the root's own lock is its record.

The mark covers packages required through another one. The first fetch of a direct dependency has nothing to be checked against until the ledger exists; how that is recorded is decided with the ledger.

### D5. A lock that does not read is refused, not treated as absent

A dependency's lock goes through the same typed reader as the root's (ADR-0035 D4). A malformed entry is an error naming the package. Treating it as absent would let a damaged lock switch the check off.

### D6. A published package keeps its lock complete

A package with git dependencies commits `almide.lock`, with an entry and a `sum` for every request it walks. Its CI holds this with `--locked`. The ledger's entry check repeats it.

## Gates and negative controls

| Part | Gate | Negative control |
|---|---|---|
| D1 | root → A → B on the local git host, an empty cache, no root lock; the host serves another tree for B's tag | the tree today accepts it |
| D1, D3 | A's lock names, for B's `main`, a commit of another branch of B: the first lock takes B's head and marks it | skipping the history check takes the foreign commit |
| D2 | two packages whose locks give one tag two commits are refused, both named; the same with the root's lock as one side | removing the comparison lets the build through |
| D3 | two packages require one branch, one publishing an older commit and one publishing none, in either order: the first lock takes the head | reading only the packages that publish a commit takes the older one |
| D3 | A's branch entry is one commit behind the head: the first lock takes A's commit, `almide update` takes the head | — |
| D4 | A with no lock, with a missing entry, and with a sum-less entry: each resolves, is named in the output, is marked in the lock and shown by `almide deps` | deleting the mark by hand fails `--locked` |
| D4 | `--profile critical` refuses a marked entry and passes once the requiring package publishes one | dropping the check lets it through |
| D5 | A's lock with a non-hash commit is refused, naming A | treating it as absent turns the test red |

## What this does not cover

- The first fetch of a **direct** dependency. There is no earlier lock to read; that is the ledger's job.
- An author who locked bad content. The chain says "the same content the author built with", not "good content".

## Considered and dropped

**The hash on the dependency line of `almide.toml`.** People and models edit that line. Changing only the version would leave a stale hash and stop the build, and for a direct dependency it would repeat what the root's lock already holds.
