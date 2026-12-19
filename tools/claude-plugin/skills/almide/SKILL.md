---
name: almide
description: Write, fix and change Almide programs (.almd files, almide.toml). Use for new code, compile errors, failing tests, edits to existing modules and dependency or permission changes.
license: MIT OR Apache-2.0
---

# Writing and changing Almide

Read `llms.txt` at the root of the Almide repository once. It is the stable surface: every fence labelled `almide check` in it compiles. This page adds how to work with the compiler, and what not to do to make it quiet. For syntax, use `docs/CHEATSHEET.md`; search it by heading and don't read it whole.

## The loop

1. Before writing a call into the stdlib or a module, look it up: `almide query outline @stdlib/<module>`, `almide query doc <module>.<fn>`, or `almide query outline <file>`. Never guess a name or an argument order.
2. Write the code. Where you do not know an expression yet, write `_`: `almide check` answers with E142, the type that place needs and the variables in scope that have it.
3. Run `almide check <file> --json` after each edit. With the plugin, the `almide_check` tool gives the same rows.
4. Read each diagnostic's `hint`, `try` and `try_replace`. `try` is the text to paste over the `try_replace` span: copy it, don't retype it. Apply `repair.primary` without review only when its `applicability` is `"machine-applicable"`. `almide explain <CODE>` has the long form.
5. Fix the first error first. A later error is often caused by an earlier one.
6. Before an edit to code that already works, judge it: `almide apply <file> --with <patch> --dry-run --json` (the `almide_survive` tool). It reports every error, test and contract the edit newly breaks. `--if-survives` writes it only if nothing breaks.
7. Run `almide test` on what you touched.

You are done when `almide check` shows no error and no E142, and `almide test` passes. A run of ten edits or more is normal. Under a time limit, read the clock with `date`, not a guess.

## Never get a pass this way

Each of these makes the compiler quiet without making the program right. Do one only when the user asked for it, and say so when you hand the work back.

- Replacing a body or a match arm you could not write with `_` or `todo(...)`. E142 reports each one, and the program aborts when it reaches it.
- Adding a catch-all `_ =>` arm to silence E010 when the new case needs its own answer.
- Deleting a test, or emptying one into `assert(true)`, so that it passes. `almide apply` reports a removed or hollowed test as newly broken.
- Discarding an error the caller needs: `let _ = f()` on an effect call, or `?? default` over a `Result` whose error matters.
- Widening `[permissions]` to `"*"`, or adding a `[trust]` owner or `--trust` the user did not name, to get past a refusal. Write exactly the table the refusal proposes, with `almide grant`.
- Inventing a package or repository name for `almide add`.

If you can't make something pass, stop and report which diagnostic or test is still open, at which line, and why.

## Shapes that models get wrong

- Effects are explicit. A function that reads, writes or calls an `effect fn` is `effect fn`, and every effect call carries `!`. A bare effect call is an error (E041 / E042), never silent.
- No `null` and no exceptions: `T?` and `Result[T, E]`, with `??` for a default and `!` to propagate.
- Generics are `[T]`, not `<T>`. Variants start with `|`. `match` must cover every case (E010).
- Auto-imported modules (`string`, `list`, `map`, `int`, …) take no `import`; `fs`, `json`, `http`, `env`, `io`, `process` and the others listed in `llms.txt` do.
- Prefer `match` to `if` chains, and `list.map` / `filter_map` / `fold` to `var` plus `for`.
