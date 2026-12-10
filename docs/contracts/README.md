# Almide Behavior Contracts

> Auto-generated from [contracts.toml](contracts.toml).
> Run `bash docs/contracts/generate-readme.sh > docs/contracts/README.md` to update.
>
> Each contract is a NORMATIVE, observable promise the compiler keeps on BOTH
> targets (native Rust + wasm32: stdout, stderr, exit code). Native is the oracle;
> native == wasm is a hard invariant. Every contract is traceable to executable
> evidence (a `spec/wasm_cross/*.almd` fixture, a differential fuzz, an emit-time
> Σ-probe, or a Lean theorem) — no claimed behaviour rests on prose alone.

## Change discipline

- **Changing any observable behaviour REQUIRES updating the contract statement
  AND its evidence in the SAME PR.**
- A **new** behaviour = a new `C-NNN` + ≥1 fixture.
- **Removing a divergence** = flip `status` to `active` and drop the flag in the
  same PR. The `flagged-for-revision` count is a ratchet — it may only go **down**.
- The gate (`scripts/check-contracts.sh`, CI + lefthook) enforces that every
  contract has real evidence, every fixture names its contract(s), and the link is
  bidirectional.
- **Aggregate counts are stamped, not regenerated per PR.** The "N contracts"
  total below (and every other total the generated docs quote) renders from
  `proofs/ledger-counts.toml`, dated in its `counts:generated` block. A fixture
  or contract PR regenerates the rows and leaves the block alone; refresh with
  `bash scripts/gen-ledger-counts.sh` before a release seal, or when the nightly
  `scripts/check-ledger-counts.sh` reports drift.

Evidence classes (weakest → strongest): `doc-only` < `by-construction` <
`fixture` < `fuzz` < `exhaustive` < `lean`. An **active** contract must carry
≥1 evidence of class ≥ `fixture`.

<!-- counts:generated:start (as of 2026-12-09) — stamped totals from proofs/ledger-counts.toml; refreshed only by scripts/gen-ledger-counts.sh, never by a fixture/contract PR; DO NOT EDIT between the markers -->
486 contracts
<!-- counts:generated:end -->

| ID | Contract | Since | Status | Strongest Evidence | # Fixtures |
|----|----------|-------|--------|--------------------|-----------:|
| C-488 | jsonschema.errors lists every place a Value does not meet a JSON Schema draft 2020-12 schema, the same on every leg, and jsonschema.check refuses a schema it cannot use | 0.72.0 | active | fixture | 1 |
| C-489 | net.parse_range reads an address range and net.range_holds answers whether it holds an address, an IPv4-mapped IPv6 address counting as its IPv4 address, the same on every leg | 0.72.0 | active | fixture | 0 |
| C-490 | process.current_exe exists on the native target only, process.output_bytes and process.spawn_detached on native and the embedded host, and the other wasm legs refuse them at check time | 0.72.0 | active | fixture | 0 |

