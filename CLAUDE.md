# Mission

**Almide is the language LLMs can write most accurately.** The goal is to catch incorrect modifications at author time with actionable diagnostics. `almide verify` records witnesses for independent checking of modeled properties; this is not a guarantee that every incorrect program is rejected or that a complete artifact is memory-safe. See [the proof and trust boundary](docs/contracts/proven-vs-trusted.md). Every design decision serves that. (Modification survival rate, measured directly, saturates at the top of the model range — `demo/make-verify/README.md` records why it was replaced.)

# Critical Safety Rules

- **NEVER run `git checkout`, `git restore`, or `git stash` on files you did not modify yourself.** Other agents may be working on those files concurrently. Reverting their changes destroys their work and cannot be recovered.
- **NEVER run destructive git operations without explicit user confirmation.** This includes `git reset`, `git checkout -- <file>`, `git clean`, and `git stash drop`.
- **If you see unexpected changes in `git status`, ASK the user before touching them.** They may belong to another agent or an in-progress task.

# Project Rules

## Branch Strategy

- **main** — protected. Never commit directly. Only accepts PRs from `develop`
- **develop** — the working branch. All commits go here
- Always confirm `git branch` before committing
- **Enqueue when the REQUIRED checks are green, not when everything is.** The
  merge queue asks for the branch protection's required contexts only; the
  commissioned mutation gate is not one of them (it runs on pull_request only,
  and `mutation-sweep.yml` judges every develop push after landing). Waiting
  for it waits for the one job the queue never asks about — 56 min against
  27 min for the slowest required shard, measured 2026-09-21. Use
  `scripts/enqueue-when-required-green.sh <pr> [--wait]`: it reads the
  required set from the API, compares the PR's rollup against exactly that,
  and enqueues through the GraphQL mutation. An auto-merge armed with
  `gh pr merge --auto` also enters the queue by itself, but only once EVERY
  check is green (its method reads MERGE against the REBASE queue; GitHub
  normalises that field and it is harmless) — the script is the earlier
  moment. A mutation-gate red on a PR is still read, after the fact, as a
  develop sweep finding. A green gate that printed `PARTIAL: ran N of M
  in-scope mutants` ran only N (a 28-min budget, #2814): the named deferred
  ones are judged by the sweep on develop, not by the PR.

## Git Commit Rules

- Write commit messages in **English only**
- No prefix (feat:, fix:, etc.)
- Keep it to one concise line
- Focus on what changed, not why
- Commit messages must be in **English only** (enforced by `english-only` commit-msg hook)

## Release Procedure

The release workflow (`.github/workflows/release.yml`, triggered by `v*` tag pushes) **owns release creation**. Do NOT manually `gh release create` after pushing a tag — you will race the workflow and the workflow step will fail with "a release with the same tag name already exists".

Correct flow:

1. Bump `Cargo.toml` version and `tools/claude-plugin/.claude-plugin/plugin.json` on `develop`, commit, push (`tests/mcp_test.rs` fails when they differ)
   - **Refresh the bundled ledger** (ADR-0047) in the same push:
     `bash scripts/gen-almide-ledger.sh <a released almide>` rewrites
     `src/almide_ledger.txt` with every tag of the `github.com/almide` packages
     that almide can fetch; commit the diff. A tag published after this is
     outside the ledger until the next release.
2. Wait for `develop` CI to be green
3. PR `develop → main`, merge (requires green CI — do not force-merge releases)
4. `git tag vX.Y.Z <merge-commit>` and `git push origin vX.Y.Z`
   - **Release blockers gate the final tag** (#1482): the workflow refuses a
     final release while an issue labeled `I-unsound` / `I-miscompile` /
     `I-divergence` / `regression` is open — the closed set in
     [docs/project/ISSUE-TAXONOMY.md](./docs/project/ISSUE-TAXONOMY.md).
     Check ahead with `bash scripts/count-release-blockers.sh`.
   - **RC channel** (#1484): for a release carrying language-surface or
     compiler-behaviour changes, tag `vX.Y.Z-rc1` first — it publishes as a
     GitHub PRERELEASE (excluded from "latest"; the blocker gate prints but
     does not fail) and buys a soak window. Tag the final `vX.Y.Z` once the
     soak is clean; the length is a per-release human call.
   - **Downstream canary** (#2839): before tagging `vX.Y.Z-rc1` AND before the
     final, dispatch it on the candidate commit —
     `gh workflow run downstream-canary.yml -f candidate_ref=<sha>` (baseline
     defaults to the latest non-rc release). It builds ~45 real public
     downstream projects at HEAD with both compilers
     (`scripts/downstream-canary.toml`). **Any REGRESSION row blocks the tag
     until triaged**: file an issue labeled `regression`, or — when the break
     is intended — record it as a `proofs/dialect-epochs.toml` entry. An
     `infra` row is not a verdict; re-run that leg. A command that fails on
     both sides but passed on an earlier release (the known-good ledger,
     `proofs/downstream-canary-known-good.toml`) is also a REGRESSION
     (`good/FAIL`) — a break that already shipped is still a break. After a
     CLEAN canary, advance the ledger and commit it:
     `bash scripts/downstream-canary-record.sh <run-id>`. Nothing else moves it.
   - **Interface diff** (#1488): before the final tag, run
     `bash scripts/check-interface-diff.sh vPREV vX.Y.Z` — it classifies the
     public stdlib surface as identical / additive / breaking from the
     committed signature indexes, and refuses a breaking diff unless declared
     with `--allow-breaking` (a removal needs its `@deprecated` window and,
     when it can break written code, a `proofs/dialect-epochs.toml` entry).
5. **Write the release notes before the tag** — `docs/releases/vX.Y.Z.md` (every
   `-rc` tag too), landed on `develop` → `main` so the tagged commit contains it.
   Line 1 `# vX.Y.Z — <headline>` is the release title; the rest is the body,
   grouped by theme — never the auto-generated "What's Changed" PR list. Format:
   [docs/releases/README.md](./docs/releases/README.md). Check with
   `bash scripts/check-release-notes.sh vX.Y.Z`.
6. **Let the workflow create the release.** It publishes the title and body from
   that file, and refuses the tag (before building) when the file is missing or
   malformed. A later correction goes into the file first, then
   `bash scripts/check-release-notes.sh vX.Y.Z out && gh release edit vX.Y.Z --title "$(cat out/title)" --notes-file out/body.md`.
7. **Refresh the stamped ledger counts** — `bash scripts/gen-ledger-counts.sh`, commit
   `proofs/ledger-counts.toml` with the four docs it re-renders. Fixture/contract PRs
   never refresh them; the nightly `scripts/check-ledger-counts.sh` going red is the
   other time to run it.
8. **Seal the release evidence** (audit freeze): `bash scripts/release-seal.sh gen vX.Y.Z`,
   fill the `[recorded]` fields (the release-gate fuzz run, the asset inventory), commit
   `proofs/releases/vX.Y.Z.toml` on `develop`. CI re-measures every `[derived]` field
   against the tag forever after — the seal is the release's immutable evidence record.

If a release fails, first distinguish a build that never published from an
already published release. A failed build is not, by itself, authorization to
delete a published release or tag. A committed seal requires the original tag
to remain fetchable; deleting it breaks the evidence check.

The former deletion-and-next-patch recipe did not settle that constraint.
Before any withdrawal or destructive recovery, obtain an explicit owner-approved
plan for the published tag, assets, attestations, and seal. This checklist does
not decide an exception to evidence preservation. Prepare fixes on `develop`
and use the normal versioned release procedure; do not silently reuse a
published version.

## Development Setup

After cloning, fetch the submodules and install the git hooks:

```bash
git submodule update --init --recursive
brew install lefthook  # or: https://github.com/evilmartians/lefthook
lefthook install
```

The pre-push clippy ratchet gives a VERDICT only under CI's pinned toolchain
(1.96.0); off-pin it prints `NO VERDICT` and skips, because the count is not
comparable across clippy releases. `rustup toolchain install 1.96.0 --component
clippy` makes it a verdict where rustup manages the toolchain; on a qusp-managed
machine (no rustup) it stays CI's alone — a green push is never a clippy verdict
there. run_parity in the same hook verdicts everywhere.

Without `lefthook install` no pre-commit or pre-push gate runs at all, and every
gate failure that a hook would have caught in seconds costs a CI round (30–56 min)
instead — measured 2026-09-21, three rounds in one night. `which lefthook` before
the first push of a session.

`.tool-versions` names the lefthook version for mise / asdf. Hooks installed since
2026-12-12 FAIL when lefthook cannot be found; older ones print a line and pass, so
run `lefthook install` again in an existing clone. `bash scripts/preflight.sh` runs
the no-build gates over your commits against `origin/develop` without lefthook
(about 40 s); the pre-push hook runs the same script.

**A red nobody is waiting on becomes an issue (#3033).** A workflow on a schedule or
on develop needs a row in `.github/red-routes.toml` saying what its red means;
`red-route.yml` opens, updates and closes one `gate-red` issue from it, and
`scripts/check-red-routes.py` refuses a workflow without a row.

Submodules (`actions/checkout` does NOT fetch them, so CI never sees these — they are
local-only conveniences and nothing in the build depends on them):

| Path | Repo | Used by |
|---|---|---|
| `grammar/` | [almide/almide-grammar](https://github.com/almide/almide-grammar) | grammar definition consumed by the editor/tree-sitter repos |
| `research/benchmark/lang-bench/upstream/` | [mame/ai-coding-lang-bench](https://github.com/mame/ai-coding-lang-bench) | `/almide-lang-bench` |

## Project Overview

Almide is a programming language (.almd files) compiled via a pure-Rust compiler with dual-target codegen (Rust, WASM).

- **Architecture**: [docs/ARCHITECTURE.md](./docs/ARCHITECTURE.md) — compiler pipeline, module map
- **Language reference**: [docs/CHEATSHEET.md](./docs/CHEATSHEET.md) — syntax, stdlib, idioms (for AI code generation)
- **Stdlib**: self-hosted `.almd` modules in `stdlib/` — each module's own `// @module` line registers it, per-module docs in [docs/stdlib/](./docs/stdlib/)
- **Module system**: [docs/specs/module-system.md](./docs/specs/module-system.md) — import, サブモジュール, ダイヤモンド依存
- **Package system**: [docs/specs/package-system.md](./docs/specs/package-system.md) — 依存管理, MVS, バージョン共存

## Building & Installing

After modifying compiler source, always rebuild and install so the PATH binary is up to date:

```bash
make install   # cargo build --release + install to ~/.local/bin/almide
```

## Usage

Cross-target output comparisons apply under the supported contracts and matching
host/input assumptions; see [the equivalence scope](docs/design/EQUIVALENCE.md).

```bash
cargo build --release

almide run app.almd              # Compile + execute
almide run app.almd --target wasm  # Execute on embedded Wasmtime; parity has contract/host conditions
almide run app.almd -- arg1 arg2 # Program args go after --
almide build app.almd -o app     # Build binary
almide build app.almd --target wasm  # Build WASM
almide test                      # Find all .almd with test blocks (recursive)
almide test spec/lang/           # Run tests in a directory
almide test spec/lang/expr_test.almd  # Run a single test file
almide test --run "pattern"      # Filter tests by name
almide bench app.almd            # Verify-then-time (median; --target wasm for the embedded host)
almide query interface           # Module interface (project)
almide query interface parser    # Module interface (by name)
almide query interface app.almd --json  # Module interface (JSON envelope; the interface is `.result`)
almide query outline @stdlib/string  # One line per public decl
almide apply app.almd --with fix.patch --dry-run  # Judge an edit (check + tests + contracts) without writing it
almide explain E001              # Explain a diagnostic code (--list for all)
almide check app.almd             # Type check only
almide check app.almd --target wasm# + the wasm build route: E081/E082 at check time (#1922)
almide check app.almd --profile critical --allow IO  # Critical profile (#567): bounded rules on every fn, capabilities deny-all
almide fmt app.almd               # Format source
almide fmt --check spec/          # Formatting gate (non-zero on drift)
almide fmt --no-import-edit stdlib/  # Format WITHOUT touching imports (splice-context sources)
almide clean                     # Clear dependency cache + native build scratch (#2500)
almide add almide/pkg@v0.1.0    # Add dependency (github.com/almide/ default)
almide update [dep]              # Advance a locked git dep to its ref's remote head (tags never move)
almide remove pkg                # Remove a dependency (almide.toml + almide.lock)
almide deps                      # List dependencies
almide deps --path bindgen       # Print cached source dir of a dependency
almide repl                      # Interactive REPL (a bare `almide` prints help)
almide app.almd --target rust    # Emit Rust source
almide app.almd --target rust --repr-c  # Emit with #[repr(C)]
almide app.almd --emit-ast       # Emit AST as JSON
```

## Test Structure

`almide test` recursively finds all `.almd` files containing `test` blocks. With no
argument inside a project (an `almide.toml` in the current directory) it walks the whole
project root — `src/` included — skipping dot directories (`.git`, `.almide/`), `target/`,
`node_modules/` and any directory that holds an `.almideignore` marker file. Outside a
project it searches `spec/` and `exercises/`, and refuses when those are absent (#1928).
This repo's root has no `almide.toml`, so a bare `almide test` here still runs `spec/`;
`research/` and `tests/` carry `.almideignore` markers so `almide test .` skips them.

- **Inline tests**: Write `test "name" { }` in any `.almd` file
- **Test files**: Use `*_test.almd` suffix for dedicated test files (convention)

```
spec/
├── lang/            Language feature tests (*_test.almd)
├── stdlib/          Stdlib tests (*_test.almd)
└── integration/     Multi-module / integration tests
tests/               Rust compiler unit tests (.rs, Cargo auto-discovery)
```

Run tests:
```bash
almide test                      # All .almd with test blocks (recursive)
almide test spec/lang/           # Language tests only
almide test spec/stdlib/         # Stdlib tests only
```

## Testing Rules

Changes to the compiler MUST be verified against **all exercises and tests**:

```bash
almide test
```

When adding or modifying stdlib functions (the stdlib is self-hosted — `stdlib/defs/*.toml` and `runtime/rust/` no longer exist):
- Write the implementation in pure Almide in `stdlib/<module>[_<part>].almd`
- For WASM/v1 coverage, declare the body: `@implements("module.fn")` directly above its `fn` in `stdlib/<module>_<part>.almd`. The build generates the registry row (`crates/almide-types/src/generated/implements.rs`), and a body whose file never reaches `prim.` is admitted on the wasm leg without a list entry. Do NOT add rows to `self_host_registry.rs` or names to `crates/almide-wasm/src/whitelist.rs`: both are legacy name lists that only shrink (`tests/name_keyed_sites_test.rs`). Adjust `crates/almide-mir/src/purity.rs` if needed. Unlinked stdlib calls are a wall error in the wasm renderer
- Only if a native intrinsic is required: implement `almide_rt_*` in `runtime/rs/src/<module>.rs` and declare it with `@intrinsic("almide_rt_*")` in the module's `.almd`
- New modules: open `stdlib/<module>.almd` with a `// @module(description = "…", effects = "…")` line (#5148; the keys are in `crates/almide-types/buildscript/modules.rs`, and `// @crate` lines name the crates its native runtime uses). The build generates the module tables from it. An auto-imported one also joins `AUTO_IMPORT_BUNDLED` in `crates/almide-types/src/stdlib_info.rs`
- Write a test in `spec/stdlib/` (as `*_test.almd` or inline `test` block); add the almide-interp bridge glue so the 3-way oracle covers it
- **API families are extended by matrix, never point-wise.** If the function belongs to a family (numeric conversion trio `to_T`/`to_T_saturating`/`to_T_checked`, per-type bounds, Codec coverage, …), state the family's completeness rule (which cells must exist, which omissions are intentional — e.g. lossy⇒trio, lossless⇒plain only) and land/extend the executable matrix gate that asserts it in the SAME PR. A surface with a hand-maintained shape will drift; a gated matrix cannot

When modifying codegen:
- Test ownership: variables used after `for...in` must still work
- Test effect fn (ADR-0008): propagation is EXPLICIT — `fs.read_text(p)!` compiles and propagates; a bare `fs.read_text(p)` statement is E042 (must-use), an un-annotated `let x = fs.read_text(p)` is E041; `let _ = f()` discards without propagating
- Test that generated Rust compiles without warnings

## Writing Idiomatic Almide

When writing `.almd` code (stdlib, packages, examples), follow these idioms:

### Prefer match over if/else chains
```almide
// ✗ avoid
if kind == "int" then "i64"
else if kind == "float" then "f64"
else if kind == "string" then "String"
else "unknown"

// ✓ use match
match kind {
  "int"    => "i64",
  "float"  => "f64",
  "string" => "String",
  _        => "unknown",
}
```

### Prefer list combinators over var + for
```almide
// ✗ avoid
var result: List[String] = []
for item in items {
  result = result + [transform(item)]
}
result

// ✓ use map / flat_map / filter_map
items |> list.map((item) => transform(item))

// ✓ with index: list.enumerate — destructure the pair in the parameter
cases |> list.enumerate |> list.map(((idx, case)) => "${idx}: ${case}")

// ✓ FALLIBLE body: the callback's `!` instantiates the fallible form
//   (first-err short-circuit, ADR-0006) — never var + for
files |> list.map((f) => read_meta(f)!)!
```

### Prefer list.find over var + for search
```almide
// ✗ avoid
var result = json.null()
for t in types {
  if get_str(t, "name") == name then result = t else result = result
}
result

// ✓ use list.find
types |> list.find((t) => get_str(t, "name") == name) ?? json.null()
```

### Prefer recursion over var + while + flag
When the iteration count is known up front, write a range `for` (`for _ in 0..<n`) and thread state with `var`. Recursion is for early exit (`break`/`continue` shapes) and for loops whose bound is not known in advance — not for counted `f(n - 1)` loops.
```almide
// ✗ avoid
var i = p
var go = true
while i < len and go {
  let c = peek(t, i)
  if is_ws(c) then { i = i + 1 }
  else { go = false }
}
i

// ✓ use recursion
fn skip_ws(t: String, p: Int) -> Int =
  if p < string.len(t) and is_ws(peek(t, p)) then skip_ws(t, p + 1)
  else p

// ✓ or use scan_while for common patterns
fn scan_while(t: String, p: Int, pred: (String) -> Bool) -> Int =
  if p < string.len(t) and pred(peek(t, p)) then scan_while(t, p + 1, pred)
  else p
```

### Use heredoc for static text blocks
```almide
// ✗ avoid: array of strings joined
let code = [
  "#[no_mangle]",
  "pub extern \"C\" fn alloc(len: i32) -> *mut u8 {",
  "    let buf = Vec::<u8>::with_capacity(len as usize);",
  "    buf.as_mut_ptr()",
  "}",
] |> list.join("\n")

// ✓ use heredoc: no escapes, reads like actual code
let code = """
  #[no_mangle]
  pub extern "C" fn alloc(len: i32) -> *mut u8 {
      let buf = Vec::<u8>::with_capacity(len as usize);
      buf.as_mut_ptr()
  }
  """
```

### Use pipe for data transformation chains
```almide
// ✓ pipe chains
fields
  |> list.map((f) => "${get_str(f, "name")}: ${go_type(get_type(f))}")
  |> list.join(", ")
```

### Use ?? for fallback, ? for Result→Option, ! for unwrap
```almide
value.get(v, key) ?? default_val      // Result/Option fallback
json.get(v, "field")?                  // Result → Option
parse_int(s)!                          // unwrap and propagate into the current fallible fn or lambda
```

### Imports
- Stdlib modules (`string`, `int`, `float`, `list`, `value`, `map`, `set`, `math`, `datetime`, `bytes`, sized ints, etc.) are auto-imported — do NOT write `import string`. Authoritative lists: `import_table.rs` seed + `AUTO_IMPORT_BUNDLED` in `stdlib_info.rs`
- `json`, `fs`, `http`, `env`, `io`, `random`, `regex`, `process`, `testing`, `url` require explicit `import`
- External packages require `import pkg_name`
- Package self-reference: `import self as pkg_name`

## Key Design Decisions

- **Multi-target**: Same IR emits to Rust or WASM via `--target rust|wasm` (TS codegen は削除済み)
- **Codegen v3**: Nanopass pipeline (semantic rewrites) + TOML template renderer (syntax)
- **Effect fn (Rust)**: `effect fn f() -> T` の呼び出しは既定で `Result<T, String>`。明示的な `Result[T, E]` 戻り型はそのエラー型を保持する。純粋な失敗可能関数は `-> T!` / `-> T!E`。伝搬は **明示のみ**（ADR-0008）— `!` の Rust 側の実現は文脈による（Result/Option の伝搬、test の unwrap など）。lambda の境界を含む詳細は [結果・Option・エフェクト仕様](docs/specs/result-option-effect.md) の文脈表を参照。暗黙伝搬は E041、statement 位置の握り潰しは E042
- **`==`/`!=`**: 通常の二項等価比較は Rust の `almide_eq!` に出力する。convention `eq` および `Secret` の比較は、その前に lowerer が関数呼び出しへ解決する（`crates/almide-frontend/src/lower/expressions_access.rs`）。
- **`+`**: Concatenation for strings and lists (overloaded with addition)
- **Diagnostics**: Every error includes file:line, context, and actionable hint

## Repo Boundary: almide vs almide-dojo

- **This repo** = compiler correctness. `spec/` tests, `cargo test`, grammar-lab experiments, lang-bench.
- **[almide/almide-dojo](https://github.com/almide/almide-dojo)** = LLM writability. Daily MSR measurement, task bank, malicious-hint detection, diagnostics feedback loop.
- All MSR work goes to Dojo. `research/benchmark/msr/` and `research/benchmark/framework/` were removed from this repo (2026-08-08) — the local harness had an empty `results/` since the April 2026 hand-off, so running it would have overwritten Dojo's published number with a locally-measured one. Recover with `git log --diff-filter=D -- research/benchmark/msr/`.
- Still here and live: `research/benchmark/perf/` (gated by `scripts/check-perf-ratio.sh`), `research/benchmark/lang-bench/`, `research/benchmark/exercises/` (corpus for `tools/v1_gap_measure.py`), `research/grammar-lab/`, `research/spike/`.
- The bridge: Dojo's PR gate will run a task subset as part of this repo's CI (future).

## Behavior Contracts

Every observable cross-target promise (native Rust ⇄ wasm32: stdout, stderr, exit
code) is a named `[[contract]]` in [docs/contracts/contracts.toml](./docs/contracts/contracts.toml),
traceable to executable evidence: a `spec/wasm_cross/*.almd` fixture, a
differential fuzz, an emit-time Σ-probe, or a Lean theorem. The index is
[docs/contracts/README.md](./docs/contracts/README.md) (auto-generated).

**Changing observable behavior = update the contract ledger in the SAME PR.**

- A new behavior = a new `C-NNN` + ≥1 fixture, and the fixture declares it on a
  `// @contract: C-NNN` header line (the reverse link is mandatory and symmetric).
- Removing a divergence = flip `status` to `active`, drop the flag, lower the
  ratchet — same PR. The `flagged-for-revision` count may only go DOWN.
- **What is proven vs what is trusted**: [docs/contracts/proven-vs-trusted.md](./docs/contracts/proven-vs-trusted.md)
  — the boundary map, and what each gate does and does not claim.
- `scripts/check-contracts.sh` (CI `checks` job + a lefthook pre-commit hook)
  enforces that every contract has evidence of class ≥ fixture, every fixture
  names its contract(s), and the link is bidirectional. The evidence-class
  vocabulary is shared with the rt-oracle-registry via
  `scripts/lib/contract-classes.txt`.
- **A new `C-NNN` lands in [almide/als](https://github.com/almide/als) FIRST.** The judge
  holds the normative ledger; `scripts/check-als-pin.sh` (CI `checks`) refuses any contract
  id absent from the judge's ledger at the commit pinned in `proofs/als-pin.txt`. Order: als
  PR (contract + fixture) merges → advance the pin in its own commit → the implementation PR.
- **Aggregate counts are stamped, not regenerated per PR.** Every "N contracts /
  N fixtures" total the generated docs quote renders from `proofs/ledger-counts.toml`
  inside a dated `counts:generated` block. A fixture/contract PR regenerates the
  structural ledgers (rows, manifests, indexes) and leaves the block alone;
  `bash scripts/gen-ledger-counts.sh` refreshes it at release time or when the
  nightly `scripts/check-ledger-counts.sh` reports drift.

## The LLM-Facing Surface Is the Stable Surface (#1483)

`docs/CHEATSHEET.md` and `llms.txt` are what models read as training and
context data — **anything that appears there is a promise**, and anything not
intended as a promise must not appear there. Our primary reader cannot notice
a doc/reality gap, so the gap is gated:

- A fence labeled ```` ```almide check ```` asserts "this is a complete,
  checkable program" and `scripts/check-llm-surface.sh` (CI) runs
  `almide check` on every one — a rotted example is a CI failure, not a
  training-corpus bug. Plain ```` ```almide ```` stays a highlighting label
  for fragments and deliberate ✗-examples.
- Growing coverage means COMPLETING an example and promoting its marker,
  one fence at a time. The gate's allowlist is shrink-only.
- New language surface documented in the cheatsheet lands with its spec
  coverage in the same change — the contract-ledger rule above, applied to
  prose.

## Documentation

- 言語仕様: `docs/specs/` — ルールは [docs/specs/CLAUDE.md](./docs/specs/CLAUDE.md)
- コンパイラ設計: `docs/ARCHITECTURE.md`
- 言語リファレンス: `docs/CHEATSHEET.md`
- ロードマップ: `docs/roadmap/`
- 振る舞い契約: `docs/contracts/` — クロスターゲット等価性の契約台帳
