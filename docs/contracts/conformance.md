# ALS Conformance Report

> Auto-generated from [contracts.toml](contracts.toml).
> Run `bash docs/contracts/generate-conformance.sh > docs/contracts/conformance.md` to update.
>
> One row per normative ALS section: the contracts citing it and the executable
> fixtures exercising it. Every fixture below runs in CI — `spec/wasm_cross`
> fixtures as a native↔wasm byte-compare, `spec/` test files on both targets,
> `tests/diagnostics` through the checker harness, `tests/*.rs` under cargo.
> A section with no executable fixture would fail `scripts/check-contracts.sh`
> (spec-coverage + evidence-class >= fixture for every active contract), so this
> page cannot legitimately contain an empty Fixtures cell.
> The totals line below is STAMPED (`proofs/ledger-counts.toml`, dated in its
> block) and refreshed only by `bash scripts/gen-ledger-counts.sh` — a fixture
> PR regenerates the rows and leaves it alone.

<!-- counts:generated:start (as of 2026-12-09) — stamped totals from proofs/ledger-counts.toml; refreshed only by scripts/gen-ledger-counts.sh, never by a fixture/contract PR; DO NOT EDIT between the markers -->
155 normative sections; 1348 distinct executable fixtures.
<!-- counts:generated:end -->

| Section | Contracts | Fixtures (how CI runs each) |
|---------|-----------|------------------------------|
| ALS-D10 | C-488 | `spec/wasm_cross/jsonschema_tool_arguments.almd` (byte-compare)<br>`spec/stdlib/jsonschema_test.almd` (both-target test) |
| ALS-R24 | C-490 | `spec/stdlib/process_native_test.almd` (both-target test)<br>`spec/stdlib/process_bytes_test.almd` (both-target test) |
| ALS-T32 | C-489 | `spec/stdlib/net_range_test.almd` (both-target test) |
