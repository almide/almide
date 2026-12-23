# ADR-0051: A program states its own laws, and an edit that breaks one does not check

- **Status**: Proposed
- **Date**: 2026-12-18
- **Context**: Almide refuses an edit that breaks a rule of the language (a type, an effect, a discarded value). It has no way to refuse an edit that breaks a rule of the program: "the balances sum to zero", "the player never passes a wall", "the output is sorted". `test "…" where [ … ]` runs the rows it lists and no others. The design for this, the `law` block, was measured once in September (`docs/roadmap/on-hold/law-blocks-experiment.md`) and written up (`docs/roadmap/on-hold/law-proofs-design.md`), then put on hold. Since then another language has made the same promise its headline (below).
- **Decision**: A module may declare `law`s: Bool properties over every value of the types they name. `almide check` and `almide test` compute the level each law reaches: **refuted** (a check error, with a shrunk counterexample), **tested** (no counterexample in a fixed, seeded set of cases) or **proved** (a kernel-checked proof found by a fixed procedure, of a translation that agrees with the program on the cases it was tested against). The writer of a law, person or model, writes its statement and never a proof. The text and level of every law are recorded in `almide.lock`. A change to a law's text or a drop in its level is reported apart from the code change, and `--locked` refuses it.
- **Related**: `docs/roadmap/active/behavioral-contract.md` (C-ASSERTED, "ratified properties"), `docs/roadmap/on-hold/law-blocks-experiment.md`, `docs/roadmap/on-hold/law-proofs-design.md`, `docs/roadmap/on-hold/compile-time-contracts.md` (`where` preconditions), ADR-0008 (explicit propagation), ADR-0045 and ADR-0047 (a lock that records what was checked).

## Context

### The promise is now someone else's headline

The README of Bend 2 (`bendlang/bend`, read 2026-12-18) opens with "a fast language that blocks AI mistakes via proof" and asks "How can you **trust** AI code, without reading it?". Its answer is a file of laws and a file of proofs:

> Bend introduces `LAWS.bend`, a file where you declare rules that your app must not break. Bend's compiler then **guarantees** that these laws always hold, by demanding **mathematical proof** whenever your code is edited.

```python
# PROOF.bend
def Laws.you_cant_win(moves):
  # ... written by the AI
```

The model writes the laws ("Ask your AI to formalize your app's rules in `LAWS.bend`") and the proofs. The README's demo asks a model to make a game board wrap around. Without the law the player walks round the edge and takes the flag; with the law the change is blocked, and the model adds a wall.

langscout (a daily survey of new languages on GitHub, data of 2026-12-18) ranks Almide 12th of 918 candidates and first among those created in 2026; Bend is 10th, with 26,311 stars against Almide's 39. Of the new languages it has found since late October, 20 to 36 a month describe themselves as written for models or agents.

### What was measured in September

`law-blocks-experiment.md` (6 tasks, one model, 3 runs a cell):

| | tests only | tests and laws shown |
|---|---|---|
| passed the visible gate, first try | 18/18 | 11/18 |
| correct on the hidden tests, final | 14/18 | 15/18 |
| **passed the gate but wrong** | **4** | **0** |

A visible gate made of tests let one passing answer in four through wrong; with the laws shown, none.

The same 16 laws, given to Lean 4 with no human proof: 4 closed with automatic tactics alone, 7 once each helper function had its own laws (written as statements, no tactics). The 9 that stayed open need arithmetic with a variable divisor, an invariant of a fold, or the digits of a number. Requiring a proof for every law would have refused 9 of 16 laws that are true.

### What the two routes ask of the model

| | Bend 2 (README) | this record |
|---|---|---|
| who states the laws | the model, or a person | the model, or a person |
| who writes the proofs | the model | nobody; a fixed procedure looks for one |
| a true law with no proof found | blocks the edit (the model retries) | `tested`, and the edit goes on |
| a false law, or code that breaks one | no proof | `refuted` with a counterexample |
| the model edits the laws themselves | not described | reported apart, refused under `--locked` |

## Decision

1. **The declaration.** A `law` is a top-level declaration of a module:

   ```almide
   law "a move never passes a wall" for (b: Board, m: Move where on_board(b)) {
     not is_wall(b, step(b, m).player)
   }
   ```

   `for (…)` binds the inputs, each of a type; `where` restricts them by a Bool predicate; the body is a Bool expression and must be pure. The form follows `test "…"`. Swift Testing's `@Test(arguments: […])` runs a test over the arguments it lists, which is what `test "…" where [ … ]` already does in Almide; a `law` is the case where the inputs are every value of a type, and Swift has no form for it.

2. **The level is computed, never written.**
   - `refuted`: a generated case makes the body `false`. A check error. The diagnostic gives the counterexample shrunk toward zero and the empty value, with the names from `for`.
   - `tested`: no counterexample in N cases. The cases are generated from the types, the seed is derived from the module path and the law's name, so a law is checked against the same inputs on every run and both targets.
   - `proved`: §4. Nothing in the source can mark a law `proved` or exempt it. A law taken on trust is written in a ledger outside the source.

3. **A law is stated, not proved, by its writer.** There is no proof language, no tactic and no lemma name in Almide source. A model that fails to close a law is told which function's law is missing (`law-proofs-design.md` §4.3), and writes a statement.

