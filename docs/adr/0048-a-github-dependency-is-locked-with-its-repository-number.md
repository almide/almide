# ADR-0048: A GitHub dependency is locked with its repository number, and a package names its own repository

- **Status**: Accepted, 2026-12-13. The owner ruled both proposals ○ on 2026-12-13 (A: the repository number in the lock; B: a package's `repository` is read).
- **Date**: 2026-12-13
- **Scope**: what the lock records about a `github.com` source, when the compiler asks GitHub for it, and what a dependency's own `[package] repository` is compared with. Not in scope: a ledger of other owners (rows 9 and 10 of the dependency trust charter, decisions I and J); hosts other than `github.com` for D1 to D3.
- **Related**: #5319 and #5322 (a moved repository is refused on fetch); ADR-0035 (the lock's `sum`); ADR-0045 (a package is checked against the lock of the package that requires it); ADR-0047 (the bundled ledger and `[trust] owners`).

## Context

A dependency is trusted by the owner its URL names: `github.com/almide` by default, and the owners the root grants in `[trust] owners`. #5319 showed that the URL does not say who holds the repository. GitHub serves git requests for a transferred or renamed repository at its old URL, with the content of the new place, and only the web page answers with a redirect. `almide/almai` had moved to `almide-ai/almai`, and the compiler read it as an `almide` package.

#5322 asks the web page before a fetch and refuses a moved repository. Two cases stay open:

1. **A name taken again.** GitHub's documentation for [transfers](https://docs.github.com/en/repositories/creating-and-managing-repositories/transferring-a-repository) and [renames](https://docs.github.com/en/repositories/creating-and-managing-repositories/renaming-a-repository) says that a repository created at the old place ends the redirect. From then on the old URL serves whoever created it. GitHub [retires](https://docs.github.com/en/account-and-profile/reference/username-reference) an old name only for some repositories (for example more than 100 clones in the week before a username change). This is the attack known as repojacking; [VulnCheck counted](https://www.vulncheck.com/blog/go-repojacking) more than 15,000 repositories behind Go modules that could be taken this way in 2023. The redirect #5322 looks for is gone, and the owner in the URL is the one the root granted, so the fetch passes. A version already in the lock is still protected by its `sum`. Adding the package, updating it, and a first lock are not.
2. **A host other than github.com.** #5322 relies on how GitHub answers. Other hosts were not measured.

How other ecosystems handle this, from their own documentation: registries own the names (crates.io, npm, JSR, the Swift registry); Go, Deno, Nix and Bazel pin the content by hash, and Go keeps a public log that no one can rewrite; Go's `module` line makes a module name its own path and refuses a mismatch. None of the ones we read trusts the owner part of a URL, and none records the host's own identity of a repository.

GitHub gives every repository a number that a rename or a transfer keeps, and a new repository a new number. Measured on 2026-12-13:

| asked for | answer |
|---|---|
| `api.github.com/repos/almide/almai` | 301 to `/repositories/1208461173` |
| `api.github.com/repos/almide-ai/almai` | 200, id 1208461173 |
| `api.github.com/repos/almide/nn` | 301 to `/repositories/1208580227` |
| `api.github.com/repos/almide-graphics/nn` | 200, id 1208580227 |

## Decision

### D1. The lock records the repository number of a GitHub source

A lock entry whose `git` is an `https://github.com/<owner>/<repo>` source on the default port carries `repo = <number>`, the id GitHub's API gives the repository. Other sources carry none. A lock written by an earlier compiler has no `repo`, and an earlier compiler reads a lock that has one without looking at it.

### D2. The compiler asks GitHub when it writes an entry from the network

When the compiler writes a lock entry for a `github.com` source that is new, changed, or has no number yet (`almide add`, a first fetch, `almide update`, a re-lock after the manifest changed, the first write of a lock from an earlier compiler), it asks `GET https://api.github.com/repos/<owner>/<repo>` once per source in the run. The question is asked after the tree is fetched into the cache and before the lock is written or anything is built; a refusal leaves the lock as it was:

- **200**, the repository is there under that name. Its id is written to the entry. If the entry, or the lock of a package that requires this one (ADR-0045), already records a different number, the fetch is refused: the repository at this URL is not the one the lock recorded. It was deleted and created again, or the owner's name was taken by someone else.
- **301**, the repository moved. The fetch is refused, naming the new place, as #5322 does.
- **404**, there is no public repository by that name. The fetch is refused as not found. The fetcher reads public repositories only, so this costs nothing that worked.
- **Anything else** (a rate limit, a refused token, a network failure), the fetch is refused with "could not confirm which repository answers at `<url>`" and the status. Writing an entry whose repository is not known would record it as if it had been checked.

A build that uses a lock it does not change and a tree already in the cache does not ask. `--locked` does not count a missing `repo` as a change.

GitHub allows 60 unauthenticated API requests an hour from one address. When `GITHUB_TOKEN` is set, the request carries it, only to `api.github.com` over HTTPS, and the allowance is GitHub's authenticated one. The refusal on a rate limit says so.

### D3. A number that differs is not overridden

There is no setting that accepts a different number. If the new repository is the one meant, the user deletes the lock entry and the next run locks it again, recording the new number. That is the same step as for a new dependency, and the user takes it knowing the repository changed.

### D4. A package's `[package] repository` is read

`repository` is already accepted in `[package]` as metadata that nothing reads (since 2026-10-05), so a package that writes it is read by every released compiler that accepts the key. From this ADR on, when a git dependency's manifest names `repository`, it is compared with the source the package was fetched from:

- Both are read as git sources. Scheme and host are compared without case, a trailing `.git` and `/` are dropped, and on `github.com` the owner and repository names are compared without case, as GitHub does.
- A mismatch refuses the dependency: "`almai` names its repository as `https://github.com/almide-ai/almai`, but it was fetched from `https://github.com/almide/almai`", with the hint to write the named URL in almide.toml and, when its owner is not `github.com/almide`, to grant it in `[trust] owners`.
- A `repository` that does not read as a git source refuses the dependency, naming the line. Two packages of the organization write it today (`zstd`, `nnlib`), both in the right form.
- A package that does not write `repository` passes. `almide deps` lists the direct dependencies that do not name one.
- A `path` dependency and the root package are not compared.

This works on every host, without a request. It catches a move and a wrong URL. It does not catch a name taken again, because whoever took it can write the same line; D1 to D3 catch that on GitHub.

A fork keeps its upstream's `repository`, so it is refused until the fork names its own. That is the rule of Go's `module` line. The alternative, dropped, was to let the root accept a mismatch per dependency: it would be the one switch that turns the check off, and editing one line in the fork is the same work.

### D5. #5322 stays

#5322 asks the web page on every network fetch from `github.com`, including the fetches D2 does not cover (a tree missing from the cache under an unchanged lock). The two checks overlap on a move and are kept together.

### D6. The organization's packages name their repository

Every package in the name table writes `repository` with its URL and publishes a new version, and the bundled ledger records the new tags (the release step of ADR-0047).

## Consequences

- A repository created again at a GitHub URL, or a name taken by someone else, is refused when the lock is written or updated, as long as the lock or a requiring package's lock recorded the number before. The first lock of a project is still believed as GitHub answers it; that case needs a record no one can rewrite (decision I and J of the charter), which this ADR does not add.
- Writing a lock needs `api.github.com` as well as `github.com`. A build that does not change the lock does not.
- On hosts other than `github.com`, a move and a wrong URL are caught when the package names its repository; a name taken again is not.

## Controls

Patches in `proofs/ledger-controls/` that turn each check off, each named with the test that fails under it:

- `project-fetch.repository-number`: the recorded number is not compared.
- `project-fetch.unanswered-repository`: a question GitHub does not answer is taken as a repository with no number.
- `project-fetch.package-repository`: a mismatched `repository` passes.

A move is refused by both D2 and #5322, so turning one of them off leaves the move refused; #5322's control (`fetch.moved-repository`) stays as it is.
