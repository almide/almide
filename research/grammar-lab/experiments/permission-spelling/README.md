# How `[permissions]` is spelled, measured on models

ADR-0041 left the spellings of its rulings to be measured before they are fixed: the place keys (D2), a grant for a package (D1, D5), the list for tests (D13), the exceptions (D15). This experiment has models write, change and read a manifest under three spellings of one design and counts the answers that grant exactly what was asked.

## The three spellings

Each holds the same rulings. What differs is where a kind's places are written.

| key | name | a kind and its places |
|---|---|---|
| P | allow and place keys (the ADR's provisional spelling) | `allow = ["FS.read"]` and `fs = { read = ["./data"] }` |
| K | the kind is the key | `FS.read = ["./data"]`, a kind with no place `IO.stdout = true` |
| S | the place in the entry | `allow = ["FS.read=./data"]` |

In all three a package's grant is `[permissions.of.<package>]`, the tests' list `[permissions.test]`, and the exceptions `[permissions.except]` (`deny = [...]` in S). `variants.py` holds, for each, the reference text a model is given, a writer and a reader.

## The tasks

`tasks.py`: 12 manifests written from a description of what the project needs, 8 changed after a described change, and 3 read (20 yes / no questions in all). An answer is right when the grant it parses to equals the expected one; paths are compared with a leading `./` dropped. A read task is right when every answer is.

## The run

`run.py` asks each model through `claude -p`, with no tools, no settings and a system prompt of its own, from an empty directory. Two models (`claude-haiku-5-5`, `claude-sonnet-5-5`), three trials, 23 tasks, three spellings: 414 answers. `report.py` prints the tables below from `results/run-2026-12-07.jsonl`.

```bash
python3 run.py --out results/<name>.jsonl
python3 report.py results/<name>.jsonl
```

## Result (2026-12-07)

| spelling | answers | right | refused as written | wrong |
|---|---|---|---|---|
| P | 138 | 135 | 0 | 3 |
| K | 138 | 133 | 2 | 3 |
| S | 138 | 134 | 0 | 4 |

Right answers of the 23 tasks, for each model and trial (the spread of one run):

```
P: 22 21 23 | 23 23 23
K: 22 20 23 | 23 22 23
S: 22 21 22 | 23 23 23
```

The three differ by less than one trial differs from the next. No spelling is written better than the provisional one, and it is the only one the language already reads in part (`allow`, `proc`, `native`).

The two answers refused as written are K's: a place given where a list is asked. Of the ten wrong answers, two are read tasks, and five list under `native` a dependency the description does not say brings native code (one task, spellings P and S). None left a place out, and none wrote a kind the reference does not name.

## What the first run showed

`results/first-run-ambiguous-reference.jsonl` is the run before this one, kept with its grades as they were. Two things were changed after it.

- The reference said "Every place is written `"*"`". Of its 46 wrong write and edit answers, 33 grant `*` where named places were asked: the sentence was read as a rule for every place. It now says "To grant every place of a kind, write `"*"` as its only place".
- Two tasks asked that a package that brings native code be granted its own native code. The models left that package's table empty. The tasks now ask only what the program is granted, and ADR-0041 records that a package needs no line for its own native code.

Before either run, a trial of one task: with no sentence saying that `[permissions]` bounds the whole program, a model grants a dependency in its own table and leaves the kind out of `[permissions]`. D3's rule is not one a writer supplies unprompted; the reference states it, and the refusal has to print the line for it.

## What this does not measure

- One wording of the reference for each spelling. The first run shows that a sentence of the reference moves the result more than the spelling does.
- Two models of one family, three trials.
- A manifest written with a refusal in hand, which is how D4 expects most lines to be written: the build prints the line and a command writes it.
- The name of that command and the form of the refusal.
- A grant for a package the root does not list, which is named by its source (ADR-0041 D5).
- S has no way to write an empty place list, which D16 needs for a package that only operates on a store it is handed.
