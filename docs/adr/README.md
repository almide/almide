# Architecture Decision Records

言語設計・アーキテクチャの**決定**と、その**根拠**と、**却下した代替案**を時系列で残す。

## なぜ ADR か

`docs/roadmap/` は「これから何をするか」、`docs/specs/` は「いま何であるか」を書く。
どちらも**なぜそう決めたか**を保存しない。結果として同じ議論が半年後に再演され、
一度却下した案が根拠を失ったまま復活する。ADR はその 3 つ目の軸を持つ。

[REJECTED_PATTERNS.md](../design/REJECTED_PATTERNS.md) は「採用しない機能」の一覧であり、
ADR はその**決定に至る過程**（調査した証拠、比較した代替案、反証条件）を保存する。
却下が REJECTED_PATTERNS に載るときは、根拠として ADR を指す。

## 形式

`NNNN-kebab-case-title.md`。番号は連番、リネームしない（リンクが腐る）。

```markdown
# ADR-NNNN: Title in English

- **Status**: Proposed | Accepted | Superseded by [ADR-MMMM](./MMMM-....md)
- **Date**: YYYY-MM-DD
- **Context**: 何が問題だったか（決定の前に読者が知る必要のある事実）
- **Decision**: 何を決めたか（一文で言い切る）
- **Rationale**: なぜそれか（証拠つき）
- **Alternatives**: 検討して却下した案と、その理由
- **Consequences**: 何が良くなり、何を払うか
- **Falsifier**: 何が起きたらこの決定を撤回するか
- **References**: 一次情報の URL
```

## 規則

1. **Status は嘘をつかない。** 実装が決定と食い違ったら、ADR を改訂するか
   Superseded にする。放置された ADR は SPEC.md §13 の再演になる。
2. **却下した案は消さない。** 却下理由こそが再演を防ぐ資産である。
   後の証拠で却下が誤りと分かったら、新しい ADR で supersede し、
   **なぜ前回の判断が誤ったか**を書く。
3. **Falsifier は必須。** 撤回条件を書けない決定は、決定ではなく好みである。
4. **一次情報を引く。** 「〜と言われている」ではなく、仕様書・公式ドキュメント・
   ソースコードの URL と逐語引用で書く。

## 読み方と後続決定への案内

ADR 本文は決定時点の証拠・却下理由・改訂履歴です。`Accepted` は設計の採択を表し、全項目の実装完了を表しません。本文に残る「未実装」や古い API は、後日の追記・後続 ADR と合わせて読んでください。現行の言語仕様は [specs](../specs/)、公開関数は [標準ライブラリ](../stdlib/README.md) を参照します。

以下は読み違いを防ぐ案内です。ADR 本文を改変せず、未決の設計を新たに採択・撤回するものではありません。

| 記録 | 後続決定・実装状況の読み方 |
|---|---|
| 0001 | `fan.race` の名前・時計引数・計測コストの範囲は [0028](./0028-fan-selection-names-and-cost-contract.md) の採択済み決定を参照。時間単位自体の決定は保持します。 |
| 0002・0003・0012 | 明示的な伝搬は [0008](./0008-explicit-propagation-only.md)、型付きエラーと lambda の合流は [0012](./0012-typed-error-refinement-in-the-marker.md)・[0021](./0021-lambda-failure-channel-is-the-join-of-its-bangs.md)。0003 の厳格な `CustomE → String` 拒否と実装の差は 0021 D5・Falsifier 3 に記録されたままで、この索引では解決しません。 |
| 0004 | `result.context` の記述は D2 の却下と Alternatives 7 を併読してください。現行の公開関数は [result](../stdlib/result.md) で確認できます。 |
| 0012・0021 | 冒頭の実装前の説明だけで未着手と判断しないでください。型付きマーカーと callback の伝搬は [typed_error_callback_channel_test.almd](../../spec/lang/typed_error_callback_channel_test.almd) などで検証されています。 |
| 0020・0023 | 0020 §5.3 の export 形は [0023](./0023-wasm-http-over-wasi-http.md) が置き換えます。本文の後日の実装注記と [Wasm build 経路](../../src/cli/build_wasm.rs) を併読してください。serve export の実装を、HTTP client の全経路や host-op 廃止の完了と同一視しないでください。 |
| 0025・0026 | 0025 §2.4 の `process` / `Env` 分類は 0026 D2 の後日の実装注記と [effect category 定義](../../crates/almide-ir/src/effect.rs) を参照。0026 の冒頭の「fixpoint 以外未実装」は後日の追記より前の状態です。 |
| 0026 の外部関数境界への参照 | 最終追記の「ADR-0027 §5」は参照先未解決です。[0027](./0027-effect-functions-are-inspected-in-a-fixed-host-world.md) は検査ハーネスの決定であり、外部関数境界の根拠には使えません。代わりの規範をこの索引で推定しません。 |
| 0029 | Status と Open の 2026-10-18 の裁定を参照。冒頭に残る「questions … still need a ruling」は裁定前の説明です。却下された test-level 属性案は、別の現行 ADR ではなく本文の却下案として残っています。 |
| 0043・0044 | 両 ADR が述べるモジュール `wasmhost` と `linux`（`http.start_to`、`fs.preopen_read` / `fs.preopen_write` を含む）は 2026-12-12 に標準ライブラリから外され、パッケージとして戻ります。外す前の状態はブランチ `archive/wasmhost-in-stdlib` にあります。`@targets` の `linux` と capability `System` は残ります。 |