4. **Proof is a fixed procedure over a checked translation.** The pure fragment (`law-proofs-design.md` §4.4: no `effect`, no `var`, no `Float`) is translated from the typed IR to Lean definitions and theorems. Lean runs as an external process at a pinned version and is not shipped with the compiler. One procedure, versioned, is tried bottom-up along the call graph. A law becomes `proved` only when all of these hold:
   - the kernel accepts the proof, and it depends on no `sorry`;
   - the translated functions give the same results as the program on the law's generated cases (differential check);
   - the translated statement gives the same Bool on those cases (statement check);
   - every arithmetic step in the translated functions is proved not to overflow `Int`, and `/` and `%` are translated to truncating division (`Int.tdiv`, `Int.tmod`), which is what Almide computes.

   The report states this scope: "proved, of a translation checked on N cases". Without Lean, a law stops at `tested` and the report says so.

5. **The laws are locked.** `almide.lock` records, for each law, its name, a hash of its normalised text, and the level it reached. `almide check` reports a removed law, a changed law and a law whose level dropped as diagnostics of their own, separate from the edit to the code. Under `--locked` they are errors until the lock is rewritten. The lock changes in the same diff as the code, where the reviewer sees it. A model that makes its change pass by deleting or weakening the law produces a lock diff, not a quiet success.

6. **Where laws live.** In the module of the functions they talk about, anywhere at top level. `almide test` runs them with the tests. A law about the whole program (the game's "winning is impossible") lives in the module that has the entry function.

7. **What the claim is published with.**
   - A spec fixture and the site's demo: the wrap-around board, the same task as Bend's README. Without the law the edit passes; with it the edit is refuted with the counterexample, and the model's next attempt checks.
   - almide-dojo measures, on the same tasks with and without laws, the first-try pass rate and the rate of "passed the gate but wrong".
   - The same tasks written in Bend 2 by the same model, run with the method published next to the numbers.

## Stages

| Stage | Contents | Exit |
|---|---|---|
| 0 | `law` syntax, type check, generators and shrinking in the compiler, `refuted` / `tested`, the lock (D5) | the demo fixture refutes the wrap-around edit with a shrunk counterexample; the September MSR experiment re-run on develop |
| 1 | Translation of the pure fragment, differential and statement checks, the procedure, a cache keyed by IR hash | the 6 September tasks translated automatically reach the hand-translated result (7 of 16 `proved`); a translation broken on purpose is caught |
| 1.5 | Laws written by a model | how many model-written laws reach `proved`, against 7 of 16 written by a person |
| 2 | Standard library functions with proved laws (`rotate`, `chunks_of`, …), so user code needs no variable division | the three arithmetic laws of September close through them |

## Alternatives

- **The model writes the proof (Bend 2).** Rejected. A true law whose proof the procedure cannot find would block an edit that is correct; in September that was 9 of 16 laws. A proof written by a model is code in a second language that breaks on every edit of the code it proves, and the model's mistakes in it (a lemma that does not exist) are the kind this language is built to remove.
- **Only tests with listed rows.** What exists today. In September the tests let one passing answer in four through wrong.
- **An SMT solver instead of Lean.** Lists and recursion need induction, which SMT does not do; Lean's `grind` closed the September laws that closed. Fixed-width arithmetic is the case SMT does better, and stage 1 compares `Int` as unbounded-with-overflow-conditions against `Int64` with `bv_decide` (`law-proofs-design.md` Q1) before the choice is final.
- **A separate laws file per project (`LAWS.bend`).** Rejected as the only place. The September proofs closed when each helper function had its own laws; a project-level file holds the program-level laws, not the per-function ones a proof is built from. D6 allows both.
- **Laws as comments or doc text.** Not checked, so not a law.
- **A source annotation that marks a law proved or skipped.** Rejected (D2). It is the first thing a model reaches for when the check fails.

## Consequences

- An edit that breaks a stated rule of the program is a check error with an input that shows it, on both targets, with no prover installed.
- Weakening or deleting a law is visible in review and refused in CI.
- `proved` is earned on part of the language only; most laws in effectful code stay `tested`, and the report counts each level.
- First-try pass rates in dojo will fall where laws catch wrong answers that tests passed. The number reported next to it is the rate of answers that passed but were wrong.
- The compiler gains a generator for every type, a shrinker, a translator to Lean and a lock section, and a pinned external tool for stage 1.

## Falsifier

- In dojo, on at least 30 tasks, laws do not lower the rate of answers that passed but were wrong: the laws catch nothing tests do not, and the feature is withdrawn from the surface.
- A law reported `proved` is refuted afterwards by any input: stop reporting `proved` until the translation is fixed and the cause has its own check.
- Models given laws delete or weaken them more often than they fix the code, even with D5: the lock is not enough, and the laws move out of the model's reach.

## Open

- Whether a `refuted` law in a dependency stops the build of the package that uses it, or is reported only.
- The default N for `tested`, and a cap on the time a law may take.
- The name `law`, and whether `for (…)` reads well next to `test "…" where [ … ]`.

## References

- Bend 2 README: https://github.com/bendlang/bend
- Swift Testing, parameterized tests: https://github.com/swiftlang/swift-testing
- Lean license and trademark policy, as recorded in `law-proofs-design.md` §7: https://github.com/leanprover/lean4/blob/master/LICENSE, https://lean-lang.org/trademark-policy/
