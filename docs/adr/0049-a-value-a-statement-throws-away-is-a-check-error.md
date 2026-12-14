# ADR-0049: A value a statement throws away is a check error, unless the call's declaration says the call is for its effect

- **Status**: Accepted (owner ruling 2026-12-14)
- **Date**: 2026-12-14
- **Context**: R-L0-05 (`docs/roadmap/stdlib-redesign/L0-conventions.md`, adopted 2026-10) decided that discarding a non-Unit value as a statement is an error, and #3906 was closed as tracked by the redesign surface. It was never implemented: on v0.71.2 only a discarded `Result` is refused (E042, ADR-0008 D2). R-L0-05 also says nothing about the calls whose value is not the point of the call. This record completes it.
- **Decision**: An expression statement whose value is not `Unit` or `Never` is E042, unless the expression is a call whose callee is declared `effect`, or declares a `mut` parameter. A discarded `Result` stays E042 in every case. The way out is `let _ = e`, as today.
- **Related**: ADR-0008 D2 (discarded `Result`), ADR-0022 (a plain `fn` may print and abort), R-L0-04 and R-L0-05, `docs/specs/edit-locality.md` L3, contract C-252 (ALS-ST3).

## Context

### What a discarded value does today (v0.71.2, measured)

```almide
var xs = [1, 2]
var m: Map[String, Int] = map.new()
map.set(m, "a", 1)      // checks; m stays empty
xs + [3]                // checks; xs stays [1, 2]
string.to_upper("a")    // checks; nothing happens
half(3)                 // an Option[Int]; checks
fine(3)                 // a Result; E042
```

A copy function written as a statement is the shape R-L0-04 and R-L0-05 were written against: a model that carries another language's in-place habit writes `map.set(m, k, v)` and the program silently does nothing.

### Every discarded value in this repository and downstream

A measurement build (branch `probe/discarded-values`, never merged) recorded every expression statement whose type is not `Unit`, `Never` or a `Result`, with how its callee is declared. It ran `almide check` over the 6,194 tracked `.almd` files, and over the 44 downstream canary projects (run 49248346960).

| Callee | Sites | What they are |
|---|---|---|
| plain `fn`, copy functions of the stdlib (`map.set`, `set.insert`, `bytes.drop_end`) | 13 outside `tests/diagnostics` | **every one is a no-op.** 10 `map.set` in 5 `spec/wasm_cross` fixtures, 2 `set.insert` in `research/benchmark/stdlib/bench_map.almd`, 1 `bytes.drop_end` |
| the same, in `tests/diagnostics/e016-*` | 7 | fixtures for a different error; the value is incidental |
| plain `fn` returning `List[Unit]` (`list.map` with a printing lambda) | 8 (6 once a statement ending in `!` stands, Decision 3) | downstream, all in almide-dojo: a `map` used for its lambda's output |
| a user plain `fn`, a bare variable | 2 | `shed()` and `xs` in two witness fixtures |
| a `mut` parameter (`list.pop`, a user `push9`) | 4 | the call is for its write; the popped value is not wanted |
| an `effect fn` after `!` (`process.exec(...)!`) | 3 | the call is for its effect; the output is not wanted |

The first row is the case for the rule, and it is not hypothetical. `spec/wasm_cross/nested_map_list_values.almd` is the evidence of contract C-293, which states that `Map[String, List[Int]]` set, defaulted get and read-modify-write run byte-identical on both targets. Its four `map.set` statements do nothing, so the map it reads is empty and the fixture prints `0 1 1 0 -1`. The contract has had no working evidence for that part since it was written. The benchmark `set.insert 100k` times a loop that builds nothing.

### What other languages do (their own documents)

