# ADR-0049: A public log of contents, written when a version is first fetched

- **Status**: Proposed, 2026-12-14. The direction (follow Go's checksum database, run it on Nautra, under `almide.org`) is the owner's; the shape below is the proposal.
- **Date**: 2026-12-14
- **Scope**: the online log that ADR-0048 D3 names: what it records, how the compiler checks it, where it runs and who holds its key. Not in scope: a mirror that keeps the packages themselves (Go's module proxy), and the signature scheme's later replacement (the cryptography roadmap, row 7).
- **Related**: ADR-0047 (the ledger bundled with the compiler); ADR-0048 (a package names its own repository; D3 leaves a name taken again to this log); `docs/roadmap/active/dependencies-checked-not-trusted.md` decisions C, D, E, N; Aid-On/nautra (the engine the writer runs on).

## Context

ADR-0047 checks the first fetch of a direct dependency against a ledger bundled with the compiler. The ledger holds the organization's packages only, as of the compiler's release, and it is written by a script that someone runs. A tag published after the release, and every package outside the organization, is outside the ledger and passes on `[trust] owners` alone.

ADR-0048 D1 refuses a package whose `repository` names another repository, but a name taken again on a host passes: whoever took it writes the same line. ADR-0048 D3 leaves that case to a public log of contents, as Go keeps one.

What Go's checksum database does, from its own documentation ([go.dev/ref/mod#checksum-database](https://go.dev/ref/mod#checksum-database), [the design](https://go.googlesource.com/proposal/+/master/design/25530-sumdb.md)):

- It is a transparent log (a Merkle tree) of `go.sum` lines. The go command checks that each line it reads is in the log, and that no log it observes drops a record of one it observed before.
- A version not yet in the log is fetched by the database itself from its origin before it answers. Authors do not register.
- The log is served as `/latest` (a signed tree head, a "note"), `/lookup/M@V`, and fixed-size tiles `/tile/H/L/K`.
- `GOSUMDB` names another database with its public key; `GONOSUMDB` and `GOPRIVATE` exclude path patterns; `GOSUMDB=off` turns the check off.
- The design aims at detection, not prevention: the servers "could cause availability problems ... but they cannot substitute different code".

## Decision

### D1. One log, written when a version is first looked up

The log records one line per `(repository, tag)`: the repository key of ADR-0048 (host and path, without case, `.git` and trailing `/` dropped), the tag, and the `h1:` tree hash of the package at the repository root, as the lock's `sum` writes it.

A line is written the first time anyone asks for it. The writer fetches the tag from its origin itself, computes the tree hash with the compiler's own code, and appends the line. Nobody registers and no author holds a key, as the charter says. A tag that later resolves to other content is not written again: the first line stands, and every compiler that asks is refused.

The decision replaces the charter's decision E (gates and a human approval for an entry). An approval does not scale past the organization and puts a person between a release and its users; the first-fetch record is what Go does, and what is checked is that content never changes, not that it was good.

### D2. The log is checkable by anyone, in Go's shape

The log is a Merkle tree with the hashing of RFC 6962, served as Go serves it: `/latest`, `/lookup/<key>@<tag>`, and tiles. The signed tree head is a note signed by the log's two keys, one Ed25519 and one ML-DSA-44, as sum.golang.org signs its own and as the go command requires both since Go 1.28. The compiler carries both verifier keys and the log's name, refuses a tree head that lacks either signature, checks the inclusion proof of every line it reads, keeps the last tree head it saw in its cache, and refuses a tree head that is not consistent with it.

Each release of the compiler also carries the tree head current at its build. A compiler on its first run then checks consistency from that point, not from nothing.

### D3. When the compiler asks

The compiler asks the log at the moment ADR-0047 covers: the first fetch of a direct dependency that the root lock does not record. A line already in the root lock is not asked again. A package reached through another one stays checked against that package's lock (ADR-0045).

- The fetched tree hash must equal the log's line, or the dependency is refused, naming both hashes and the date the line was written.
- The bundled ledger of ADR-0047 stays and is checked first, without the network. It becomes a copy of the log's lines for the organization's packages at the release.
- When the log cannot be reached, the fetch fails and says how to proceed, as Go's does. Proceeding without it counts the dependency as outside the ledger (ADR-0047 D3), so the build says it.
- `ALMIDE_SUMDB` names another log with its key; `off` turns the check off. A root excludes its private sources by writing them where ADR-0047 D4 lets a source outside the ledger pass, and the build counts them. Turning the check off is never silent.

### D4. Where it runs

- **Name.** `sum.almide.org`, under a domain the project registers and renews for years, with a registrar lock and DNSSEC. A domain that lapses would be the very case this log is for.
- **Reading.** Tiles, once full, never change; they and `/latest` are files served from Cloudflare. Reading does not depend on the writer being up.
- **Writing.** The writer is an Almide program run by Nautra on one always-on VM (owner's exception to Spot-only, 2026-12-14), reached through a tunnel from Cloudflare, so the VM opens no port to the network. It is granted the network it fetches from and the storage it appends to, nothing else.
- **The key.** The signing key is not in the box. The writer asks a signer outside it (a key service or a host process) to sign a tree head, and cannot read the key. If the writer is taken over, it can append lines and refuse to answer; it cannot sign a tree head that drops a line, because every client would see the inconsistency.

When the writer is down, versions already in the log stay checkable; only a version not yet seen cannot be recorded.

### D5. What it does not stop

As in Go, a new tag published from a repository that someone took over is recorded when it is first fetched. The log stops a version whose content changes after it was first seen, and lets anyone audit what was recorded and when. It does not judge whether the first content was good. That is the work of the reach (charter row 6) and the shape diff (rows 7 and 8).

## Order of work

1. Serve an Almide HTTP program through `nautra run -p` behind a Cloudflare tunnel, and append to storage from it. This is the first unknown.
2. The log: tree, tiles, proofs, the note format, with the checker kept small and pure so decision N can put a proof on it.
3. The compiler side: the verifier key, the cache of tree heads, D3's refusals and counts.
4. Seed the log with the bundled ledger's rows, and generate the ledger from the log at release.

## Consequences

- The charter's decision D moves from "when there are ten external packages" to now, by the owner's call, and decision E is replaced by D1.
- A package outside the organization gets the same check as one inside it, from its first fetch.
- The project runs one service and holds one pair of signing keys. Its cost is a domain and one small VM; the reading side is within a free tier.
- A first fetch of a new dependency needs the network to the log, as it already needs the network to the host.

## Controls

To be written with the implementation: a patch per check (an inconsistent tree head accepted, a missing inclusion proof accepted, a tree hash different from the log's line accepted), each named with the test that fails under it, in `proofs/ledger-controls/`.