番号 0013 は異なる 2 記録に使われています。既存リンクを保つためリネームせず、下の索引ではタイトルで区別します。

## Index

| # | Title | Status | Date |
|---|---|---|---|
| [0001](./0001-deterministic-time-units.md) | Deterministic budgets are written in time units | Accepted | 2026-08-01 |
| [0002](./0002-fallibility-effect-orthogonal.md) | Fallibility and effect are orthogonal axes; `-> T!` marks pure-fallible | Accepted (amended 2026-09-24: effect implies fallible, §D6) | 2026-08-05 |
| [0003](./0003-error-type-conversion-at-propagation.md) | Error-type conversion at propagation points — lossy conversion must be spelled | Accepted | 2026-08-05 |
| [0004](./0004-error-branchability-doctrine.md) | Error branchability — String stays terminal; doctrine, lint, and context instead of tags | Accepted | 2026-08-05 |
| [0005](./0005-operators-desugar-to-stdlib.md) | Value-level operators are desugarings of named stdlib functions | Accepted | 2026-08-05 |
| [0006](./0006-fallibility-polymorphic-hofs.md) | One-bit fallibility polymorphism for HOFs; the try_* family is dissolved | Accepted (amended 2026-09-27: E flows from the callback, D4 withdrawn — ADR-0021) | 2026-08-05 |
| [0007](./0007-partition-replaces-collect.md) | result.collect is removed; partition is the substance for all-errors collection | Accepted | 2026-08-05 |
| [0008](./0008-explicit-propagation-only.md) | Propagation is always explicit — auto-? abolished, `!` only, Result is must-use | Accepted | 2026-08-05 |
| [0009](./0009-fn-type-quadrant-transparency.md) | Function types complete the capability quadrant; fn params are transparent by default | Accepted | 2026-08-06 |
| [0010](./0010-option-type-shorthand.md) | T? is general Option shorthand — every type position, atom-tight binding, fmt-normalized | Accepted | 2026-08-06 |
| [0011](./0011-execution-substrate-is-a-free-variable.md) | The execution substrate is a free variable — and one arm's output is the last hole in the determinism claim | Proposed (amended 2026-10-04: wasm compute parallelism is per instance, memory never shared, §D2a) | 2026-08-07 |
| [0012](./0012-typed-error-refinement-in-the-marker.md) | Error-surface end state — refinement stays in the marker (`T!E`), erasure stays the default | Accepted (D4-4 replaced by ADR-0021) | 2026-08-11 |
| [0013](./0013-corpus-stays-id-keyed.md) | The conformance corpus stays contract-ID-keyed; semantic reorganization rejected, naming discipline gated | Accepted | 2026-08-20 |
| [0013 (String)](./0013-string-shared-immutable-buffer.md) | String becomes a shared immutable buffer; mutating operations use copy-on-write | Accepted | 2026-09-04 |
| [0014](./0014-expectations-are-derived.md) | Pinned expectations are machine-derived or absent — never hand-maintained | Accepted | 2026-08-20 |
| [0015](./0015-reference-evaluator-is-fresh-source-level-python.md) | The reference evaluator is a fresh, source-level, judge-owned evaluator behind a black-box protocol — seeded by λ_almd, ratcheted by an abstain ledger (amended: Rust) | Accepted | 2026-08-21 |
| [0016](./0016-numeric-determinism-is-normative.md) | Numeric determinism is one normative family, written once — not a property the targets happen to share | Accepted | 2026-08-21 |
| [0017](./0017-flight-profile-is-a-normative-subset.md) | The bounded profile (née flight profile) is a normative subset of the language, specified here before any checker enforces it (amended at adjudication: `@bounded`, chapter `bounded.md`, prefix `B`) | Accepted | 2026-08-21 |
| [0019](./0019-suppression-is-announced-dated-reasoned-acknowledged.md) | Suppression is announced, dated, reasoned and acknowledged — its shape is fixed before the construct exists | Accepted | 2026-09-22 |
| [0020](./0020-http-serving-and-handler-state.md) | A served handler cannot reach a `var`; state lives in a host-independent KV store; the app is a value and every host is a thin shell | Accepted (§5.3 export shape superseded by ADR-0023) | 2026-09-27 |
| [0021](./0021-lambda-failure-channel-is-the-join-of-its-bangs.md) | A lambda's failure channel carries the error type its `!`s agree on — contextual type first, then the join, String as the top | Accepted | 2026-09-27 |
| [0022](./0022-output-and-abort-builtins-are-admissible-in-a-pure-fn.md) | The output and abort builtins are admissible in a pure fn — writes and aborts, never reads, and they do not make the caller effectful | Accepted | 2026-09-27 |
| [0023](./0023-wasm-http-over-wasi-http.md) | Wasm HTTP is `wasi:http@0.3` — a program that uses HTTP builds as a p3 component, the embedded host serves the same imports, and no host serves a custom HTTP op | Accepted | 2026-09-28 |
| [0024](./0024-fan-effect-callbacks-run-concurrently-as-if-sequential.md) | `fan` runs effect callbacks concurrently on every target, as if sequential — `fan.map` runs every element, the compiler picks the substrate, and no concurrency concept reaches the writer | Accepted | 2026-09-30 |
| [0025](./0025-wasm-process-is-a-private-host-capability.md) | Wasm `process` is a private host capability — `almide:process/spawn`, shipped only when the op set names it, refused at load by a stock host, bounded by `[permissions] proc` | Accepted | 2026-10-03 |
| [0026](./0026-effect-categories-ride-the-transparent-fn-type.md) | Effect categories ride the transparent fn type — sets flow through callbacks unannotated, a two-level hierarchy, and inferred ⊆ manifest ⊆ host is one chain | Accepted (D1–D4; D2's `Abort` amended by ADR-0041 D8, 2026-12-06) | 2026-10-03 |
| [0027](./0027-effect-functions-are-inspected-in-a-fixed-host-world.md) | Effect functions are inspected in a fixed host world — a seeded sandbox, property verdicts for what the host decides, and loopback fixtures for the network | Accepted (D1–D8, 2026-10-17) | 2026-10-17 |
| [0028](./0028-fan-selection-names-and-cost-contract.md) | Replace `fan.any` with `??` / `list.find_map`; rename `fan.race` to `fan.min` with a required clock; scope cost to a meter version | Accepted | 2026-10-18 |
| [0029](./0029-assert-aborts-runs-its-closure-in-a-child.md) | `testing.assert_aborts(expected, closure)` runs only its closure, in a child process or a fresh instance — the closure captures nothing, every abort counts, and `testing.assert_throws` leaves at dialect epoch 14 | Accepted (2026-10-18) | 2026-10-17 |
| [0030](./0030-compile-cost-is-a-contract.md) | Compile cost is a contract — every phase has a counted budget, the source cannot raise it, and exceeding it is a defined diagnostic | Accepted | 2026-10-24 |
| [0031](./0031-raw-pointers-carry-provenance.md) | A pointer the program can read through carries its provenance — `RawPtr` splits into an opaque `Handle` and a bounds-checked `Region`, and a foreign pointer is a `Region` only where its `@extern` states the length | Accepted | 2026-10-27 |
| [0032](./0032-a-response-content-type-is-its-body-type.md) | A response's Content-Type is its body's type — `Body` gives each body type its media type, header writes cannot name Content-Type, and a script-capable type is built only by its safe module | Accepted | 2026-10-29 |
| [0034](./0034-a-slot-credit-moves-under-a-runtime-uniqueness-test.md) | A slot's credit may move out under a runtime uniqueness test — the take-or-retain site joins both arms at one ownership state, so the code after it is emitted and witnessed once | Accepted (implemented for `list.map`, `flat_map`, `filter_map`, `filter`, `fold`, `for` and `match` on a dying `let` or an owned parameter, with variables handed over at their last read) | 2026-11-15 |
| [0035](./0035-a-dependency-is-a-typed-identity-and-a-hashed-tree.md) | A dependency source is read once into a typed value — trust and the fetch derive from it, no process starts but one typed ssh launcher, the content is a tree of regular files, and the lock holds a tree hash checked on every use | Accepted (design) | 2026-11-19 |
| [0036](./0036-every-route-reaches-code-through-one-admission-stage.md) | Every route reaches code through one admission stage — `admit(route, target, artifact)` in almide-driver runs every pass/refuse gate, and only what it returns can be run, written or published | Accepted (design; not implemented) | 2026-11-19 |
| [0039](./0039-a-collection-key-equates-every-nan-and-both-zeros.md) | A collection key equates every NaN with every NaN and -0.0 with 0.0 — Set membership and Map lookup use a total key equality applied through nested components, while `==`, the list equality family and orderings stay IEEE | Accepted | 2026-11-24 |
| [0040](./0040-a-key-value-store-is-bounded-owned-and-typed-by-what-it-holds.md) | A key-value store is bounded, owned by the package that names it, and typed by what it holds — every write is held to its handle's limits, a store's name is a literal scoped to the calling package, a write after a read of the same key is refused at check time, an update holds its key for a bounded time, and secrets live in a store of their own type | Accepted | 2026-12-02 |
| [0041](./0041-a-dependency-with-no-grant-reaches-nothing.md) | A dependency with no grant of its own reaches nothing, and a category that has a place is granted with its place — where a project writes `[permissions]`, what is not written is not allowed | Proposed (D1–D3 ruled 2026-12-05, D4–D17 2026-12-06, D8 amending ADR-0026 D2, D12 and D14 on a condition measured before they are implemented; the rulings are the design of a first implementation and are put again once it has been used; eight questions wait for that) | 2026-12-05 |
| [0042](./0042-a-wasm-artifact-states-the-permissions-its-build-checked.md) | A wasm artifact states the permissions its build checked, in one custom section — `almide.permissions`, JSON format 1, written only when the `[permissions]` gate passed | Proposed | 2026-12-08 |
| [0043](./0043-a-program-hosts-wasm-through-the-stdlib.md) | A program hosts wasm through the standard library, its policy written as Almide functions — a module on the wasmtime Almide already carries; the hooks are called as `http.serve` calls its handler | Superseded by [ADR-0046](./0046-the-safety-level-does-not-depend-on-who-wrote-the-code.md) | 2026-12-09 |
| [0044](./0044-a-linux-only-module-and-the-linux-target.md) | What only the Linux kernel has is a module named for it, declared on a target named for it — `@targets(linux)`, the module `linux` for a system's first process, a workload started and never forked, and the capability `System` | Proposed; the module `linux` superseded by [ADR-0046](./0046-the-safety-level-does-not-depend-on-who-wrote-the-code.md) | 2026-12-10 |
| [0045](./0045-a-first-fetch-is-checked-against-the-lock-of-the-package-that-requires-it.md) | A first fetch is checked against the lock of the package that requires it — the hash comes from the `almide.lock` a dependency publishes, never from `almide.toml`; locks must agree on a tag, and what cannot be checked is marked in the lock | Accepted | 2026-12-11 |
| [0046](./0046-the-safety-level-does-not-depend-on-who-wrote-the-code.md) | The safety level does not depend on who wrote the code — two layers, the standard SDK and every other package, held to the same rules and evidence bound to a hash; the standard SDK's privileges are opened or removed, and a CI gate counts the branches on "is this the stdlib" | Accepted 2026-12-13 (D3 ruled 2026-12-13) | 2026-12-12 |
| [0047](./0047-a-direct-dependency-is-checked-against-a-ledger-bundled-with-the-compiler.md) | A direct dependency is checked against a ledger bundled with the compiler — `(source, tag, tree hash)` rows for the almide packages; a tag has one content; what is outside the ledger is named, counted and refused under `--profile critical` | Accepted | 2026-12-12 |
| [0048](./0048-a-package-names-its-own-repository.md) | A package names its own repository, and no check is particular to one host — a dependency whose `[package] repository` names another repository than its source is refused, on every host alike; the compiler asks no host anything beyond git, and a name taken again is left to a public log of contents | Accepted |
| [0049](./0049-a-public-log-of-contents-written-on-first-fetch.md) | A public log of contents, written when a version is first fetched — Go's checksum database in shape: one `(repository, tag, tree hash)` line written by the log on first lookup and checkable by anyone; the writer runs on Nautra without the signing key, the reading side is static files under `sum.almide.org` | Proposed | 2026-12-14 |
| [0050](./0050-a-value-a-statement-throws-away-is-a-check-error.md) | A value a statement throws away is a check error, unless the call's declaration says the call is for its effect (`effect` or a `mut` parameter) | Accepted | 2026-12-14 |
| [0051](./0051-a-program-states-its-own-laws-and-an-edit-that-breaks-one-does-not-check.md) | A program states its own laws, and an edit that breaks one does not check — the writer states a law and never proves it; the level (refuted / tested / proved) is computed; the text and level of every law are locked in `almide.lock` | Proposed | 2026-12-18 |
| [0052](./0052-a-function-a-handler-calls-is-inspected-inside-the-server-that-calls-the-handler.md) | A function a handler calls is inspected inside the server that calls the handler — every handler of the served inspection opens with it, under the `ServeLimits` fields it needs; a later such function is a row of `HANDLER_SIDE`, not a new design | Proposed | 2026-12-22 |
