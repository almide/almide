# Almide Roadmap

> Auto-generated from directory structure. Run `bash docs/roadmap/generate-readme.sh > docs/roadmap/README.md` to update.
>
> [GRAND_PLAN.md](GRAND_PLAN.md) — 5-phase strategy
> [ROAD_TO_1_0.md](ROAD_TO_1_0.md) — 0.41 → 0.99 version ladder

## Active

103 items

| Item | Description |
|------|-------------|
| [ADR-0013: native String as a shared buffer — implementation](active/adr-0013-string-sharing.md) |  |
| [AlmidePerceusBelt](active/almide-perceus-belt.md) | Historical Perceus belt design, retired emission type-state and scoped proof evidence |
| [全軸制覇への突破点 — アリーナと近隣比較から導いた設計指針](active/arena-breakthroughs.md) | 全軸制覇への突破点台帳 — 近隣アリーナの実測と 18 近隣コンパイラの機構読みから、どの軸で負けていて何を突破すれば世界一かを、勝利条件・ゲート・順序つきで固定する |
| [Async Inception — logical time as the language's time base](active/async-inception.md) | The async inception: thesis, grammar, semantics, proofs, claim and plan in one charter |
| [The 2026 Async Claim — audit and the runaway plan](active/async-world-claim.md) | Audit of the best-async-of-2026 claim: the axis, the rivals, the five runaway moves |
| [Behavioral Contract — 改変保存と批准性質を区別する設計案](active/behavioral-contract.md) | Behavioral evidence proposal: distinguish prior-version preservation and human-approved properties from scoped compiler/runtime claims |
| [`Buf` のまま、置き場所を処理系に任せる](active/buf-placement.md) | Large byte buffers stay Buf: the implementation places them (untouched pages, growth in place, a second wasm memory, 64-bit), the language adds nothing |
| [Build Speed: Runtime rlib + Hot-Fn Inlining](active/build-speed-runtime-rlib.md) | Runtime rlib build path: current fat-LTO release linking and the historical inlining experiment |
| [Camp-4, generalised: make heap-result `match` total instead of recognised](active/camp4-general-heap-match.md) | Make heap-result match total rather than recognised, in lowering only |
| [Certificate Format v1 — design](active/certificate-format-v1.md) | The per-function ownership-certificate format — the i/a/d/m alphabet, call/branch/closure extensions, and which bricks have shipped |
| [Certification-Grade Hardening — 認証級への硬化](active/certification-grade.md) | Certification-grade hardening — adopt the mechanisms of DO-178C / ISO 26262 / IEC 61508 (spec, traceability, coverage, tool qualification, dossier) for the machine-written-software trust layer |
| [CI critical path: measured baseline, peer survey and the ranked plan (2026-09-21)](active/ci-critical-path.md) |  |
| [CI Warnings Cleanup](active/ci-warnings-cleanup.md) | Standing ledger of compiler warnings CI tolerates, and the plan to drive each class to zero |
| [Closure cross-target completeness](active/closure-cross-target-completeness.md) | Historical closure sweeps, later architecture context and evidence limits |
| [Codegen traversal totality](active/codegen-traversal-totality.md) | Traversal-totality design with implemented fold/lint foundations and their limited coverage |
| [Completeness by Construction](active/completeness-by-construction.md) | Design note: borrowing Perceus / borrow-checker style mechanical completeness guarantees for Almide's own passes |
| [Concurrency stance: deterministic data-parallelism](active/concurrency-stance.md) | The concurrency model decision and the fan-family fixes it settles |
| [Continuous improvement ledger](active/continuous-improvement.md) |  |
| [Correctness Guarantee Gaps](active/correctness-guarantee-gaps.md) | Which layers of the well-typed-source-to-correct-binary chain still lack a mechanical or mathematical proof |
| [Cross-Target Completeness (the Lid)](active/cross-target-completeness.md) | Historical cross-target drain strategy, dated catalogue and limits of differential evidence |
| [依存を確かめて入れる言語 — 残る信頼を数えて出す](active/dependencies-checked-not-trusted.md) | Charter for dependencies that are checked rather than trusted: the stance (nothing a program is built from enters, is swapped, grows or ages in silence, and what stays trusted is counted per program), five promises, a measurement of where other package tools stop, twelve rows with gates, and the decisions still open |
| [The Determinism / Purity Belt](active/determinism-belt.md) | Historical determinism belt design, retired type-state boundary and current evidence limits |
| [Deterministic Bounds — legalising a bound on computation under byte-identity](active/deterministic-bounds.md) | Legalising fan.timeout under byte-identity — fuel, deterministic allocation, winner order, effect isolation |
| [edit-locality theory — the theorem Almide exists to prove](active/edit-locality-theory.md) | Turn bounded edit blast radius from design instinct into a proven theorem |
| [Effect inspection harness](active/effect-inspection-harness.md) |  |
| [Capability-Based Effect System](active/effect-system-capability.md) | Capability-based effect system for sandboxed AI agent containers |
| [Blueprint — making the ~27 effectful / raw-pointer stdlib fns FUNCTIONAL in v1](active/effectful-27-blueprint.md) | Historical effect/raw-pointer blueprint; byte-tested tiers are not universal semantic proofs |
| [Execution Inception — as-if 規則を、並行と target の向こうまで完成させる](active/execution-inception.md) | August execution-substrate investigation and original plan, with current ADR and component-host pointers |
| [Fan v2 — reference examples](active/fan-v2-examples.md) | Reference examples for the fan v2 surface: every head, edge semantics, diagnostics |
| [Fan v2 — execution-policy design and migration record](active/fan-v2.md) | Fan v2 design and migration history; current selection surface follows ADR-0028 and SPEC |
| [Flight Evidence Gaps — 実地監査所見台帳](active/flight-evidence-gaps.md) | Hands-on internal audit findings (2026-07-03) — the measured distance between DAL-A philosophy and DAL-A evidence, as 7 findings with corrective work items and acceptance criteria |
| [Flight-grade: the organization and track-record rungs](active/flight-organization.md) | Flight-grade sections B and C: legal entity, engagement, funding, customer |
| [Flight Profile — 航空品質への接地分析と2つのキーストーン](active/flight-profile.md) | DO-178C flight-grade gap analysis: 6 pillars status + 2 engineering keystones |
| [Flight Qualification — DO-178C/DO-330/DO-333 マッピング + 資格化キット(G-F5 + G-F6)](active/flight-qualification.md) | Proposed qualification-evidence mapping and kit design; no accepted regulatory credit or qualified tool established by this document |
| [Flight Reference App — PID 制御則カーネル + make verify + receipt(G-F4)](active/flight-reference-app.md) | Flight gate G-F4 — the reference application (a fixed-point Q16.16 PID control-law kernel over a counted sim loop) that passes `make verify` end-to-end, the 7-stage verify pipeline (exist vs gated on keystones), the receipt it emits (C-SAFE/C-PROVEN green, C-WCET/C-FAITHFUL pending), and the de-risking order (Slice 0 scalar-no-print green now → Slice 1 print=G-F0 frontier → Slice 2 keystone-あ unlocks C-WCET → Slice 3 keystone-い unlocks Ferrocene). |
| [Flight Keystone (い) — v1 MIR → Rust → Ferrocene(忠実性束縛)](active/flight-rust-ferrocene.md) | Native renderer and proposed Ferrocene qualification path; abstract RC lemmas do not prove Almide-to-Rust translation |
| [Almide Flight Profile — original subset proposal](active/flight-subset-spec.md) | Original flight-subset proposal; normative bounded-profile authority is ALS §B, not the historical @flight sketch |
| [Flight Keystone (あ) — proposed counted loops and allocation bounds](active/flight-wcet-loops.md) | Proposed counted-loop witnesses and allocation-count bounds; target-specific physical WCET remains a separate obligation |
| [Fuzz Findings Triage: Re-green the Nightly Differential Gate](active/fuzz-findings-triage.md) | Historical nightly differential-fuzz triage, preserving findings, fixes and retracted hypotheses |
| [Integer literal domain — cross-language survey and Almide's target](active/integer-literal-domain.md) | How other languages range-check integer literals, and where Almide should land |
| [StringInterp is NOT special syntax — desugar it to `concat + to_string(part)`](active/interp-is-desugar-to-tostring.md) | Historical interpolation desugaring decision and its scoped correctness rationale |
| [Open-issue inventory, 2026-09-21 — 78 issues under one header](active/issue-inventory-2026-09-21.md) |  |
| [Issue Ledger Burn-down — 完全性キャンペーンの残量計](active/issue-ledger-burndown.md) | The issue-ledger burn-down gauge: keeping the open-issue count an honest measure of remaining work |
| [#1437: the lifted carrier's ABI — declaration-driven, one readable layout](active/lifted-carrier-abi.md) | #1437: one declaration-driven carrier layout instead of producer drift |
| [LLM-first Language](active/llm-first-language.md) | Plan to make Almide the language LLMs write most accurately, measured by dojo MSR |
| [Logical-Time Async — the async grammar design](active/logical-time-async.md) | The async grammar: fuel as the logical clock, deterministic race, oracle tier |
| [Logical-Time Async — the implementation blueprint](active/logical-time-implementation.md) | Implementation blueprint: Op::Charge, fuel ABI, metered clones, race lowering, gates |
| [Logical-Time Async — the proof ledger](active/logical-time-proofs.md) | Proof ledger for the logical-time async semantics: theorems, Lean core, model gate |
| [Map / Set data-structure roadmap](active/map-data-structure-roadmap.md) | Map / Set data-structure roadmap, including the rejected seq-in-entry design and why it was wrong |
| [Reviving the monkey regression suite: what `spec/` actually is](active/mir-caps-call-count-breach.md) | August 2026 monkey-suite caps-accounting diagnosis, recovered public provenance and pending current reproduction |
| [Mission-critical attack list](active/mission-critical-attack-list.md) | Tiered list making Almide defensibly usable in mission-critical domains |
| [native: nested ctor/literal pattern at a Box'd (recursive-variant) field](active/native-boxed-pattern-lowering.md) | Historical nested boxed-pattern diagnosis; implemented native lowering and regression pointers |
| [Native Trust Spine — Perceus as the single memory model (#764)](active/native-trust-spine.md) | Routing almide build --target rust through the same v1 Perceus MIR as wasm, so one memory model serves both legs |
| [net unix sockets and shm on the embedded wasm lane (interim ops 104..=116)](active/net-unix-shm-embedded.md) | Interim embedded host ops 104..=116 for net's Unix-domain sockets and shared-memory files, and their retirement at ADR-0023 step 7 |
| [Outside-Review Audit 2026-07 — 証拠層の負債バーンダウン](active/outside-review-audit-2026-07.md) | The 2026-07-27 five-lens outside-reviewer audit — the evidence layer lagged the v0→v1 transition and the honesty gradient inverted (internal docs honest, outward claims false); the layered burn-down to "zero false claims, every gate real" with issue links #913-#932 |
| [Playground UI Revamp](active/playground-revamp.md) | Playground UI revamp: file tabs, share URLs, TS-style example gallery |
| [Post-0.29 Improvement Sweep](active/post-0.29-improvement-sweep.md) | Post-0.29.0 improvement sweep — every open gap issue-ized and ordered, from face-fixes to the v0 wasm retirement |
| [Protocols: declared conformance + opt-in `any P`](active/protocol-any-existentials.md) | Declared conformance + opt-in `any P` existentials — take Go's interface-value ergonomics without its implicit-satisfaction and nil-interface traps; the one Swift idea worth stealing, none of the rest |
| [Receipt Logic — 受領書の論理](active/receipt-logic.md) | Formal foundation for the trust layer — receipt logic: claim types, threat model, trust bases, falsification procedures, completeness relative to use-case |
| [reconciliation follow-up — v0.28.0 で見送った develop 側の残件](active/reconciliation-followup.md) | v0.28.0 reconciliation follow-up: deferred develop commits for 0.28.1 |
| [暗号を差し替えられる言語 — 移行を方言の版上げにする](active/replaceable-cryptography.md) | Charter for replaceable cryptography: the stance (the language holds the opinion on what is safe now and moves it with the dialect epoch, without silent change or silent breakage), what a language can cover when algorithms age, the state measured on 2026-12-05, eight rows with now / end state / gate, the fourteen decisions taken on 2026-12-06, and the order of work |
| [result-family-from-type — layout is a function of the type, names only choose code](active/result-family-from-type.md) | Derive call-result layout from the type, not from module/func name tables |
| [Return-op eradication: one desugar for `!`, position zoo deleted](active/return-op-eradication.md) | One desugar for the ! operator, deleting the per-position return-op zoo |
| [rot-eradication — the decay map and its reference-backed cures](active/rot-eradication.md) | The decay map of compiler rot and its reference-backed cures |
| [Security by construction](active/security-by-construction.md) | Security class ledger and recorded controls, with explicit remaining gaps and claim scope |
| [Self-host linking v2 — link the mono instances, retire the twin matrix](active/selfhost-link-v2.md) | Self-host linking v2 — retire the shim registry's per-type twins by linking the monomorphized generic bodies the renderer already produces |
| [Shell scripting stance: structured pipelines, no interactive shell](active/shell-scripting-surface.md) | Take Nushell's data model for scripts; do not build an interactive shell |
| [人が読まずに出荷できる — 2 つの目標と数え方](active/ship-without-reading.md) | Goal sheet: the two end goals (a model writes it right; a proven check covers what ships), how each is counted, the baseline measured 2026-11-22/23, milestones and guards |
| [Stdlib redesign (three layers)](active/stdlib-redesign.md) | Three-layer redesign of the standard library against nine languages — rules, category list, per-module role tables, a verdict for every public function, and the issues the adopted proposals became |
| [Test-surface 25× — the road to reference-compiler scale](active/test-surface-25x.md) | Grow the committed test surface 25x toward reference-compiler scale |
| [Ticks interface audit — is the demanded API shape different?](active/ticks-interface-audit.md) | Audit of ticks against timeout-shaped APIs: the unwritable-number problem, three fixes |
| [Trust Layer — 機械が書くソフトウェアの信頼層](active/trust-layer.md) | Category strategy — winning "the trust layer for machine-written software": MWS Trust Levels, receipts, critical path |
| [Type Where Constraints](active/type-where-constraints.md) | Proposed where-clause syntax and type-definition constraints beyond existing inline generic bounds |
| [v0 wasm codegen: Try/Unwrap/Fan early-return heap leak](active/v0-unwrap-early-return-leak.md) | The retired v0 wasm emitter's Try/Unwrap/Fan early-return heap leak, kept as the historical record of the class |
| [GOAL PROMPT — finish ADT brick 5 (heap-field bind + recursive drop) to the #1 lever](active/v1-adt-brick5-goal.md) | Historical ADT brick-5 goal prompt, completed recursive drop and retained rejected attempts |
| [v1 ① — custom ADT (variant) as a first-class value](active/v1-adt-value-model.md) | Custom ADTs (variants) as first-class values in the v1 value model |
| [V1 Backlog — trust spine の残件一覧（優先度付き）](active/v1-backlog.md) | The v1 trust-spine backlog — soundness, drop completeness, self-host surface, walls |
| [v1 Bolt Backlog(AI-DLC 管理)](active/v1-bolt-backlog.md) | AI-DLC Bolt backlog for the v1 climb — the camps/steps roadmap expressed as intent-driven, time-boxed Bolts (each with intent / Definition-of-Done / gate / deps / status). The construction guardrails are the goal-prompt discipline; each Bolt's exit gate is independent review (reviewer agent + Trust Spine CI + unbiased dual-oracle corpus); humans (Mob) decide at the marked forks. Tracks "あと何 Bolt" to each summit. |
| [v1 → develop Reflow Strategy](active/v1-develop-reflow.md) | Historical July 2026 proposal for integrating develop-v1; not a pending execution request |
| [v1 heap-result `if`/`match` execution — design (DE-RISKED: no Coq change)](active/v1-heap-result-control-flow.md) | Historical first heap-result control-flow slice and later lowering context |
| [v1 join completeness + linear checkers](active/v1-join-completeness.md) | Kill continuation duplication via bind-position joins, and make the proven checkers linear in witness size |
| [v1 KGI / KPI スコアボード](active/v1-kgi-kpi.md) | Historical June 2026 KGI/KPI scoreboard; targets distinguished from measured or proven results |
| [v1 heap-loop-carried ownership — option C (cert-spine extension), the COMPLETENESS fix](active/v1-loop-ownership-cert.md) | Loop-carried heap ownership as a certificate-spine extension — the completeness fix, not a special case |
| [Almide v1: MIR を唯一の真とする単一意味論アーキテクチャ](active/v1-mir-architecture.md) | The single-semantics architecture: ownership and layout are decided once in MIR, and renderers only replay the decision |
| [Org byte-verification — every repo's own vectors on both targets](active/v1-org-byte-verification.md) | Org-wide v0==wasm byte-verification sweep and the wasm bug classes it flushed out |
| [v1 — the parser-TCO lever (the real "heap-result-expr" cross-repo lever)](active/v1-parser-tco-lever.md) | The parser-TCO lever — the cross-repo heap-result-expression unlock |
| [Almide v1 Phase 1: MIR コア + 二レンダラ — 実装設計](active/v1-phase1-mir-core.md) | Historical MIR Phase 1 implementation design and the distinction between IR and MIR oracles |
| [v1 Proof Architecture — 構想(着地形)](active/v1-proof-architecture.md) | Proposed terminal-state proof architecture; current implementation and trusted base remain separately scoped |
| [v1 Proof Spine — #31 progress (全V / leak-freedom / 推移的caps / 抽出穴)](active/v1-proof-spine-progress.md) | v1 proof-spine progress — what of task #31 (全V / leak-freedom / 推移的caps / 抽出穴) is PROVEN vs the honest remaining. Records the CapabilityReach.v transitive-caps theorem (2026-06-21). |
| [v1 — records feature: svg FULL CONQUEST (goal prompt)](active/v1-records-svg.md) | Historical records/svg campaign, final measured outcome and native-fallback exception |
| [v1 リリース路線 — 段階リリース計画](active/v1-release-path.md) | Historical July 2026 release-path decision with correction of zero-risk and qualification overclaims |
| [v1 stdlib self-host — the machinery phase (Option / List-building / closures)](active/v1-selfhost-machinery.md) | Historical early self-host machinery campaign; later closure/drop work and remaining linking proposal |
| [v1 self-host print floor — the ③ observability keystone](active/v1-selfhost-print-floor.md) | The self-hosted print floor, the observability keystone the rest of the self-host rests on |
| [v1 trust-spine correctness holes (adversarial sweep 2026-06-27)](active/v1-spine-correctness-holes.md) | Adversarial sweep of the v1 trust spine (2026-06-27) and the correctness holes it surfaced |
| [v1 System Map — 全体像(mermaid)](active/v1-system-map.md) | Intended v1 assurance architecture and historical maturity diagrams, not a completed trust-chain certificate |
| [v1 TCO — self-recursive tail calls → scalar-state loop (the yaml parser keystone)](active/v1-tco-self-recursion.md) | Self-recursive tail calls to a scalar-state loop — the yaml-parser keystone |
| [V1 → V0 Parity — the completion plan](active/v1-v0-parity.md) | Historical incumbent-v0 parity plan with explicit limits on tested and witnessed guarantees |
| [v1 dynamic Value model — the yaml keystone (path A: self-host + ONE trusted recursive-drop routine)](active/v1-value-model.md) | The dynamic Value model: self-host plus one trusted recursive-drop routine |
| [柱C extension: bring Value rc into the certified region](active/value-rc-cert.md) | Bringing Value reference counting inside the certified region |
| [WASM Reference-Count Frees: the Ownership-Discipline Drain](active/wasm-frees-ownership-discipline.md) | Draining the reference-count frees backlog by making the ownership discipline mechanical |
| [WASM 所有権 emit 層の機械化 (Perceus drift の構造的封じ込め)](active/wasm-ownership-emit-mechanization.md) | Ownership-emit incident history and the implemented measurement infrastructure |
| [WASM Platform Frontier — beyond core Wasm 3.0](active/wasm-platform-frontier.md) | Historical platform survey with current core/component/embedded route pointers |
| [The gate language boundary](active/zero-committed-shell.md) | Which gates belong in Almide and which stay bash, and how the line is held |

## On Hold

32 items

| Item | Description |
|------|-------------|
| [Almide-to-Almide FFI via almide-lander](on-hold/almide-to-almide-ffi.md) | Use almide-lander to call compiled Almide libraries from Almide via shared library FFI |
| [Almide UI — Reactive Web Framework as Almide Library](on-hold/almide-ui.md) | SolidJS-like reactive UI framework built as a pure Almide library |
| [API Diff & Automatic Versioning](on-hold/api-diff-auto-versioning.md) | Package-facing API diff and version advice beyond the shipped stdlib interface gate |
| [LLM Benchmark: Next Phase](on-hold/benchmark-next-phase.md) | LLM benchmark Phase 2-3: cross-language comparison, harder problems, publication |
| [Compile-Time Contracts](on-hold/compile-time-contracts.md) | Compile-time preconditions and type invariants via where clauses |
| [Externalize `try:` Snippets from Rust Literals](on-hold/diagnostic-snippet-externalization.md) | Remaining migration of diagnostic repair snippets from Rust literals to checked source templates |
| [Flow[T] — Lazy Streaming Sequences](on-hold/flow-design.md) | Flow[T] lazy streaming sequences with flow.* namespace aligned with list.* verbs |
| [Flow[T] — User Specification (Draft)](on-hold/flow-spec-draft.md) | Draft user-facing spec for Flow[T] — to be promoted to docs/specs/flow.md after Phase 1 |
| [GPU Compute — Matrix Type and Compiler-Driven GPU Execution](on-hold/gpu-compute.md) | Matrix primitive type with compiler-driven CPU/GPU execution |
| [IR Optimization Tier 2](on-hold/ir-optimization-tier2.md) | CSE and inlining passes for cross-target IR optimization |
| [law ブロック実験 — C-ASSERTED を測ってみた記録 (2026-09-27)](on-hold/law-blocks-experiment.md) | C-ASSERTED の最初の実地測定。law ブロック(全入力で成り立つ性質)を LLM に読ませた MSR 実験、同じ law を Lean の自動タクティクだけで何本閉じられるかの実験、関数ごとに law を書けば数学の作法なしで証明が組み上がるかの実験。数字・発見・Lean 相当に足りないもの・次の一手。 |
| [law 証明層 — 設計 (draft, 2026-09-28)](on-hold/law-proofs-design.md) | 関数ごとの law を Lean をカーネルにして証明する層の設計。純粋な断片の自動翻訳、proved / tested / refuted の算出、Int の折り返しと剰余の意味、停止性、翻訳の信頼の鎖、Lean の利用条件(ライセンス・商標)、段階計画。 |
| [LLM Integration](on-hold/llm-integration.md) | Built-in LLM commands for library generation, auto-fix, and code explanation |
| [LSP Code Actions — Remaining Refactorings](on-hold/lsp-code-actions.md) | Remaining generated refactorings and import-management coverage beyond shipped diagnostic quickfixes |
| [Tiny ML Inference Runtime](on-hold/ml-inference.md) | Tiny ML inference runtime using compile-time model specialization |
| [MLIR Backend + Egg Rewrite Engine](on-hold/mlir-backend-adoption.md) | Stage 2 progressive lowering — dialect walker passes all 227 spec tests |
| [Central Package Registry](on-hold/package-registry.md) | Central package publishing, ownership and provenance beyond the existing git-based package system |
| [Dependency Version Constraints](on-hold/package-version-resolution.md) | Remaining dependency-range semantics and available-version selection beyond the shipped MVS resolver |
| [Performance Research: Path to World #1](on-hold/performance-research.md) | Research plan to surpass hand-written Rust via semantic-aware optimization |
| [Porta Embedded — Sub-10KB Almide IoT Agents on WASI Hosts](on-hold/porta-embedded.md) | Proposed embedded WASI agent runtime; size and cross-host targets require hardware evidence |
| [Process composition: a pipeline is a value, running it is a separate step](on-hold/process-composition.md) | Build a command pipeline as a value and make running it one explicit step; parked until a real need appears |
| [Rainbow Bridge — Wrap External Code as Almide Packages](on-hold/rainbow-bridge.md) | Wrap external Rust/TS/Python code as native Almide packages via @extern |
| [Region-based Memory Management](on-hold/region-inference.md) | Historical v0.23.4 region work and an unimplemented full-region-inference proposal |
| [Research: Modification Survival Rate Paper](on-hold/research-modification-survival-rate-paper.md) | Academic paper measuring LLM code modification survival across languages |
| [The Rumbling — Almide OSS Rewrite Campaign](on-hold/rumbling.md) | Campaign to rewrite OSS tools in Almide to prove WASM size and LLM accuracy |
| [Secure by Design](on-hold/secure-by-design.md) | Proposed layered security model, implemented foundations, and remaining trust boundaries |
| [Shell Completions](on-hold/shell-completions.md) | almide completions subcommand for bash/zsh/fish auto-completion |
| [File-backed Snapshot Testing — On Hold](on-hold/snapshot-testing.md) | Optional file-backed snapshots beyond the shipped source-literal snapshot assertions |
| [Supervision & Actors](on-hold/supervision-and-actors.md) | Erlang-style actors, supervisors, and typed channels as stdlib modules |
| [WASM Exception Handling](on-hold/wasm-exception-handling.md) | Proposed Wasm exception lowering; upstream defaults are version- and engine-specific |
| [WASM HTTP Client](on-hold/wasm-http-client.md) | Shipped wasm HTTP client lanes and the remaining default-component transition |
| [Web Framework](on-hold/web-framework.md) | Hono-like web framework as an external package over stdlib http, with template and Codec integration |

## Done

15 items

<details>
<summary>Show all 15 archived items</summary>

| Done | Item | Description |
|------|------|-------------|
| 2026-07-23 | [Code Health: Codopsy-Driven File Splits and Function Decomposition](done/code-health-codopsy.md) | Codopsy-driven code health: split 1000+ line files, decompose cog>100 fns |
| 2026-07-15 | [Claim wording: Perceus phrasing and the byte-identity guarantee scope](done/claim-wording-perceus-byte-identity.md) | Two claim-wording fixes so the public pitch is 100% backed by measurement |
| 2026-06-02 | [Closure Codegen Cross-Target Gaps](done/closure-codegen-cross-target-gaps.md) | Cross-target (native vs wasm) closure-codegen divergences found by the adversarial differential sweep — all 8 fixed |
| 2026-06-02 | [Closure Architecture v2](done/closure-architecture-v2.md) | Closure Architecture v2 — one identity, one capture-set, lifting is lowering; separates closure REPRESENTATION from the inlining OPTIMIZATION |
| 2026-04-20 | [Variant Exhaustiveness Refinement](done/variant-exhaustiveness-refinement.md) | Non-exhaustive match suggests missing arm code; unreachable arms become hard errors |
| 2026-04-20 | [Reimpl Lint: Signature-Match Detection of Stdlib Reimplementations](done/reimpl-lint.md) | Detect user fns whose signature matches a stdlib fn, suggest delegation |
| 2026-04-19 | [Stdlib Declarative Unification — Toward a Single Source of Truth](done/stdlib-declarative-unification.md) | Drive stdlib toward a single source-of-truth: `.almd` + multi-target ABI attributes |
| 2026-04-19 | [Codegen Ideal Form](done/codegen-ideal-form.md) | WASM codegen redesign toward declarative dispatch and explicit symbol resolution |
| 2026-04-17 | [Bundled-Almide Stdlib — Ideal Form](done/bundled-almide-ideal-form.md) | Ideal form for bundled-Almide stdlib: one dispatch path, no patch-layer special cases |
| 2026-04-16 | [Bundled-Almide Dispatch for Stdlib Modules](done/bundled-almide-dispatch.md) | Let stdlib/<module>.almd extend TOML modules (codegen dispatch fix) |
| 2026-03-19 | [HKT Foundation — Phase 1-4 + Stream Fusion (All 6 Laws)](done/hkt-foundation-phase1.md) | HKT foundation phases 1-4 with type constructors and algebraic laws |
| 2026-03-19 | [Effect System — Phase 1-2](done/effect-system-phase1-2.md) | Effect inference engine with 7 categories and checker integration |
| 2026-03-11 | [Playground Repair Turn](done/playground-repair.md) | Playground AI-powered error repair and type checker integration |
| Not recorded | [WASM Optimization Roadmap](done/wasm-optimization-roadmap.md) |  |
| Not recorded | [Almide WASM Engine — Complete Redesign](done/wasm-engine-redesign.md) | Complete redesign of the WASM engine around LayoutRegistry, WasmIR, and WasmBuilder |

</details>