| Language | Rule | Source |
|---|---|---|
| Zig | error: "Expressions of type void are the only ones whose value can be ignored"; `_ = foo();` discards | [language reference](https://ziglang.org/documentation/master/), "void" |
| Go | error for the value builtins only: "The following built-in functions are not permitted in statement context: append cap complex imag len make max min new real …" | [spec](https://go.dev/ref/spec#Expression_statements) |
| Kotlin | warning; `full` mode checks every function, `@IgnorableReturnValue` exempts one "such as `MutableList.add`", `val _ = f()` discards | [unused return value checker](https://kotlinlang.org/docs/unused-return-value-checker.html) |
| Swift | warning by default; `@discardableResult` on the declaration suppresses it | [Attributes](https://docs.swift.org/swift-book/documentation/the-swift-programming-language/attributes/#discardableResult) |
| Rust | warning only for types and functions marked `#[must_use]` | [reference](https://doc.rust-lang.org/reference/attributes/diagnostics.html#the-must_use-attribute) |

Go's list is the closest to this decision: the builtins that only compute a value are refused, and `copy`, `delete` and `close`, which are for their effect, are allowed. Kotlin exempts `MutableList.add` for the same reason this record exempts a `mut` parameter.

## Decision

1. An expression statement, and each value leaf of a statement's `if` / `match` / block tail (the leaves ADR-0008 D2 already walks), is E042 when its type is not `Unit` or `Never`.
2. Not when the leaf is a call (directly, behind `!`, or at the end of a `|>`) whose callee's **declaration** is `effect fn`, or declares a `mut` parameter. Those calls are made for what they do, and the declaration says so.
3. A statement that ends in `!` passes: `!` reads the value's failure side, propagating an `err` or aborting on a `none`, so the statement does something. This keeps E042's own fix for a discarded `Result` (`f()!`, ADR-0008) from being refused in turn. A `Result` written without `!` is E042 whatever the callee, as today.
4. A call through a function value (a local holding a lambda or a function, a record field of function type) passes. The value's type is the only declaration in reach, and a function type carries neither `effect` nor `mut`: `() => list.pop(xs)` and `(n) => n + 1` have the same kind of type. Refusing them would refuse every closure written to change a captured `var`.
5. The way out is `let _ = e`. The hint names it, and for a `List[Unit]` it names `for x in xs { … }`.

### Why the declaration, not the body

ADR-0022 lets a plain `fn` print. Judging "does this call do anything" from the callee's body would make an edit inside `show`, adding or removing a `println`, change whether an untouched caller checks. That breaks L3 of `docs/specs/edit-locality.md`: a signature-preserving edit must not produce diagnostics outside the edited definition. `effect` and `mut` are part of the signature, so the rule reads only signatures.

The cost: a plain `fn` that prints and returns a value, written as a statement, needs `let _ =`. The measurement found no such site.

## Alternatives

1. **Every non-Unit value, no exemption (Zig, R-L0-05 as written).** 7 legitimate sites need `let _ =`: every `list.pop(xs)` used to drop the last element, and every `process.exec(...)!` run for its effect. Rejected: the declaration already says the call is for its effect, and `let _ = list.pop(xs)` asks the writer to restate it.
2. **A warning (Kotlin, Swift).** Rejected for the reason ADR-0008 Alternatives 4 gives: a silent no-op is a silent-loss defect, and a model does not read warnings back.
3. **Judge purity from the body.** Rejected: breaks L3 (above).
4. **A `@discardable` attribute on declarations (Swift, Kotlin).** Rejected for now: `effect` and `mut` cover every legitimate site measured, and a new attribute is surface a model must learn. Revisit under Falsifier 2.
5. **Name the copy functions (`map.set`, `set.insert`, …).** Rejected: a name list is the shape this repository forbids (`tests/name_keyed_sites_test.rs`), and it misses user functions.

## Consequences

- The 13 no-op sites become E042. Each fixture is corrected to do what its contract states (`m = map.set(m, k, v)`), and C-293 gets working evidence; the benchmark measures an insert again.
- The 7 `tests/diagnostics/e016-*` fixtures write `let _ =` or bind the value.
- almide-dojo's 6 `list.map` statements become `for` loops (almide/almide-dojo#73, which checks under v0.71.2 too). The downstream canary on this change against its develop base (runs 49291655819 and 49291676152) moves one verdict: almide-dojo's `check`, on these statements. The other 43 projects keep their verdicts.
- A dialect epoch `breaks` entry with these counts.
- The checker change sits in `validate_implicit_propagation` (the existing E042 walk); `FnSig` already carries `is_effect` and `mut_params`.

## Falsifier

1. A canary or dojo run finds a legitimate plain-`fn` call written for its value's side effect more often than it finds a no-op: then the exemption is too narrow, and Alternative 4 is reopened.
2. Dojo's modification survival drops after the change, measured against the release before it.

## References

- Zig language reference, void: https://ziglang.org/documentation/master/
- Go spec, Expression statements: https://go.dev/ref/spec#Expression_statements
- Kotlin unused return value checker: https://kotlinlang.org/docs/unused-return-value-checker.html
- Swift attributes, discardableResult: https://docs.swift.org/swift-book/documentation/the-swift-programming-language/attributes/#discardableResult
- Rust reference, must_use: https://doc.rust-lang.org/reference/attributes/diagnostics.html#the-must_use-attribute
- Measurement: branch `probe/discarded-values` (commit 733452d6c1), downstream canary run 49248346960
