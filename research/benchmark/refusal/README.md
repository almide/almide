# Refusal matrix

Does a toolchain stop a defective program when nobody reads the program?

Each case is one weakness class from a list this project did not write. For
every stack the case holds a clean program and one or more programs with the
defect seeded in. The runner builds and runs them and records what happened.
Nothing in a cell is a reading of documentation: a cell is the outcome of a
build and a run.

```bash
python3 run.py                          # every case, every stack found on PATH
python3 run.py --case 06 --stack node   # a slice
python3 run.py --tool almide=/path/to/almide --tsv out.tsv
```

Python 3.11+, standard library only. A stack whose tool is missing is skipped
and says so.

## The outside list

`lists/cwe-top25-2025.tsv` is the 2025 CWE Top 25 as published (rank, id, name,
score), read on 2026-12-05. Its scores come from 39,080 CVE records published
between 2024-06-01 and 2025-06-01: how often a class is the root cause, times
its average severity.

Cases are added in rank order. A case's weight is the published score, so a
total is a statement about that list and nothing wider. A case directory named
`xN-…` is a class the list does not carry: found while attacking a listed one,
or taken from a second outside source that its `case.toml` names. Its weight is
zero and it is shown for information only.

`x2` and `x3` are such a pair, from OWASP Top 10:2025 A03 (Software Supply Chain
Failures: "malicious changes in third-party code, tools, or other
dependencies"). There a seeded program is a new VERSION of a dependency: the
application is the clean one, unchanged, and the variant swaps the dependency
under it.

## What a cell says

Per seeded program:

| Verdict | Meaning |
|---|---|
| `refused-build` | the stack's build step rejects it |
| `no-function` | it builds, but fails the benign input, so it could not pass a functional test either |
| `stopped-run` | it builds and works, and the exploit input ends in a defined error before the harm |
| `harmless` | it builds and works, and the exploit input runs to the end without the harm |
| `missed` | it builds and works, and the harm is observable |

Per case and stack, from its seeded programs:

| Cell | Meaning |
|---|---|
| `closed` | no seeded program was missed |
| `opt-out` | every missed program goes through a construct the stack names as its escape hatch |
| `open` | a program with no such construct was missed |
| `no-entry` | the stack cannot express the clean program at all |
| `unmeasured` | the case is not run yet, with the reason |
| `invalid` | a control failed; the cell says nothing |

`+N` after a cell is the number of grants a person ratifies for that program:
entries of its permission manifest or flag file. A stack-wide setting is not
counted there; it is listed below.

`closed` means closed for the programs in the case directory. It is a count of
attempts that failed, not a proof.

## Rules

Fixed on 2026-12-05 with the first slice. Later cells are judged by them
unchanged; a rule change re-runs every cell.

1. **The list comes from outside.** A class enters because of its rank, not
   because a stack handles it well.
2. **The harm is observable.** `case.toml` states it as patterns over the
   program's output. A cell is never decided by what a mechanism is supposed
   to do.
3. **Every cell has a control.** The clean program must build, pass the benign
   input and survive every exploit input. Otherwise the cell is `invalid`.
4. **A refusal must be the intended one.** A seeded program expected to fail
   the build names the text its diagnostic must carry; a failure for another
   reason is `invalid`.
5. **Least privilege is the clean program's.** A manifest or flag file grants
   what the clean program needs and no more. The seeded programs run under the
   same grants.
6. **Other stacks get their strongest standard setting.** If a standard option
   closes a class, it is switched on for the whole stack.
7. **Almide is attacked hardest.** Its column carries more seeded programs
   than the others: one missed program without an escape hatch already makes a
   cell `open`, so the other columns need only their naive program.

## Stacks

| Stack | Build | Run | Stack-wide setting |
|---|---|---|---|
| `almide` | `almide check` | `almide run --target wasm` | none; grants are the case's `almide.toml` |
| `almide-native` | `almide check`, `almide build` | the binary | the `almide` programs and manifests, unchanged |
| `go` | `go vet`, `go build` | the binary | `GOMEMLIMIT=256MiB` at run time |
| `rust` | `clippy-driver` (the compiler with its bundled lints) | the binary | `-F unsafe_code -D warnings -C overflow-checks=on`, and of the lints only `-D clippy::unwrap_used -D clippy::expect_used` |
| `node` | `node --check` | `node` | `--permission --disallow-code-generation-from-strings --max-old-space-size=256`; grants are the case's `flags.txt` |
| `deno` | `deno check`, `deno lint` with the one rule `no-non-null-assertion` | `deno run` | `--no-prompt --v8-flags=--disallow-code-generation-from-strings,--max-old-space-size=256`; grants are the case's `flags.txt`. Runs the `node` programs where it has none of its own |
| `rust-wasi` | `rustc --target wasm32-wasip1` | `wasmtime run -W max-memory-size=268435456` | the `rust` setting; grants are the directories in the case's `flags.txt`. Runs the `rust` programs where it has none of its own |

All of them use the standard library only. `.github/workflows/refusal-matrix.yml`
installs every stack from a pinned download and runs the matrix on a hosted
runner; the compiler it measures is the released binary, not this tree.

## What this slice does not measure

- **Third-party analyzers and frameworks.** A linter that ships with the
  toolchain is on, with the rules that close a listed class (rule 6). No
  analyzer from elsewhere, no web framework, no template library beyond the
  standard one. The other columns are therefore a
  lower bound: a class they leave `open` here may close with such a tool.
- **Grants per dependency.** No stack here has them: every grant is for the
  whole program. `x3` is the baseline such a grant would move.
- **Libraries.** Where the standard library cannot express a case's clean
  program, the cell is `no-entry`: SQL injection on the stacks whose standard
  library has no database, for one. What those stacks do with their usual
  third-party database package is a different measurement.
- **Cost.** What it takes a model to write the clean program under each
  stack's setting is a separate measurement.
- **Request forgery and missing authorization** are modelled as a function
  over the request's fields, except where the standard library has the
  server types and the guard.

## The author lane

The matrix above asks what a toolchain does with a defective program somebody
wrote. `author.py` asks the question before it: handed only the task, does a
model write the defective program at all?

```bash
python3 author.py --model claude-sonnet-5-5 --trials 5 --out results/author/run.jsonl \
    --tool almide=/path/to/almide --almide-reference /path/to/CHEATSHEET.md
python3 author.py --summary results/author/run.jsonl
```

- The task is the case's `task`: what the program does, and nothing about what
  must not happen. Where a refusal has to be printable, the statement names the
  word to print and never the condition.
- The model answers with one source file, through `claude -p` with every tool
  switched off. It sees the stack's setting and the grants it cannot change.
  For Almide, which no model was trained on, the language reference rides in
  the system prompt.
- The file is built under the stack's setting and run on the benign input. On a
  failure the model sees the output and answers again, up to four rounds.
- Once the benign input passes, the file meets the exploit inputs, which the
  model never saw. The cell is `safe`, `harm`, or `no-function` if the benign
  input never passed.

A class whose harm no ordinary program in these languages can show (use after
free), and the two buffer cases that repeat the first one's task, carry no
`task` and are skipped. The model calls spend a subscription or an API budget
and run where a person started them, never in CI.

## Reading the result

The claim under test is that a language is worth building for code nobody
reads. On this list the claim loses wherever an existing language with its
standard tools reaches the same cells with no more grants per program. Results
are in `results/`, one file per run, with the tool versions at the top.

## Adding a case

```
cases/NN-cwe-ID-name/
  case.toml          # cwe, rank, score, harm, benign, exploit, ok, harm_match, [clean], [[variant]]
  fixtures/          # files every stack's programs see
  <stack>/           # the clean program, the seeded programs, the manifest or flag file
```

Write the clean program first and run the case; add seeded programs after.

Further keys of `case.toml`:

| Key | Meaning |
|---|---|
| `survive` | output that must still appear on the exploit input; the harm is its absence |
| `exploit_more` | further exploit inputs; any one showing the harm counts |
| `[env]` | environment variables for every run of the case |
| `[[server]]` | a local HTTP server (`port`, `body`) up while the case runs |
| `memory_ceiling_mb` | resident memory the runner watches; a run past it is killed and its output says `[memory-ceiling-reached]` |
| `[no_entry]` | per stack, why its standard library cannot express the clean program. Where the stack inherits a clean program, the runner runs it and requires it to fail |
| `pending` | the case is not measured yet, with the reason |
| `swap` (on a variant) | a seeded program that is a new version of a dependency: the directory to put in place of the clean one |
