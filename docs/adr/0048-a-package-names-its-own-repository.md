# ADR-0048: A package names its own repository, and no check is particular to one host

- **Status**: Accepted, 2026-12-13; revised 2026-12-14, before any release carried the first text. The first text also locked a GitHub source with GitHub's repository number and kept #5322's question to GitHub's web page. On 2026-12-14 the owner withdrew both: a check that one host can answer and others cannot makes that host a condition on where a package may live, and so does a list of hosts with a check each. What stays works the same on every host.
- **Date**: 2026-12-13, revised 2026-12-14
- **Scope**: what a dependency's own `[package] repository` is compared with, and what the compiler asks a host beyond the git protocol (nothing). Not in scope: the public log of contents that D3 names, which a later ADR decides.
- **Related**: #5319 (a moved repository was read under its old URL); #5322 (its first fix, removed by this revision); ADR-0035 (the lock's `sum`); ADR-0045 (a package is checked against the lock of the package that requires it); ADR-0047 (the bundled ledger and `[trust] owners`).

## Context

A dependency is trusted by the owner its URL names: `github.com/almide` by default, and the owners the root grants in `[trust] owners`. #5319 showed that the URL does not say who holds the repository. GitHub serves git requests for a transferred or renamed repository at its old URL, with the content of the new place, and only the web page answers with a redirect. `almide/almai` had moved to `almide-ai/almai`, and the compiler read it as an `almide` package.

Two further cases are open after a move:

1. **A name taken again.** GitHub's documentation for [transfers](https://docs.github.com/en/repositories/creating-and-managing-repositories/transferring-a-repository) and [renames](https://docs.github.com/en/repositories/creating-and-managing-repositories/renaming-a-repository) says that a repository created at the old place ends the redirect. From then on the old URL serves whoever created it. This is the attack known as repojacking. A version already in the lock is still protected by its `sum`; adding the package, updating it, and a first lock are not.
2. **Other hosts.** GitLab, Gitea, Forgejo and a plain git server each answer a move in their own way, or not at all.

How other ecosystems handle this, from their own documentation: registries own the names (crates.io, npm, JSR, the Swift registry); Go, Deno, Nix and Bazel pin the content by hash, and Go keeps a public log of contents that no one can rewrite; Go's `module` line makes a module name its own path and refuses a mismatch. None of the ones we read trusts the owner part of a URL, and none asks a host for its own identity of a repository.

## Decision

### D1. A package's `[package] repository` is read

`repository` is already accepted in `[package]` as metadata that nothing read (since 2026-10-05), so a package that writes it is read by every released compiler that accepts the key. When a git dependency's manifest names `repository`, it is compared with the source the package was fetched from:

- Both are read as git sources. Host, port and path are compared without case, on every host alike, with a trailing `.git` and `/` dropped.
- A mismatch refuses the dependency: "`almai` names its repository as `https://github.com/almide-ai/almai`, but it was fetched from `https://github.com/almide/almai`", with the hint to write the named URL in almide.toml and, when its owner is not `github.com/almide`, to grant it in `[trust] owners`. Nothing is locked.
- A `repository` that does not read as a git source refuses the dependency, naming the line.
- A package that does not write `repository` passes. `almide deps` lists the direct dependencies that do not name one.
- A `path` dependency and the root package are not compared.

This needs no request to any host. It catches a move, as long as the package names its new home, and a wrong URL. It does not catch a name taken again, because whoever took it can write the same line.

A fork keeps its upstream's `repository`, so it is refused until the fork names its own. That is the rule of Go's `module` line. The alternative, dropped, was to let the root accept a mismatch per dependency: it would be the one switch that turns the check off, and editing one line in the fork is the same work.

### D2. The compiler asks a host nothing beyond the git protocol

No check depends on what one host answers outside git. The repository number (the lock's `repo`, asked of `api.github.com`) and the question to a GitHub page before a fetch are removed. A lock that a development build wrote with `repo` is read without it, and the next write drops it.

### D3. A name taken again is left to a public log of contents

The case D1 does not cover goes to a public log of contents, as Go keeps one: one log, written when a version is first fetched, append-only, checkable by anyone, with another log or an exclusion chosen by the user. A later ADR decides its form, and moves the bundled ledger of ADR-0047 into it.

As in Go, a new version published from a repository taken over is recorded when it is first fetched; the log does not stop that. What it stops is a version whose content changes after it was first seen, for every user and on every host.

### D4. The organization's packages name their repository

Every package in the name table writes `repository` with its URL. Done on 2026-12-13: 21 packages, of which 18 published a new tag that the bundled ledger records (#5342); `porta` and `vscode-almide` carry the line on their default branch until their next release.

## Consequences

- A move is refused on every host when the moved package names its new home. A package that names no repository is not checked, and `almide deps` says so.
- No command needs a host's API, a token, or an allowance of requests.
- A name taken again is not refused until the public log of D3 exists, and then only for a version whose content changed after it was first seen.

## Controls

Patches in `proofs/ledger-controls/` that turn each check off, each named with the test that fails under it:

- `project-fetch.package-repository`: a mismatched `repository` passes.
