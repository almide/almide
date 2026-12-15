# Design Philosophy

> What Almide is for, and the rules its design follows from that. Rewritten in December 2026: the page it replaces argued for "minimal thinking tokens", and [What changed, and why](#what-changed-and-why) says why that goal was dropped. This page holds the reasons. The facts live in the [specification](../SPEC.md) and the [contract ledger](../contracts/README.md), and where this page disagrees with them, they are right.

## The problem

AI agents now write more code than the people responsible for it can read. Review was what made it safe to rely on code somebody else wrote, and review does not grow with the amount of code.

Almide is built for that situation. The goal is that **you can rely on code you did not write and did not read**, because what you would have read it for is checked by a machine.

## The design in one chain

Relying on unread code means trusting three parties in turn: whoever wrote it, the compiler that translated it, and the project that describes both. The design tries to make each of those unnecessary.

| You would have to trust | Instead |
|---|---|
| The author, human or model | The source states what the code can do, and the compiler holds the code to it |
| The compiler | The compiler records evidence for what it built, and a separate checker judges that evidence |
| The project's own claims | A claim is tied to a gate that runs, and the gates are tested too |

The nine rules below are this chain, link by link. [Open edges](#open-edges) lists where a link does not hold yet.

## The source says what the code can do

### 1. What can go wrong is written

A reader who has only the signature and the line in front of them should be able to tell what a piece of code may do. So each kind of risk has a spelling, and leaving the spelling out is a compile error.

| What can go wrong | How it is written | If it is left out |
|---|---|---|
| Touching the outside world | `effect fn`, in the signature | E006: an effect call from a plain `fn` |
| A call that can fail | A `Result`; `expr!` passes the failure to the caller | E041 or E042: the failure would be dropped |
| A value that may be absent | `Option[T]`, also spelled `T?` | There is no `null` to write |
| A binding that changes | `var`; `let` cannot be reassigned | E009 |
| Work that runs side by side | `fan { }`, inside an `effect fn` | E007; a `var` captured in `fan` is E008 |
| A case nobody handled | `match` covers every case | E010, naming the missing case |
| What the program may reach | `[permissions]` in `almide.toml`, per package | The build is refused as a capability violation |

```almd
import fs

effect fn title(path: String) -> String = {
  let text = fs.read_text(path)!
  string.to_upper(text)
}
```

`effect` says the function reads the outside world. `!` marks the one place a failure leaves it. Remove either and the program does not compile. A caller needs the signature and nothing else, because a return type is mandatory and the body cannot change what the signature says ([edit locality](../specs/edit-locality.md)).

Two limits. Printing and aborting are allowed in a plain `fn` ([ADR-0022](../adr/0022-output-and-abort-builtins-are-admissible-in-a-pure-fn.md)). And permissions are new in 0.71: a project that has a manifest and no `[permissions]` table is warned in that release and refused in the next ([ADR-0041](../adr/0041-a-dependency-with-no-grant-reaches-nothing.md)).

### 2. What the compiler can decide is not written

Nothing in an Almide program says moved, borrowed, copied or freed. The compiler infers where each heap value is created, shared and released ([Perceus](https://www.microsoft.com/en-us/research/publication/perceus-garbage-free-reference-counting-with-reuse/)-style), so there are no lifetimes and no ownership annotations for a writer to get wrong.

This is the other half of rule 1. An operation is hidden only when it changes what a program costs and not what it does. Every operation Almide hides is listed in [HIDDEN_OPERATIONS.md](./HIDDEN_OPERATIONS.md).

The price is that copies and reference-count operations are invisible in the source. Rust shows a `.clone()`, and Almide does not. There is no answer to that yet beyond measuring it.

### 3. One way to write it

Each concept has one form. There are no user-defined operators and no macros, a function name is defined once per module, no value changes type without a conversion being written, and nothing is imported by wildcard. A form brought over from another language is rejected with the Almide form in the hint:

```text
error: '!' is not valid in Almide
  hint: Use 'not' for boolean negation. Write: not x
```

The reason is the reader, and a checker is a reader. When there is one way to say a thing, what a line means does not depend on a definition somewhere else, and an edit in one place cannot quietly change the meaning of another.

Two spellings are allowed only where they mean exactly the same thing: `T?` and `Option[T]`, `x.f(y)` and `f(x, y)`. What was considered and turned down, with reasons, is in [REJECTED_PATTERNS.md](./REJECTED_PATTERNS.md).

## The compiler answers for its output

### 4. An error names the repair

A diagnostic gives the place, the context and a hint. Where the repair is mechanical it carries the replacement text, and `almide fix` applies it. Where the repair is a guess about what the author meant, it is marked as a guess and is never applied automatically ([CLI spec](../specs/cli.md)).

```text
error[E041]: implicit propagation of this binding's value was removed — this value is a Result (ADR-0008)
  --> title.almd:4:14
  here: let text = fs.read_text(path)
  hint: Write `expr!` to propagate, or consume the Result as a value (`??`, `?`, match ok/err).
```

Output of almide 0.71.1, abridged. Every code has a page: `almide explain E041`, or [docs/diagnostics/](../diagnostics/).

### 5. One meaning on every target

The same source builds a native binary and a WebAssembly module. For every behaviour in the contract ledger, the two must print the same bytes to stdout and stderr and exit with the same code. Each promise is a named contract tied to something that runs ([EQUIVALENCE.md](./EQUIVALENCE.md)).

Two decisions follow. The specification is normative: where an implementation disagrees with it, the implementation is wrong ([STABILITY.md](../STABILITY.md)). And determinism is part of the meaning, not a property the targets happen to share: numeric results are specified once ([ADR-0016](../adr/0016-numeric-determinism-is-normative.md)), and `fan` returns results in source order whichever arm finishes first ([ADR-0024](../adr/0024-fan-effect-callbacks-run-concurrently-as-if-sequential.md)).

This is checked on a finite corpus. It is evidence, not a proof about every program.

### 6. Refuse, never guess

When the compiler cannot produce something it can stand behind, it stops. A program the WebAssembly renderer cannot build is an error that names the construct, not a fall back to an unchecked path, and the unchecked emitter has been deleted. A build whose evidence is rejected or incomplete writes no file; the flag that overrides this warns and names every function it let through (C-462). An optimizer that would rewrite the bytes after they were checked is off by default.

A refusal costs coverage: some programs do not build. A guess costs a wrong program that looks right, and nobody is reading it.

### 7. A separate checker judges the build

The compiler is large and was written with AI agents. It is not proven correct and there is no plan to prove it. Instead, every WebAssembly build records evidence of what the compiler did: where each value is shared and released, which index was checked before each access, which slots each construction wrote, which names and capabilities each function uses. Other programs read that evidence.

```text
$ almide verify orders.almd --artifact orders.wasm
ARTIFACT  sha256 d997d7fb…dba5f6df2  orders.wasm: MATCH
ACCEPT  ownership        main
ACCEPT  bounds           (program)
ACCEPT  caps             main
almide-verify 0.2.0: 44 witness(es), 44 accepted, 0 rejected, 0 uncertified -> CERTIFIED
```

Output of almide 0.71.1 for a 16-line program, abridged.

One checker would only move the trust, so there are several, built in different ways: a rule proven in Rocq, the same rule extracted and run over the test corpus, an independent implementation in Rust that runs at your build, and a tool that opens the finished file and holds each piece of evidence to the instruction it names. The theorems are about the checkers and their models: if a checker accepts, the property it models holds. They say nothing about whether the program computes what you wanted. The whole account is [TRUST-SPINE.md](../TRUST-SPINE.md), and the line between proven and trusted is [proven-vs-trusted.md](../contracts/proven-vs-trusted.md).

## The project answers for its claims

### 8. A promise has a gate

The first reader of Almide's documentation is often a model, and a model cannot notice that a document and the compiler disagree. So what the documentation shows is treated as a promise and checked like one.

- The [cheatsheet](../CHEATSHEET.md) and `llms.txt` are the stable surface. Their complete examples are compiled in CI, and a program written against them keeps its meaning until a dialect epoch says otherwise, with a migration diagnostic ([STABILITY.md](../STABILITY.md)).
- A number on the [measurements page](../benchmarks/README.md) is derived by a script or carries the date it was measured. A pinned expectation is generated, never maintained by hand ([ADR-0014](../adr/0014-expectations-are-derived.md)).
- A count that tracks a known weakness may only fall.
- The gates are tested. Known compiler bugs are put back in on purpose, and each must be rejected. That practice dates from v0.40.0, when sixteen gates were found to be green while checking nothing.

This page is prose, and no gate reads it. That is why its first paragraph says which documents win.

### 9. A decision says what would reverse it

Each design decision is an [ADR](../adr/README.md) with the evidence, the alternatives that lost and a falsifier: the observation that would withdraw it. A decision that cannot name one is a preference. Rejected alternatives are kept, because the reason for a rejection is what stops the same argument from being held again six months later.

The record includes the reversals. `??` was rejected as a duplicate of `unwrap_or` and then adopted, and the function is the one now deprecated ([ADR-0005](../adr/0005-operators-desugar-to-stdlib.md)). Implicit error propagation shipped, was deprecated in v0.54.0 and was removed in v0.55.0 ([ADR-0008](../adr/0008-explicit-propagation-only.md)).

## When rules collide

These are collisions that have already happened, and what was chosen.

| Collision | Chosen | Where |
|---|---|---|
| Shorter source, or a failure you can see | The visible failure. A fallible call needs `!`, one character more than before | ADR-0008, v0.55.0 |
| Building more programs, or standing behind each build | Standing behind it. What the renderer cannot build is refused by name | v0.36.0 |
| A faster build, or a checked one | The checked one | [TRUST-SPINE.md](../TRUST-SPINE.md#why-its-slower--on-purpose) |
| The host's speed, or the same output everywhere | The same output. `fan` reports the first error in source order, not the first to happen | ADR-0024 |
| A good number, or a true one | The true one. A 4.4× speedup and three measurements were withdrawn in release titles | v0.49.0, v0.46.0 |
| One spelling, or the right one | The right one. Rule 3 is about one meaning, and it gave way when the single spelling was the worse one | ADR-0005 |

## What changed, and why

The first line of the README, over the project's life:

| When | First line |
|---|---|
| March 2026, v0.1.0 | "A programming language designed for LLM code generation." |
| August 2026, v0.60.0 | "The language where LLM edits survive." |
| November 2026, v0.69.0 | "When the model is wrong, the compiler names the fix." |
| December 2026, [the site](https://almide.github.io/) | "A language to bring peace of mind to a time when AI writes the code." |

Almide began as a language for a model to write with as few tokens and as little branching as possible. Two things ended that as the goal.

It could not be shown. With a strong model, the first comparison across languages came out near a full score for every language, so it could not tell them apart. A same-condition table against other languages still does not exist ([goal sheet](../roadmap/active/ship-without-reading.md)).

And the compiler outgrew its reader. It was written with AI agents and grew past what one person can read. In July 2026 a code path that had just become the default was found to have shipped wrong values without any error (v0.30.0), and soon after, gates were found to be green while checking nothing (v0.40.0). The project had, with its own compiler, the problem its users have with their code. What was built in answer (evidence, separate checkers, gates that are themselves tested) turned out to be what the language is for.

Rules 3 and 4 come from the first philosophy. Their reason changed. One way to write a thing was once about saving a model's tokens. Now it is about a reader and a checker being able to tell what a line means from the line.

The full history, release by release, is on [the story page](https://almide.github.io/story/).

## What Almide is not

- **Not a claim that models write Almide better than other languages.** That has not been shown. It is measured in [almide-dojo](https://github.com/almide/almide-dojo), and it is one of the two goals below.
- **Not a verified compiler.** The proofs cover the checkers and their models, not the compiler.
- **Not a check of intent.** A program can pass every check here and still compute the wrong thing. That stays the job of tests and of the contract ledger.
- **Not a language with nothing hidden.** See rule 2.
- **Not a place for expressive power.** No macros, no user-defined operators, no higher-kinded types, no algebraic effects, no `async`/`await`. Each has its entry in [REJECTED_PATTERNS.md](./REJECTED_PATTERNS.md).

## Open edges

Where the chain does not hold yet.

| | Today | Aim |
|---|---|---|
| What the evidence covers | Ownership, index bounds, construction of lists, records, tuples and variants, names, capabilities. Other heap accesses, such as map slots and the runtime's own routines, carry no evidence | No memory access in a shipped module is left unexplained ([goal sheet](../roadmap/active/ship-without-reading.md), goal T) |
| Native builds | The evidence is judged in the project's own verification, not at your build. `rustc` is trusted. A program the checked renderer cannot handle falls back to the standard code generator and carries none | One checked intermediate form behind both targets ([native trust spine](../roadmap/active/native-trust-spine.md)) |
| At your machine | One checker judges a WebAssembly build before the file is written. The proof kernel, the extracted checker and the byte-level tool run in CI, over the test corpus | Not decided |
| Hidden cost | Copies and reference counts cannot be seen in the source | Not decided |
| Writability | No same-condition comparison with other languages | A table measured under the same conditions, with Almide first in it ([goal sheet](../roadmap/active/ship-without-reading.md), goal W) |
| Maturity | Pre-1.0, with known bugs | Six criteria held together for 30 days ([stability closure](../../proofs/stability-closure.toml)) |

## Where it is going

The destination is one sentence: **machine-written code ships without a person reading it.** That takes two things at once. A model has to write the language correctly, and fix it from the compiler's reply alone when it does not. And what ships has to have passed a small checker whose rule is proven, so that the compiler need not be trusted. Each has a way of being counted, a current value and milestones in the [goal sheet](../roadmap/active/ship-without-reading.md).

Almide is pre-1.0 and is maintained by one person working with AI agents. Releases have shipped continuously since March 2026 ([release notes](../releases/)), and the code is dual-licensed MIT and Apache-2.0. Whether it will still be here next year was asked in [#5179](https://github.com/almide/almide/issues/5179), and the maintainer answered there.

## Reading on

| To know | Read |
|---|---|
| The language itself | [CHEATSHEET.md](../CHEATSHEET.md) · [SPEC.md](../SPEC.md) |
| What was turned down, and what is hidden | [REJECTED_PATTERNS.md](./REJECTED_PATTERNS.md) · [HIDDEN_OPERATIONS.md](./HIDDEN_OPERATIONS.md) |
| Why each decision was made | [docs/adr/](../adr/README.md) |
| What is proven and what is trusted | [TRUST-SPINE.md](../TRUST-SPINE.md) · [proven-vs-trusted.md](../contracts/proven-vs-trusted.md) · [MEMORY-SAFETY.md](./MEMORY-SAFETY.md) |
| What each promise is, and its evidence | [docs/contracts/](../contracts/README.md) · [EQUIVALENCE.md](./EQUIVALENCE.md) |
| What stays stable | [STABILITY.md](../STABILITY.md) · [status](../status.md) |
