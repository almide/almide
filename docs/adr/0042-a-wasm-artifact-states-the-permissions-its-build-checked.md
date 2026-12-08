# ADR-0042: A wasm artifact states the permissions its build checked, in one custom section

- **Status**: Proposed
- **Date**: 2026-12-08
- **Scope**: what `almide build --target wasm` writes into the module or component about `[permissions]`. Not in scope: what the tables mean (ADR-0041), the artifact's own check of its places (ADR-0041 D10), signing.
- **Related**: ADR-0041 Open 17 and its review answer of 2026-12-08 ("the artifact states its lists for the host in a standard form, … the artifact's own check stays"); ADR-0041 D13 (an artifact holds no grant written for tests); Nautra ADR-0005 (`Aid-On/nautra`, `docs/adr/0005-declared-permissions.md`), the first host that reads it.

## Context

A project's `[permissions]` table is judged by the build: the program may reach what the table writes and nothing else, and the table may write nothing the program does not reach. The artifact the build writes says none of this. A host that runs it — a stock runtime, or a container engine for wasm such as Nautra — is given its grants by whoever runs it, and cannot see what the program was checked against unless it is handed the manifest too, and trusts that the manifest it was handed is the one the build read.

## Decision

When the `[permissions]` gate passes for a program built with `--target wasm`, the build appends to the artifact one custom section named `almide.permissions`, at the top level of the core module or component. Its payload is UTF-8 JSON, format 1:

```json
{
  "format": 1,
  "almide": "0.71.0",
  "manifest": "sha256:<hex of the almide.toml bytes the gate read>",
  "program": {
    "allow": ["Env.read", "FS.read", "IO.stdout"],
    "fs": { "read": ["./data"], "write": [] },
    "net": [], "env": ["GREETING"], "proc": [], "kv": [], "native": []
  },
  "packages": [ { "package": "fetcher", "allow": ["Net.fetch"], "net": ["api.example.com:443"], … } ],
  "except": { "fs": [], "net": [], "env": [] }
}
```

- `allow` holds leaf kinds only, sorted. A place list is as the manifest writes it, except that a network place is written as the gate reads it: `host` or `host:port`, lower case. `"*"` is every place; a list the manifest does not write is `[]`.
- `packages` holds each `[permissions.of.<package>]` table, named as the manifest names it.
- `[permissions.test]` is never in it (ADR-0041 D13).
- **Only a passed gate writes it.** The gate records what it judged, for the entry it judged, on the thread that judged it, after it passed and only for a program run (not a test run); packaging appends that record and nothing else. A program the gate refuses yields no artifact. A program with no manifest is not judged and its artifact carries no section.
- The section is appended before the build's certificate gate, so the certificate and `almide verify` pin the bytes that ship, section included.

## Rationale

- **In the binary.** The artifact is what every host is handed. A file beside it can be separated from it; an annotation of one engine's image exists only where that engine built the image. A custom section is the format's place for data a runtime may ignore, so every runtime still runs the artifact.
- **JSON, versioned.** A host reads it with the parser it already has; `format` lets the layout change without a reader misreading an older one.
- **The manifest's digest and the compiler's version** say which table and which compiler, so whoever has the source can build again and compare.
- **It states and never grants.** A host that reads it compares it with what it was told to grant; it is not a request for anything.

## Alternatives

- **A host that reads `almide.toml` beside the artifact.** Rejected: the manifest is source, not part of what ships, and nothing ties a manifest found beside a binary to the binary.
- **WIT or component metadata.** Only components carry it, and a core module is the default build of most programs.
- **Signing the section.** Not rejected; not built. Without it the section proves nothing about who wrote it (below).

## Consequences

- Every wasm artifact of a project with a manifest is larger by the payload, a few hundred bytes for a small table.
- The section is unsigned. Anyone can append or edit one; a host can tell that a section is malformed, duplicated, or contradicted by the module's imports, and nothing more. What a host does with that is its own decision (Nautra ADR-0005 §5).
- `--wasm-opt` rewrites the artifact with an external tool; whether the section survives is that tool's behaviour.

## Falsifier

- An artifact whose section states a table other than the one the gate judged it against, or one written when the gate did not pass.
- An artifact whose section states less than the program reaches: a fault in the gate, which the section repeats faithfully.

## References

- WebAssembly core specification, custom sections: https://webassembly.github.io/spec/core/binary/modules.html#custom-section
- Tests: `tests/permission_section_test.rs` (a program is built, the section read back and compared with the manifest; a refused program writes nothing; a program with no manifest carries none; `almide verify` pins the artifact with its section).
