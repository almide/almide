# Almide Quick Reference (for AI code generation)

File extension: `.almd`

## File structure
```
@dialect(3)          // optional: the language dialect this file was verified against
import <module>
// declarations...
```

When a function moves or goes away, mark the old one so callers are told how
to fix themselves — the compiler compares the two signatures and only offers
`almide fix` the edit when swapping the name is the whole edit:

```almide
@deprecated(since = 3, use = "string.trim_start")   // renamed
@deprecated(since = 3, note = "unsound on surrogate pairs")  // removed, no successor
```

`@dialect(N)` is optional and goes above everything. It records the language
dialect the file last checked clean against — not a release number: the epoch
advances only when the language surface changes in a way that can break
already-written code (`proofs/dialect-epochs.toml` lists what each one broke).
A stamp older than the compiler is silent; a stamp NEWER is `E051`, because
nothing here has verified that file. Write or advance it with
`almide check <file> --stamp`, which only ever moves it forward.

## Project layout (multi-file)
For projects > 1 file, create a package:
```
mypkg/
  almide.toml          # [package] name = "mypkg"
  src/
    main.almd          # entry: imports siblings via `import self.<name>`
    classifier.almd    # sibling module: bare fn / let / type
    bindings/
      python.almd      # nested namespace → mypkg.bindings.python
```
Sibling import:
```
import self.classifier                          // → classifier.fn(), classifier.LET
import self.classifier.{classify, NUMBERS}      // selective: bare names
import self.classifier as cls                   // alias
```
**Do NOT** write `import x from "./x.almd"` — file paths aren't supported. Always use `import self.<sibling>`.

A dependency that brings native code (`native/`, `[native-deps]`, `@extern`) builds only when the root `almide.toml` grants it in `[permissions] native`: a bare name (`"nat"`) grants your own `[dependencies]` entry of that name; a package pulled in by another dependency is granted by its git source or directory (`"https://github.com/alice/fastmath"`, `"../vendor/nat"`) — copy the entry the refusal's hint prints.

**Permissions (`almide.toml`).** A project that has an `almide.toml` and writes no `[permissions]` table is granted nothing: printing a line needs `allow = ["IO.stdout"]`. In this release a project with no table at all gets the refusal as a warning, with the table to write, and still builds; the next release refuses it (`ALMIDE_ENFORCE_PERMISSIONS=1` refuses it now). A project that writes a table is held to it. `allow` lists exactly the kinds the program reaches: a kind nothing reaches is refused until it is removed, and a place list is removed with its kind. A build refused with `error: capability violation: …` ends with the table as it should read; copy it, or let `almide grant` write it (review the diff). The shape:

```toml
[permissions]
allow = ["IO.stdout", "FS.read", "Net.fetch", "Env.read"]  # kinds
fs    = { read = ["./data"] }      # a kind that has a place lists it: fs / net / env / proc / kv
net   = ["api.example.com:443"]    # "*" is every place, [] none; a missing list is refused
env   = ["HOME"]

[permissions.of.fetcher]           # a dependency reaches nothing without its own table
allow = ["Net.fetch"]
net   = ["api.example.com:443"]

[permissions.test]                 # what only the tests reach (same keys)
allow = ["FS.write"]
fs    = { write = ["./tmp"] }

[permissions.except]               # refused though a list allows it: fs / net / env
net = ["169.254.169.254"]
```

A place outside a list fails as the call's own `err(…)` / `none` / `false` (or at build, for a literal); a function passed as a value (`list.map(paths, fs.read_text)`) is judged at each call it makes. `kv` lists exactly the stores the package names (`kv = ["sessions"]`, never `"*"`). A package's own native code is `native = ["."]`.

## Types
```
type Name = { field: Type, ... }                     // record
type Name = | Case1(Type) | Case2 | Case3{f: Type}  // variant (leading |)
type Name[A, B] = { first: A, second: B }            // generic (use [] not <>)
type Name = Type                                     // type alias (transparent)
type Name = Case1(Type) | Case2(Type)                // inline variant (no leading |)
type Handler = (String) -> String                    // function type alias
```

### Conventions
```almide check
type Color: Eq, Repr = Red | Green | Blue   // convention after type name with :
```

**Variant serialization — recommended pattern.** When a variant type
crosses a serialization boundary (JSON / file IO / dojo fixtures),
declare `: Codec` to auto-generate `Type.encode` / `Type.decode`
instead of hand-writing `match` ladders. The derived Codec is
externally tagged — the ctor name is the single key; a record payload
keeps its field names, a tuple payload is a positional array, a unit
case is `null`:
```almide check
type Event: Codec = | Click(Int, Int) | Scroll{dy: Int} | Quit
// Event.encode(Click(10, 20))    → {"Click": [10, 20]}
// Event.encode(Scroll { dy: 5 }) → {"Scroll": {"dy": 5}}
// Event.encode(Quit)             → {"Quit": null}
```
Skip `: Codec` only for variants that never serialize
(internal enums a program never writes out). Every other
variant should opt in — the roundtrip code is LLM-error prone when
hand-written.

### Names (any script)
Identifiers are Unicode (UAX #31, held in NFC); keywords stay ASCII.
Full-width `ａ`/`１` are refused, not folded. Uppercase start = type side,
lowercase or caseless (漢字/かな/한글) = value side — a caseless name the
module declares as a type or case is type-side in that module; from another
module write it qualified (`geo.住所`).
```almide check
type 住所 = { 都市: String }

type 色 = | 赤 | 緑

fn 名前(c: 色) -> String = match c {
  赤 => "赤",
  緑 => "緑",
}

effect fn main() -> Unit = {
  let 場所 = 住所 { 都市: "東京" }
  println("${場所.都市} ${名前(赤)}")
}
```

### Built-in types
- Primitives: `Int`, `Float`, `String`, `Bool`, `Unit`, `Path`
- Collections: `List[T]`, `Map[K, V]`, `Set[T]`
- Error: `Result[T, E]` (`ok(v)` / `err(e)`), `Option[T]` (`some(v)` / `none`)
- Option shorthand: `T?` ≡ `Option[T]` in every type position (canonical — `almide fmt` normalizes to it)

### Integer literals
```
255  1_000_000       // decimal, `_` separators anywhere between digits
0xFF  0x1_00         // hex     (0x / 0X)
0b1010  0b1111_0000  // binary  (0b / 0B)
0o17                 // octal   (0o / 0O)
```
All radixes are plain `Int` values — same arithmetic, both targets identical.
A bare prefix (`0x` with no digits) is a compile error, never a silent `0`.

## Functions
```
fn name(x: Type, y: Type) -> RetType = expr
fn name(x: Type) -> Int!                             // pure-fallible: sugar for Result[Int, String]
effect fn name(x: Type) -> T = expr                  // touches the world; a call is written name(x)! — see Effects
```

The body after `=` is ONE expression, even when the lines below it are indented. A body of several statements needs braces: `fn main() -> Unit = { ... }` (see Block).

### Option shorthand `T?` (ADR-0010)

`T?` ≡ `Option[T]`, valid in EVERY type position (unlike `!`, which marks the
arrow). `?` binds to the type atom just before it and never crosses `->`:

```almide
fn first_even(xs: List[Int]) -> Int? = xs |> list.find((x) => x % 2 == 0)
fn or_zero(v: Int?) -> Int = v ?? 0            // parameter position
type Config = { port: Int? }                   // field position
fn cells(row: List[Int?]) -> Int = ...         // generic-arg position
f: (Int) -> Int?                               // fn slot: a fn RETURNING Option[Int]
on_tick: ((Int) -> Unit)?                      // optional fn VALUE needs parens
pair: (String, Int)?                           // Option of tuple
nested: (Int?)?                                // nested Option (`Int??` lexes as ??)
fn parse_opt(s: String) -> Int?!               // Result[Option[Int], String]
```

`T?` is the canonical spelling: `almide fmt` rewrites `Option[T]` to it.

### Visibility (optional prefix before fn/type)
- `fn f()` — public (default)
- `mod fn f()` — same project only (`pub(crate)` in Rust)
- `local fn f()` — this file only (private)
- Types take the same prefixes (`mod type T = …`, `local type T = …`); a bare `type` is public. There is no `pub type` (E097: delete `pub`)

### Modifiers (order matters): `[local|mod]? effect? fn`

### Predicate: `fn empty(xs: List[T]) -> Bool` (Bool return only)

### Hole / Todo
```
fn parse(text: String) -> Ast = _                     // hole (type-checked stub)
fn optimize(ast: Ast) -> Ast = todo("implement later") // todo with message
```
Both take whatever type the context demands, so the rest of the program keeps
type-checking, and both PANIC if execution reaches them (native: exit 101 —
`not yet implemented: hole at line N` / `not yet implemented: <your message>`).
This is a NATIVE-ONLY workflow: the structural wasm emitter does not support these nodes, so a
program that still contains one walls (`almide run --target wasm` exits 1,
with a diagnostic naming the unsupported shape).
Fill the hole before you build for wasm.

`_` in a **call argument** is a different thing and is rejected (E046):
```
let v = add(_, 10)          // ✗ E046 — not partial application, no `_` sections
let add10 = (x) => add(x, 10)   // ✓ name the missing value with a lambda
```

### Mutable parameters
```almide check
fn incr(mut x: Int) -> Unit = { x = x + 1 }

fn stamp(mut b: Buf, v: Int) -> Unit = bytes.put_int(b, 0, v, U8)  // a helper that fills its caller's buffer

fn main() -> Unit = {
  var n = 5
  incr(n)          // n is now 6 -- mutated in place, not returned
  var buf = bytes.buf(4)   // a `Buf` in a `var`: the writers take `mut b: Buf`
  bytes.append_int(buf, 7, U8)
  stamp(buf, 9)
  println("${n} ${bytes.to_list(buf)}")
}
```
Caller must pass a `var` binding, a field of one, or an element of a `List` in
one (`list.push(grid[0], 1)`, `users[i].rename("ada")`); a `let`, a non-`mut`
parameter, a `Map` entry or a temporary is E032. `mut` can be on any parameter, any position. This is how every
in-place stdlib op works (`list.push`, `list.pop`, `list.clear`, `map.clear`,
`string.push`, `string.clear`, and the whole `bytes` writer family — `push`, `append_*`,
`put_*`, `fill`, `clear`, `copy_from`): the receiver is a `mut`
parameter, so a local buffer is a `var` and a helper that writes its caller's
buffer declares `mut b: Buf` (`Bytes` is a value and is never written in place, E136). Value semantics otherwise: `let c = a` copies,
and a callee cannot reach its caller's binding through a plain parameter.
`f(x, x)` with two `mut` parameters, or `f(r, r.xs)`, is E125: each is copied
in and written back, so one write would be lost. Pass a separate `var`.
A fn with a `mut` parameter is called, never used as a value: `let f = incr`
or `list.map(xs, incr)` is E096, since a function type cannot carry the
write-back. Call it on the `var` (`incr(n)`, or `() => incr(n)` as a value);
in a callback slot, copy into a local `var` and return it:
`list.map(xs, (item) => { var copy = item; incr(copy); copy })`.

## Effects, failure and `!`

### `effect fn` and the `!` at its call sites (ADR-0002 §D6, ADR-0008)

`effect fn f() -> T` touches the world (fs, http, process, random, io, …).
A user-declared effect fn is **always fallible**: a call yields
`Result[T, String]`, even when the body cannot fail. `-> T` is the canonical
spelling — the `effect` already says it can fail.

A pure `fn` may still call `println`, `eprintln`, `panic` and `assert` / `assert_eq` / `assert_ne`: they write or abort, never read, and do not make the fn `effect` (ADR-0022). Every other effect (`fs`, `env`, `io.*`, `http`, `fan`, …) from a pure fn is E006. The stdlib readers are effect fns too: `io.read` / `io.read_exact` / `io.read_to_end` on `io.stdin()!`, `env.args` and the `args` readers (`args.has_flag`, `args.option`, `args.positional`) read stdin or argv, so they need an `effect fn` caller like `io.read_line` does (dialect epoch 8; a pure fn calling one is E006). The one returning `String?` (`args.option`) takes `!` before a default — `args.option("out")! ?? "out.txt"`: `!` propagates the error, `??` defaults the none (#3522).

Read the `!` on an effect call like Swift's `await`: it marks the point where
the world is touched, whether or not this particular call can fail (Almide has
no `await`; this is only the reading). It is Swift's `try`, **not** `try!`:
it propagates the error to the enclosing fn and never traps.

| Call | What to write |
|---|---|
| a user-declared effect fn, or a stdlib one that can fail (`fs.read_text`, …) | `f()!` to propagate · `let _ = f()` to discard on purpose · or `match` on `ok`/`err`. A bare `let x = f()` is E041, a bare statement `f()` is E042 |
| a stdlib effect fn that cannot fail (`random.int`, `io.read_line`, `fs.exists`, …) | the value is plain; a `!` on it is a harmless no-op |
| a stdlib effect fn written in Almide that returns a plain value (`io.stdin()`, `io.stdout()`, `uuid.v4()`, `process.child_pid(c)`, …) | like a user-declared one, a call yields a `Result`: write `!` — `io.write(io.stdout()!, data)!` |

The one rule that is always right: **write `!` on every effect call.** You never
need to know whether a stdlib effect fn can fail to append it.

```almide check
import fs
import random

effect fn roll() -> Int = random.int(1, 6)      // body cannot fail, but a call still yields a Result

effect fn main() -> Unit = {
  let a = roll()!                                // user-declared effect fn: `!` required
  let b = random.int(1, 6)                       // stdlib effect fn that cannot fail: plain Int
  let c = random.int(1, 6)!                      // ...and a `!` on it is a harmless no-op
  let _ = fs.remove("scratch.txt")               // discard an error on purpose
  println("${a} ${b} ${c}")
}
```

### Pure-fallible marker `-> T!` (ADR-0002 Phase 1)

`-> T!` declares a pure fn that can fail: the return IS `Result[T, String]`.
`!` propagates inside (no effect fn needed), and a VALUE tail lifts into
`ok(...)` automatically — write the payload, or write the Result explicitly;
both work:

```almide check
fn parse_port(s: String) -> Int! = int.parse(s)      // pass-through (already a Result)
fn double_port(s: String) -> Int! = int.parse(s)! * 2  // value tail — lifts into ok(...)
fn checked(s: String) -> Int! = {
  let n = int.parse(s)!                              // ! propagates in a T! body
  guard n > 0 else err("must be positive")
  n                                                  // value tail lifts (ok(n) also fine)
}
```

A LAMBDA whose body uses `!` becomes a fallible closure `(A) -> Result[T, E]`
(first-class; as the callback of ANY list / map / set / option HOF —
`list.all(xs, (x) => p(x)!)!`, `map.fold`, `set.map`, `option.map`, … — it
makes the HOF fallible with the first-err form; fn-type slots spell it
`(A) -> B!` or `(A) -> B!E`). Its E comes from the
context — a typed slot `(A) -> B!E`, a typed `let`, the fn its result propagates
into — else from the join of its `!` operands: one shared E stays that E, a
disagreement falls to String (ADR-0021). In test blocks a lambda's `!` stays plain
unwrap. `!` the RETURN MARKER is legal ONLY in return position of a fn
declaration and in fn-type slots.

The marker carries a TYPED error too (ADR-0012 D2): `-> T!E` ≡ `Result[T, E]`
for a NAMED error type E, and `T!` stays the abbreviation of `T!String`. `?`
binds first: `-> B?!E` is `Result[Option[B], E]`. Propagation is unchanged —
`!` never converts E (ADR-0003/0004: branch on structure, not message text);
an E mismatch stays a check error.

```almide check
type ConfigError = | Missing(String) | BadValue(String)
fn load(path: String) -> String!ConfigError = {
  guard path != "" else err(Missing(path))
  "text"                          // value tail lifts into ok(...) with E=ConfigError
}
```

### Unwrap operators
```
expr!              // unwrap Result/Option, propagate the failure (effect fn, or a pure fn returning Result/Option)
expr ?? fallback   // unwrap or use fallback value
expr?              // Result → Option (err → none)
expr?.field        // optional chaining (Option[Record] → Option[FieldType])
o?.x ?? default    // the idiom: read a field if present, else default (ADR-0005; `?.` is Option-only — on a Result write `(r?)?.x`)
```

Each value-level operator is the desugaring of a named stdlib function (ADR-0005):
`x ?? d` ≡ `option.unwrap_or_else(x, () => d)` / `result.unwrap_or_else(r, (_) => d)`
(the fallback is lazy), `r?` ≡ `result.to_option(r)`, `o?.x` ≡ `option.map(o, (v) => v.x)`.
`o?` on a value that is already an Option is a no-op and warns (E056).

### Reading a file that may not exist (ADR-0004 D4)

Absence is a value, not an error — never branch on the error text:

```almide
let cfg = fs.read_text_if_exists(path)! ?? "default"
//  ok(none) = absent (missing parents too) / err = permission, IO — real failures
// family: read_text / read_bytes / read_lines + _if_exists
```

### Error-handling doctrine (ADR-0004)

**Choosing `E` is a layer assignment, not a taste call.** `E = String` is the
**erasure** layer — the *reporting* channel, read by humans and models; it is
the default. A variant `E` is the **refinement** layer — the *branching*
channel, where the program changes behaviour on the content — and it is worth
its cost only inside a **closed domain**: a module or package that takes care
of that error itself. Crossing out of that domain, the variant is **demoted**
back to String, and the demotion is always visible as a `map_err` (there is no
conversion hook, so it cannot happen silently). Full rule:
[docs/specs/result-option-effect.md §8.0](./specs/result-option-effect.md).

**Never branch on the text of an error message** (`string.contains(e, …)`,
`e == "No such file"`) — the text is a report, not an API, and E035 warns.
When a caller must branch on the failure *kind*, that is the signal to
define a variant error type and match on its structure:

```almide
type LoadError = | NotFound(String) | BadValue(String)

match load(p) {
  ok(v)               => v,
  err(NotFound(_))    => default_value,     // branch on structure
  err(BadValue(msg))  => process.exit(1),
}
```

For a kind-independent fallback, don't read the error at all: `load(p) ?? default`.

**Adding context to an error** — the canonical spelling (do not invent
variants; keep `": "` as the separator and `${e}` at the end):

```almide
let cfg = fs.read_text(path) |> result.map_err((e) => "loading config: ${e}")!
// chained calls read as the failure's story:
//   Error: starting server: loading config: No such file or directory

// deliberate replacement is spelled with the discard parameter:
fs.read_text(path) |> result.map_err((_) => "friendly message")
// forgetting ${e} with a NAMED parameter warns (E036) — the original error
// would be silently destroyed
```

## Built-in Protocols
Eq and Hash are automatic (compiler-derived from type structure). No annotation needed.
```
// Eq: all value types support == (except Fn)
let same = color_a == color_b  // just works
```
### Protocols (user-defined conventions)
```
// Define a protocol
protocol Action {
  fn name(a: Self) -> String
  fn execute(a: Self, ctx: Context) -> Result[String, String]
}

// Satisfy via convention methods -- no impl block, this is the only way.
// The checker validates the signature against the protocol (arity, types).
type GreetAction: Action = { greeting: String }
fn GreetAction.name(a: GreetAction) -> String = "greet"
fn GreetAction.execute(a: GreetAction, ctx: Context) -> Result[String, String] =
  ok(a.greeting)

// Use as generic bound
fn run_action[T: Action](action: T, ctx: Context) -> Result[String, String] =
  action.execute(ctx)
```
Built-in conventions (Eq, Repr, Ord, Hash, Codec) are protocols too.

Your own type can meet the built-in handle and message protocols the same
way, with plain method names (never a `__` prefix):

| Protocol | Methods your type writes |
|---|---|
| `Read` | `effect fn T.read(self, max: Int) -> Result[Bytes, String]` |
| `Write` | `effect fn T.write(self, data: Bytes) -> Result[Unit, String]` |
| `Close` | `effect fn T.close(self) -> Result[Unit, String]` |
| `HttpMessage` | `header`, `header_values`, `headers`, `body`, `body_bytes`, `set_header`, `set_body`, `set_body_bytes` |
| `Body` | `fn T.media_type(self) -> String` (a string literal), `fn T.to_bytes(self) -> Bytes` (the body on the wire, kept exactly) |

`io.read` / `io.write` / `io.close`, `http.header` / `http.body` and
`http.response` then take your type. A `Body` whose media type runs script
(HTML, SVG, XML) also declares `@media_owns(...)` on `media_type`, and a
dependency owning one needs the application's `[trust] media` grant (E118).

The first parameter can be named/typed explicitly (`a: GreetAction`) or written as bare `self` (sugar for `self: Self`) — both resolve to the declaring type on a convention method, same as inside a `protocol { ... }` declaration. A mutating receiver is `mut self` (sugar for `mut self: Self`).

### Generic protocols (explicit conformance)
A protocol may take type parameters. A type conforms to ONE instantiation, named at its declaration; a generic fn is bounded by the applied protocol. The call runs that type's own method — nothing else is searched for.
```almide check
protocol Repository[K, V] {
  fn find(self, key: K) -> V?
  fn put(mut self, key: K, value: V) -> Unit
}

type User = { id: Int, name: String }
type Users: Repository[Int, User] = { rows: List[User] }

fn Users.find(self, key: Int) -> User? = self.rows |> list.find((u) => u.id == key)

fn Users.put(mut self, key: Int, value: User) -> Unit = {
  self.rows = (self.rows |> list.filter((u) => u.id != key)) + [value]
}

fn rename[R: Repository[Int, User]](mut repo: R, id: Int, name: String) -> Unit =
  repo.put(id, User { id: id, name: name })

fn lookup[K, V, R: Repository[K, V]](repo: R, key: K) -> V? = repo.find(key)

fn main() -> Unit = {
  var users = Users { rows: [] }
  rename(users, 1, "ada")
  println(lookup(users, 1).map((u) => u.name) ?? "-")
}
```
- Give exactly one type per parameter, at the conformance and in the bound: `Repository[Int, User]`, never bare `Repository`.
- One conformance per protocol per type; wrap the type for a second instantiation.
- An implementation matches the protocol method's `effect` and `mut` exactly.
- A protocol from another module is named with the module, like a type: `[R: ports.Repository[K, V]]`, `type Mem: ports.Repository[Id, User]`.
- A protocol is a bound, not a type: `List[Repository[Int, User]]` is an error.

## Expressions

### If (an omitted `else` returns Unit)
```
if cond then expr else expr
if a then x else if b then y else z
```
**`if` without `else` returns Unit.** Use `guard` for early return instead.

### Match (exhaustive, supports guards)
```
match subject {
  Pattern => expr,
  Pattern if guard_cond => expr,
  _ => expr,
}
```

### Patterns
```
_                          // wildcard (match only — NOT a valid variable name)
name                       // bind
ok(inner) / err(inner)     // Result
some(inner) / none         // Option
TypeName(args...)          // constructor
TypeName{ field1, field2 } // record pattern
literal                    // int, float, string, bool
a | b | c                  // or-pattern: any alternative matches (binder-free)
[h, ..t]                   // list-rest: len >= 1, t binds the tail (a list)
[a, b, ..]                 // rest ignored: len >= 2, rest slot is LAST-only
c @ Circle(r)              // as-pattern: c binds the whole, r the payload
```
**`_` can appear in match patterns, `let _ = x` (discard), `for _ in xs`, and lambda params `(_ ) => expr`.**

**NOT supported in patterns:** no range patterns (`1..5`), no rest anywhere but the LAST list slot (`[..t, x]` refuses). Or-pattern alternatives (`"a" | "an" | "the" => …`) ARE supported at the top of an arm, but cannot bind variables — write separate arms when the body needs the payload. List-rest (`[h, ..t]`) IS supported and is the idiomatic head/tail split:

```almide check
fn sum(xs: List[Int]) -> Int = match xs {
  [] => 0,
  [h, ..t] => h + sum(t),
}

fn main() -> Unit = println(int.to_string(sum([1, 2, 3])))
```

### Lambda
```
(x) => expr
(x, y) => expr
items.map((x) => x + 1)

// multi-line: use a block as the body
let f = (x) => {
  let y = x * 2
  y + 1
}

// a tuple parameter: destructure it with a pattern
pairs |> list.map(((a, b)) => a + b)
// map callbacks take the entry as ONE (K, V) tuple
map.filter(m, ((k, v)) => v > 0)
map.fold(m, 0, (acc, (k, v)) => acc + v)
// where the ONLY parameter is a tuple, its elements may be written as separate parameters
map.filter(m, (k, v) => v > 0)
```

**Lambdas and effects**: a lambda inherits the enclosing fn's effect
capability — one rule for every higher-order callee (`list.map`, …). Inside
an `effect fn`, a lambda may call effect fns, but their results stay
**explicit `Result` values** (auto-`?` never crosses a closure boundary):
handle them with `?? fallback` or `match`, or use `!` to propagate into the
**lambda's own** failure channel — never the enclosing function's. A `!` in
an ordinary lambda infers a fallible lambda and lifts its value tail into
`ok(...)`; an explicit effect-typed slot is not required. Test-block lambdas
instead retain test unwrap semantics. In a pure fn, calling an effect fn
inside a lambda is an error; pure fallible lambdas are allowed. Exception: metered regions
(`fan.bounded` / `fan.min` bodies) are pure by design, so effect calls are
rejected there even inside an effect fn.

**Effect fn-typed slots** (`effect (A) -> B`): a HOF can declare that its
callback runs effects — `effect fn serve(port: Int, handler: effect
(HttpRequest) -> HttpResponse) -> Unit`. A lambda checked against an
`effect (…) -> …` slot gets full effect-fn body ergonomics: effect calls are
permitted and `!` propagates (into the handler's own failure channel — a
failing `http.serve` handler becomes the 500 response). Both spellings are
accepted uniformly:

```
http.serve(8080, (req) => {
  let body = fs.read_text("index.html")!   // ← `!` works: the slot is effect-typed
  http.response(200, body)
})!
```

Calling an effect fn-typed VALUE is itself an effect call (`h(x)!` inside the
HOF); doing it from a pure fn is E006. An effect fn passed as an argument —
`list.map(xs, fs.read_text)`, `apply(fs.read_text, p)` — makes the call an
effect call (a bare fn-type parameter is transparent), so from a pure fn it
is E006 too. A pure fn that runs an effect fn it reached through a value — a
record field, a list element, a closure an effect fn built — is E109: the
effect bit rides the value, so mark the fn `effect fn` (#4151). A plain `(A) -> B` slot still rejects
fallible lambdas (E005) — declare the slot `(A) -> B!` or `effect (A) -> B`.
The bare arrow form is the canonical spelling; `almide fmt` normalizes the
legacy `fn(A) -> B` to it.

NAMED fns work as slot values the same way lambdas do (#1148): an effect fn
referenced as a value is a `(A) -> Result[B, String]` closure — bind it
(`let h: effect (String) -> Int = parse_pos`, annotation optional), pipe into
it (`(s |> h)!`), or pass it to an effect slot directly. A PURE named fn also
fills an effect slot (its result is ok-wrapped). UFCS method syntax does not
apply to fn values (`x.h()` is E002 — write `h(x)` or `x |> h`).

A closure may not capture a `var` whose type can hold a function (E141): the
closure could end up inside the `var` it holds, and that memory would never be
freed. A function that calls itself is a top-level `fn`. To read such a `var`
in a closure, bind it first (`let now = hooks`).

### Block (last expression is the value)
```
{
  let x = 1
  let y = 2
  x + y
}
```

### For...in loop
```
for x in xs {
  println(x)
}

for (k, v) in config {
  println(k + " = " + v)
}

for (i, (name, score)) in list.enumerate(pairs) {   // tuples nest, as in `let`
  println("${i} ${name} ${score}")
}
```

A loop over a Map gives `(key, value)` entries in insertion order, so one name
binds the whole pair, not the key. For the keys alone, loop over `map.keys(m)`:

```almide check
fn main() -> Unit = {
  let stock = ["pear": 5, "apple": 2]
  for (name, n) in stock { println("${name} ${n}") }
  for name in list.sort(map.keys(stock)) { println(name) }
}
```

### While loop
```
var i = 0
while i < 10 {
  println(int.to_string(i))
  i = i + 1
}
```

### Range
```
0..<5           // [0, 1, 2, 3, 4]  (exclusive end)
1...5           // [1, 2, 3, 4, 5]  (inclusive end)
for i in 0..<n { ... }   // optimized: no list allocation
let xs = list.map(0..<10, (i) => i * i)  // range as List[Int]
```
Prefer `for i in 0..<n` whenever the iteration count is known up front (thread state with `var`); loops support `break` / `continue`. Use recursion for recursive data or state transitions when that expresses the algorithm more clearly — see "✗ counted recursion".

### Pipe
```
text |> string.trim |> string.split(",")   // = string.split(string.trim(text), ",")
xs |> list.filter((x) => x > 0)            // the left side is always argument 1
```
There is no pipe placeholder: `xs |> list.filter(_, f)` is E046 — drop the `_`.
For any other argument position, pipe into a lambda: `x |> (v) => f(a, v)`.

### Record & Spread
```
{ name: "alice", age: 30 }
{ ...base, name: "bob" }
User { name: "alice" }     // named record construction — canonical form
User(name: "alice")        // alias: named-argument call syntax, normalized to the brace form
User("alice")              // WRONG: records take named fields, not positional (E021)
```
A spread's base is a record. In a generic fn, bound the type parameter with a
record shape: `fn copy[A: { .. }](x: A) -> A = { ...x }`. A spread of a bare
`A` (or one with only a protocol bound) is E122.
The paren alias also works for matching a plain record type (`User(name) => ...`).
It does **not** work for a variant's record-payload case — `Circle { radius }` (a
case of `type Shape = Circle { radius: Float } | ...`) only matches as
`Circle { radius }`, never `Circle(radius)` (E021).

### List
```
[1, 2, 3]
[]                         // empty list (there is NO list.new())
xs[0]                      // index read
xs[i] = value              // index write (var only)
grid[i][j] = value         // also past an index: ps[i].name = v
xs |> list.find_map(f)     // first some(..) that f gives, or none — f is not called past the hit
```

### Map
```
["a": 1, "b": 2]          // map literal
[:]                        // empty map (requires type annotation)
let m: Map[String, Int] = [:]
m["key"]                   // index read (returns Option[V])
m["key"] = value           // index write (var only)
```

Set members and Map keys compare with the collection key equality: every NaN
is one key and `-0.0` is the key `0.0`, also inside List / tuple / record /
variant / Option components (`set.from_list([nan, nan, 0.0, -0.0])` has 2
members; the first-stored member stays). `==` stays IEEE (`nan == nan` is
false), and so do `list.contains` / `index_of` / `unique` / `dedup`.

### String interpolation
```
"hello ${name}, result=${1 + 1}"
```
Numbers, `Bool` and `String` print their value; a `List`, `Map`, `Set`,
`Option`, `Result`, tuple, record or variant prints its Almide-literal form
(`[1, 2]`, `["a": 1]`, `some(3)`, `P { n: 1 }`). A value with no string form —
`Bytes`, `Unit`, `Matrix`, a Handle, a function value, or a container
holding one — is [E089](diagnostics/E089.md): interpolate what you mean
(`${bytes.to_list(b)}`, `${matrix.to_lists(m)}`, `${f(x)}`). A type that
declares `fn T.repr` prints through it whatever it holds, so a record with a
function field interpolates once it declares one.

### String escapes
```
"\n \t \r \\ \" \$"   // newline, tab, return, backslash, quote, dollar
"\x1b"                // \xNN  — two hex digits, codepoint 0x00..0xFF (ESC here)
"\u{1F600}"           // \u{…} — 1..6 hex digits, any Unicode scalar (😀)
```
A malformed numeric escape (e.g. `\xzz`, `\u{}`) is left literal.

### Heredoc (multi-line strings)
```almide check
let sql = """
  SELECT *
  FROM users
"""
// Leading whitespace stripped based on minimum indent
// Interpolation ${expr} works the same
// Raw heredoc: r"""...""" (no escapes)
```

## Statements

### Top-level let (module-scope constant)
```almide check
let PI = 3.14159265358979323846
let MAX_RETRIES = 3
let GREETING = "Hello"
```
Top-level `let` is evaluated at compile time (const) or via `LazyLock` (for non-const expressions like String).

### let / var
```
let x = 1                   // immutable
let x: Int = 1              // with type annotation
var y = 2                   // mutable
y = y + 1                   // reassign (var only)
f([]: List[Int])            // type ascription in call args
f([:]: Map[String, Int])    // typed empty map in call args
```

### Destructuring
```
let { name, age } = user    // record destructure (1 level only)
var (x, y) = pair           // var takes the let patterns; every name is a var
```

### Processing a file line-by-line (large files)

`fs.read_lines` materializes the whole file — fine for small files, a memory
wall for big ones. Aggregation over a large file is `fs.fold_lines`
(O(longest line) memory, same line semantics as read_lines):

```almide
// ✓ aggregate: fold_lines carries the accumulator through; split_once +
//   map.upsert is the hot-loop form (one lookup, no List, no re-split)
let stats = fs.fold_lines(path, map.new(), (acc, line) =>
  match string.split_once(line, ";") {
    some((key, _)) => map.upsert(acc, key, 1, (n) => n + 1),
    none => acc,
  })!

// ✓ side-effecting walk: for_each_line (callback may mutate captured vars —
//   but keep MAP accumulation on fold_lines: reading a Map captured in a
//   closure clones it per read)
var count = 0
fs.for_each_line(path, (line) => { count = count + 1 })!

// ✓ FALLIBLE body: the callback's `!` instantiates the fallible form here too
//   (first-err short-circuit, ADR-0006) — the callback is never called again
//   after the failing line. Same name, one extra `!`.
let totals = fs.fold_lines(path, map.new(), (acc, line) => add_row(acc, line)!)!

// ✗ avoid for large files: fs.read_lines(path)! |> list.fold(...)
```

The partitioned walkers (`fs.fold_lines_range` / `fs.fold_lines_chunked`) have
NO fallible form — a partitioned walk has no defined first err — so an erring
chunk body handles its own error.

`result.collect` / `collect_map` are REMOVED (ADR-0007 — the name promised Rust's first-err short-circuit and did the opposite). Collect every error with partition:

```almide
let (oks, errs) = result.partition(results)
if list.is_empty(errs) then ok(oks) else err(errs)   // Result[List[T], List[E]]
```

### Guard (early return / loop break)
```
guard x > 0 else err("must be positive")
guard fs.exists(path) else err(NotFound(path))

// with block body:
guard not fs.exists(path) else {
  println("already exists")
  ok(())
}
```

### guard let (unwrap or exit early)
`guard let x = r else E` binds the Ok/Some payload of `r` as `x` for the rest of
the block; on err/none the function returns `E`. To use the error, write the
else as a match arm: `else err(e) => E` (`e` has the Result's error type; an
Option's arm is `else none => E`, the same as `else E`). One failure arm only:
to split errors into cases, write a `match`.

The function returns `E` wherever the block stands: a block bound by `let`, an
arm of a bound `if` / `match`, a call argument, an operand, a list, tuple or
record element, an `if` / `while` condition, a `for` range. Inside a lambda,
`E` is what the lambda returns.

```almide check
fn mk(n: Int) -> Result[Int, String] = if n > 0 then ok(n) else err("neg")

fn work(n: Int) -> Int = {
  let k = int.abs({
    guard let v = mk(n) else -1   // work(-5) returns -1; the lines below do not run
    v + 1
  })
  println("after")
  k * 10
}

fn main() -> Unit = println(int.to_string(work(-5)))
```

```almide check
type ConfigError = | Missing(String) | BadPort(Int)

fn describe(e: ConfigError) -> String = match e {
  Missing(k) => "missing ${k}",
  BadPort(p) => "bad port ${int.to_string(p)}",
}

fn find_port(m: Map[String, Int]) -> Result[Int, ConfigError] = match map.get(m, "port") {
  some(p) => if p > 0 then ok(p) else err(BadPort(p)),
  none => err(Missing("port")),
}

fn status(m: Map[String, Int]) -> String = {
  guard let port = find_port(m) else err(e) => "404 ${describe(e)}"   // e: ConfigError
  "200 port ${int.to_string(port)}"
}

fn main() -> Unit = println(status(map.from_list([("port", 80)])))
```

`guard let x else E` is short for `guard let x = x else E` (`x` is a local or
parameter holding an Option or Result). `guard var` makes the binding mutable.
Both combine with the failure arm.

```almide check
fn greeting(name: Option[String]) -> String = {
  guard var name else { "hello, stranger" }   // name: String from here on
  name = string.to_upper(name)
  "hello, ${name}"
}

fn parse_twice(s: String) -> Result[Int, String] = {
  let n = int.parse(s)
  guard let n else err(e) => err("not a number: ${s}")
  ok(n * 2)
}

fn main() -> Unit = {
  println(greeting(some("ann")))
  println(greeting(none))
  let doubled = parse_twice("21") ?? 0
  println(int.to_string(doubled))
}
```

## Concurrency & deterministic time (fan)

All `fan.*` forms require an `effect fn` context. There is NO `async`/`await` in Almide.

```
// Dynamic mappers — a list + one callback returning Result (the mapper matrix
// covers every A→B pairing with A, B in {Int, Float, String}):
let results = fan.map(urls, (u) => http.get(u))!          // Result[List[B], String]: EVERY element runs, the lowest-index Err propagates
// Natively up to 64 elements or arms wait at once, in every form: fan { }, fan.map, fan.settle (http, net, fs
// reads, env.sleep_ms). A fan that writes a file, reads stdin, uses kv or starts a process runs one element
// at a time, in list order; so does an effect callback on wasm, except that
// `almide run --target wasm` overlaps the first http.get / http.request of each element or arm.
let report  = fan.settle(jobs, (j) => run(j))             // List[Result[B, String]]: EVERY element's Result, Errs captured
// The first Ok in LIST order is NOT a fan form: it is sequential, so it is list.find_map
// (`?` turns an element's Err into none, so the element is skipped; later elements never run)
let winner  = list.find_map(mirrors, (m) => fetch(m)?) ?? fb   // B: first Ok in LIST order; fb when every element fails
// The callback may be an EFFECT fn, in either spelling — an inline lambda that
// calls one, or a bare effect-fn value. Same rule as the block heads' arms.
let checked = fan.map(paths, read_meta)                   // read_meta: an `effect fn`, passed by name
// To stop at the FIRST failure instead, write a `for` loop with `!` — `fan.map` never stops early.
// A heavy PURE callback (over scalars, Strings or Lists) is parallelised (a thread per core, results in list
// order) ONLY by writing `fan.map` / `fan { list.map(...) }` — the compiler never threads
// an implicit `|>` chain (those are fused sequentially).
let sums = fan.map(chunks, (c) => ok(heavy(c)))!            // parallel natively; sequential and byte-identical on wasm

// fan { } — named arms run in parallel natively; the value is a record read by name
// (see the record form below). Unnamed arms give a tuple: `let (a, b) = fan { f()!, g()! }`
// Block heads — arms separated by `,` or newline (`fan { }` and fan.settle run them in parallel natively;
// fan.min(compute…) runs them in source order, fan.min(duration…) at once)
// (`;` between arms is an error: it means sequencing, and stays legal only
//  INSIDE a block arm — `{ let x = f(); g(x) }`)
let all   = fan.settle { job_a(), job_b() }               // TUPLE of per-arm Results (heterogeneous arms allowed)
// The first Ok in SOURCE order is a `??` chain, not a fan form: the right side runs only
// when the left side failed, so later candidates never run once one succeeds
let first = fetch_a() ?? fetch_b() ?? fallback            // T: first Ok in SOURCE order (not the first to finish)

// fan.min(clock) — pick ONE arm by the clock you pass; the clock argument is REQUIRED
// (it says what "least" is measured on; `fan.min { 3, 5 }` would read as the smallest value)
let w = fan.min(compute.us(50)) { a(), b() } ?? -1          // Compute: the Ok that spent the LEAST deterministic compute; tie → source order; arms over budget are excluded; arms are PURE
let p = fan.min(duration.s(2)) { ask(main), ask(mirror) } ?? cached   // Duration: the first to SUCCEED in real time; arms may do I/O; one deadline for all; losers are stopped and awaited, and what they printed is dropped
let q = fan.min(duration.s(2), hosts, (h) => ask(h)) ?? cached        // the same over a list. `almide run --target wasm` overlaps http.get / http.request / env.sleep_ms; arms with other waits run in source order there

// Budget: a deterministic compute-time limit on ONE body, built with compute.* constructors
let r = fan.bounded(compute.ms(100)) { work(input) } ?? -1   // Err if work exceeds 100ms of deterministic compute

// Mapper form: fan.min(clock, xs, f) races ONE pure lambda over a dynamic list (winner = cheapest, tie → list order)
let n = fan.min(compute.us(50), xs, (x) => ok(solve(x))) ?? fallback  // mapper returns Result: err(...) disqualifies; per-element budget

// Wall-clock deadline (oracle tier): checked cooperatively at charge sites
let t = fan.timeout(duration.ms(5000)) { work(input) } ?? -1 // Err if the wall deadline fires first (the body may do I/O: a request, a sleep or a child process ends at the deadline)
```

### fan record form — parallel fields, read by name

`fan { name: expr, … }` runs its fields as parallel siblings and yields the
anonymous record `{ name: value, … }`. Removing `fan` gives the same output and
value (fields print in source order) for what fields compute and print and for
`@ordered` operations; wall-clock time, non-ordered shared state and fields
that wait on each other are outside that promise. A fallible field must say `!`: the
field's Err is the whole block's Err — every field still runs, and the first
Err in source order wins. A Result field without `!` is E041. Sibling fields
are not in scope inside the block.

```almide check
effect fn add(a: Int, b: Int) -> Result[Int, String] = ok(a + b)

effect fn mul(a: Int, b: Int) -> Result[Int, String] = ok(a * b)

effect fn main() -> Unit = {
  let r = fan {
    sum: add(3, 4)!
    product: mul(3, 4)!
    label: "3 and 4"
  }
  println(r.label + ": " + int.to_string(r.sum + r.product))
  let { sum, product } = fan {
    sum: add(1, 2)!
    product: mul(1, 2)!
  }
  println(int.to_string(sum * product))
}
```

### Time constructors (closed set)

Two clock types, six units each — `ns / us / ms / s / min / h`:

```
compute.ms(100)     // Compute — deterministic compute-time (fan.bounded budgets, fan.min's deterministic clock)
duration.ms(5000)   // Duration — wall-clock time (fan.timeout deadlines; fan.min's real-time clock)
```

- A bare `Int` is NEVER a time: `fan.bounded(5000) {...}` is a type error — write `compute.ms(5000)`
- `Compute` and `Duration` do not mix: `fan.bounded(duration.ms(5)) {...}` is a type error
- There is no literal suffix: `100ms` does not parse — write `compute.ms(100)`
- A negative argument aborts at runtime (`Error: negative time: ...`); an overflowing construction saturates to the maximum
- `fan.min(compute…)` / `fan.bounded` results are deterministic: same program + same inputs = same winner/verdict on every target and every machine, within one meter version (the charge table and its calibration are versioned; a change is announced with the version)
- The clock TYPE decides the tier: `compute.*` means a pure body, the same answer everywhere; `duration.*` means the oracle tier — the verdict is a host input, recorded and replayed with ω
## scoped — a declared reclamation boundary

`scoped { ... }` declares where the storage a block allocates ends; `scoped fn`
makes "may run inside a region" part of a worker's signature. Both are checked
obligations, not hints — the value of the block is the value of its body, and a
shape outside the admitted fragment is refused at check time on both targets.

```almide check
type Chain = Nil | Cons(Int, Chain)

scoped fn build(n: Int, acc: Chain) -> Chain =
  if n == 0 then acc else build(n - 1, Cons(n, acc))

scoped fn total(c: Chain, acc: Int) -> Int =
  match c {
    Nil => acc,
    Cons(h, t) => total(t, acc + h),
  }

fn sum_to(n: Int) -> Int = scoped { total(build(n, Nil), 0) }

fn main() -> Unit = println(int.to_string(sum_to(100)))
```

- Admitted inside: scalars (`Int`/`Float`/`Bool`/`Unit`), variant types over
  scalars declared in the same file, records of scalars, tuples and `Option`
  of those; calls to other `scoped fn`, constructors, and `int`/`float`/`math`/
  `bool` members
- Only a scalar crosses the boundary — a value built inside is **E086**
- A callee that is not `scoped fn`, a global, `println`, a lambda, a captured
  heap value, `!` / `?` / `guard` — **E087**
- A single non-tail self-call or mutual recursion — **E088** (carry an
  accumulator; a tree walk with two self-calls per arm is admitted)
- `scoped` is contextual: a variable named `scoped` still works, and
  `match scoped { ... }` still matches on it

## Test
```
test "description" {
  assert_eq(add(1, 2), 3)
  assert(x > 0)
  assert_ne(a, b)
}
```

`almide test` with no argument, inside a project (an `almide.toml` in the current directory), runs every `.almd` file holding a `test` block anywhere under the project root, `src/` included. It skips dot directories, `target/`, `node_modules/` and any directory that holds an `.almideignore` file. Name a file or directory to run just that.

### Testing effect fn error cases

In test blocks, `effect fn` calls return `Result[T, String]` — no auto-unwrap. Use `!` for the value, or assert on `ok`/`err` directly:

```almide check
effect fn validate(n: Int) -> Int = {
  guard n > 0 else err("bad")!
  n
}

test "ok value" { assert_eq(validate(5)!, 5) }          // explicit unwrap
test "ok result" { assert_eq(validate(5), ok(5)) }      // Result-aware
test "err" { assert_eq(validate(-1), err("bad")) }      // natural
```

### Testing that code aborts

`testing.assert_aborts(expected, () => …)` runs only the closure, in a child process (native) or a fresh instance (wasm), and passes when it aborts with text containing `expected` — `panic`, an index out of bounds, a division by zero, a failed assert. The test goes on after it. The closure is a lambda written in the call that captures nothing of the test (E098), and the call sits directly in a `test` block (E099). There is no `assert_throws` (removed at dialect epoch 14).

```almide check
import testing

fn nth(xs: List[Int], i: Int) -> Int = xs[i]

test "aborts" {
  testing.assert_aborts("index out of bounds", () => nth([1, 2, 3], 5))
  testing.assert_aborts("PANIC: oh no", () => panic("oh no"))
  assert_eq(nth([1, 2, 3], 0), 1)
}
```

## Built-in functions
```
println(s)                 // print line to stdout
eprintln(s)                // print line to stderr
assert_eq(a, b)            // assert equal
assert_ne(a, b)            // assert not equal
assert(cond)               // assert true
panic(msg)                 // abort: message on stderr, exit 1
```
**There is no `print` function.** Use `println` for all output (including error messages to user).
All six are callable from a pure `fn` — output and aborts do not need `effect`.
`eprintln` is for debug/internal errors only — user-facing messages MUST use `println`.

### Stdin & parsing
```almide check
import io                                     // io is NOT auto-imported
effect fn main() -> Unit = {
  let line = io.read_line() ?? ""             // String? — none at end of input; it cannot fail, so NOT a Result
  let n = int.parse(string.trim(line)) ?? 0   // int.parse(s) -> Result[Int, String]
  println(int.to_string(n))
}
```
`io.read_line()` reads one stdin line with the trailing newline stripped and returns
`String?`: `none` at end of input, `some("")` for an empty line. It requires an `effect fn`
caller. For bytes, read a handle: `io.read(io.stdin()!, n)!`, `io.read_to_end(io.stdin()!)!`. `int.parse` / `float.parse` return `Result` — unwrap with
`??`, `!` in a fallible context, or `?`. There is no `int.from_string`.

## Entry point
```almide check
import env
import fs

effect fn main() -> Unit = {
  let args = env.args()              // command-line args, without the program name
  let name = list.get(args, 0) ?? "world"
  let content = fs.read_text("config.txt")!   // propagate error with !
  println("Hello, ${name}: ${content}")
}
```
`io`, `fs`, `env`, `process`, `http` and `json` each need their own `import` line, in a
single-file program too; the [module table](#standard-library-modules) says which modules do.
`effect fn main()` is auto-wrapped to return `Result<(), String>`. No need to write `ok(())` or `-> Result[...]`.
Write `effect fn main()` only when `main` does a real effect (reads, files, network, `fan`, `!`); a `main` that only computes and prints is `fn main() -> Unit`.

**Temp files**: create them with `fs.create_temp_file(prefix)` /
`fs.create_temp_dir(prefix)` — never a fixed name under `fs.temp_dir()`.
The temp dir is shared, so a fixed name is one another user can create
first (as a symlink to your file). The create functions pick a random name,
create it exclusively (an existing entry is never reused or followed) and
make it private to you; they return the path. `fs.temp_dir()` is a
location, not a safe name. Never hardcode `/tmp` either: it does not exist
on Windows.

```almide
let path = fs.create_temp_file("report")!
fs.write_text(path, data)!
```
Command-line arguments are accessed via `env.args()` (not main parameters); argv[0], the program name, is not in the list.

## Operators (precedence high→low)
Every binary operator follows one widely used precedence order (dialect 16):

| level | operators | associativity |
| --- | --- | --- |
| postfix | `.f` `.0` `f(…)` `xs[i]` `!` `?` `?.` | — |
| prefix | `-` `not` | prefix |
| composition | `>>` | left |
| power | `^` (`**` also accepted) | right |
| multiplication | `*` `/` `%` | left |
| addition | `+` `-` | left |
| range | `..<` `...` | none (a chain is an error) |
| pipe | `\|>` | left; the right side is one stage |
| fallback | `??` | right |
| comparison | `==` `!=` `<` `>` `<=` `>=` | none (a chain is an error) |
| conjunction | `and` | left |
| disjunction | `or` | left |

`^` is exponentiation (right-associative). `+` is concatenation for strings and lists (overloaded with addition). XOR is available as `int.bxor(a, b)`.

`??` sits below the arithmetic and `|>`: `x ?? 0 - 1` is `x ?? (0 - 1)`, `s + b ?? 0` is `(s + b) ?? 0`, and `xs |> list.first ?? 0` is the pipe's result or `0`. It sits above the comparisons: `x ?? 0 == n` is `(x ?? 0) == n`.

`|>` is asymmetric: its right-hand side is a single call/compose chain, so any operator after it applies to the piped result — `xs |> list.map(f) + ys` is `(xs |> list.map(f)) + ys`, and `xs |> f >> g` pipes into the composition `f >> g`.

Before dialect 16, `??` bound tighter than every binary operator (`x ?? 0 - 1` was `(x ?? 0) - 1`). In a file without a `@dialect(16)` stamp, a `??` whose grouping changed is error E120 until parentheses say which reading is meant; `almide fix` adds the ones that keep the old reading. With parentheses both readings are plain:

```almide check
fn count_after(m: Map[String, Int], k: String) -> Int = (map.get(m, k) ?? 0) + 1

fn or_minus_one(x: Option[Int]) -> Int = x ?? (0 - 1)

fn main() -> Unit = {
  let m = ["a": 1]
  println(int.to_string(count_after(m, "a")))
  println(int.to_string(or_minus_one(none)))
}
```

A file stamped `@dialect(16)` is read with the new grouping without the check:

```almide check
@dialect(16)

fn or_minus_one(x: Option[Int]) -> Int = x ?? 0 - 1

fn total(xs: List[Int]) -> Int = xs |> list.first ?? 0

fn main() -> Unit = {
  println(int.to_string(or_minus_one(none)))
  println(int.to_string(total([4, 5]) * 2))
}
```

## UFCS
Method syntax supplies the receiver as argument 1: for example,
`xs.map(f)` resolves to `list.map(xs, f)`, and an ordinary user function
`fn twice(n: Int) -> Int` can be called as `n.twice()` without an attribute.
This is not an unconditional equivalence between every `f(x, y)` and
`x.f(y)`: function-valued record fields, the receiver's stdlib module,
conventions/protocols, ordinary user functions and the type's defining module
are resolved in that order. See [UFCS resolution](../crates/almide-frontend/src/check/calls_ufcs.rs).

## Standard library modules

Current function signatures and counts: [generated standard-library reference](stdlib/README.md).
The table below is a navigation guide, not a second API inventory.

| Module | Description | Import |
| --- | --- | --- |
| [string](stdlib/string.md) | String manipulation | auto-imported |
| [list](stdlib/list.md) | List operations | auto-imported |
| [map](stdlib/map.md) | Map (dictionary) operations | auto-imported |
| [set](stdlib/set.md) | Set operations | auto-imported |
| [deque](stdlib/deque.md) | Double-ended queue: push/pop at both ends | auto-imported |
| [heap](stdlib/heap.md) | Priority queue, least first | auto-imported |
| [int](stdlib/int.md) | Integer arithmetic and bitwise | auto-imported |
| [float](stdlib/float.md) | Floating-point operations | auto-imported |
| [bool](stdlib/bool.md) | Parse, compare and print booleans | auto-imported |
| [value](stdlib/value.md) | Dynamic value manipulation | auto-imported |
| [result](stdlib/result.md) | Result type operations | auto-imported |
| [option](stdlib/option.md) | Option type operations | auto-imported |
| [json](stdlib/json.md) | JSON parsing and querying | `import json` |
| [math](stdlib/math.md) | Mathematical functions | auto-imported |
| [regex](stdlib/regex.md) | Regular expressions over a compiled `Regex` (`regex.new(pat)` / `regex.compile(pat)`) | `import regex` |
| [datetime](stdlib/datetime.md) | Date and time | auto-imported |
| [compute](stdlib/compute.md) | Deterministic compute-time constructors (fan budgets) | auto (checker surface) |
| [duration](stdlib/duration.md) | Wall-clock time constructors | auto (checker surface) |
| [bytes](stdlib/bytes.md) | Binary data | auto-imported |
| [matrix](stdlib/matrix.md) | 2D matrix operations | auto-imported |
| [testing](stdlib/testing.md) | Test assertions | `import testing` |
| [fs](stdlib/fs.md) | File system | `import fs` |
| [env](stdlib/env.md) | Environment and system | `import env` |
| [process](stdlib/process.md) | Child processes (`process.ProcessCommand` + `output` / `run` / `start`), exit, signals | `import process` |
| [io](stdlib/io.md) | Standard streams; `read` / `write` / `close` over any handle | `import io` |
| [net](stdlib/net.md) | TCP, UDP, name lookup, IP addresses | `import net` |
| [unix](stdlib/unix.md) | Unix-domain sockets, descriptor passing, shared memory | `import unix` |
| [uuid](stdlib/uuid.md) | RFC 9562 UUIDs: v4, v7, parse, compare | `import uuid` |
| [http](stdlib/http.md) | HTTP client and server; `HttpRequest` and `HttpResponse` share `header` / `headers` / `body` / `set_header` / `set_body` | `import http` |
| [random](stdlib/random.md) | Random number generation; for secrets use `random.bytes` | `import random` |

### Regex: compile once, pass the `Regex` first

Every `regex` operation takes a `Regex`, never a pattern string. `regex.new` takes
a literal pattern (checked by `almide check`, E102; a refused one aborts);
`regex.compile` takes one built at run time and answers `err(reason)`. A
capture group that took no part is `none`.

```almide check
import regex

fn main() -> Unit = {
  let digits = regex.new("[0-9]+")
  println(regex.find(digits, "order 66") ?? "none")
  println(regex.find_all(digits, "1 22 333") |> list.join(","))
  let date = regex.new("(\\d+)-(\\d+)(-x)?")
  let groups = regex.captures(date, "2026-10") ?? []
  println(groups |> list.map((g) => g ?? "-") |> list.join("|"))
  match regex.compile("a(b") {
    ok(_) => println("valid"),
    err(reason) => println(reason),
  }
  println(regex.replace_with(digits, "a1b22", (cs) => "<${(list.get(cs, 0) ?? none) ?? ""}>"))
}
```

## JSON & the wire

Typed Codec is the default path for ALL JSON work. The dynamic `json.*` API
(29 functions) is for exploration and schemaless passthrough only — if you
know the shape, declare a type.

**Rule 1 — wire types use wire names.** A type that describes a foreign JSON
format mirrors the format's field names verbatim, even when they break Almide's
snake_case convention. The type IS the documentation of the wire; no renaming
layer exists to misremember:

```almide check
type OtlpSpan: Codec = {
  traceId: String,           // camelCase because the WIRE says traceId
  spanId: String,
  parentSpanId: Option[String],  // none = key omitted (proto3 unset)
  startTimeUnixNano: String,
}
// send:    http.request("POST", url, json.stringify(OtlpSpan.encode(s)), [("Content-Type", "application/json")])!
// receive: OtlpSpan.decode(json.parse(body) ?? value.null())
```
Domain logic that wants Almide-shaped names defines its own type and maps in
plain code (a constructor call — the checker verifies every field). Use the
field alias `name as "wire": T` ONLY for keys that cannot be Almide
identifiers (`@type`, `$ref`, `user-id`).

**Rule 2 — none omits the key.** Encode drops a `none` Option field entirely
(no `null`); decode folds a missing key or explicit `null` back to `none`.
`decode(encode(x)) == x` always. Fields with `= default` values stay emitted.
Default values are supported for scalar (`Int`/`Float`/`Bool`/`String`),
`Option[T]`, and `List[<scalar>]` fields; a default of any other type is
rejected at the native build today (#1520 widened the list family).
This matches proto3 JSON, so protobuf-defined APIs (OTLP etc.) work directly —
and a proto3 `oneof` is just an all-Option mirror type:

```almide
type AnyValue: Codec = {
  stringValue: Option[String] = none,
  intValue: Option[String] = none,    // proto3 JSON: int64 rides as string
  boolValue: Option[Bool] = none,
}
AnyValue { stringValue: some("hi") }  // → {"stringValue":"hi"} — exactly one key
```

**Rule 3 — `Value` is the escape hatch.** A `Value` field passes through
verbatim in both directions (nested docs, explicit nulls). `Option[Value]` is
the ONE place absent and null differ: missing → `none`, explicit `null` →
`some(value.null())` — use it for RFC-7386-style patch semantics.

**Rule 4 — foreign variant shapes are hand-written codecs.** The derived
variant form is externally tagged (`{"Click": {...}}`). For an API that tags
internally (`{"type": "click", ...}`), give each case its own Codec record and
hand-write only the dispatch — the convention methods compose with every
derived Codec automatically:

```almide check
type Click: Codec = { x: Int, y: Int }
type Scroll: Codec = { dy: Int }
type Event = | C(Click) | S(Scroll)

fn Event.encode(e: Event) -> Value = match e {
  C(c) => value.merge(Click.encode(c), value.object([("type", value.string("click"))])),
  S(s) => value.merge(Scroll.encode(s), value.object([("type", value.string("scroll"))])),
}
fn Event.decode(v: Value) -> Result[Event, String] = {
  let tag = value.as_string(value.get(v, "type")!)!
  match tag {
    "click"  => result.map(Click.decode(v), (c) => C(c)),
    "scroll" => result.map(Scroll.decode(v), (s) => S(s)),
    _ => err("unknown Event tag: ${tag}"),
  }
}
// Event now nests in derived Codec types like any other: { evt: Event, at: Int }
```
Always pair a hand-written codec with a roundtrip test:
`test "Event roundtrips" { assert_eq(Event.decode(Event.encode(C(Click{x:1,y:2}))), ok(C(Click{x:1,y:2}))) }`

**Rule 5 — a request decodes into an input type (`: Decode`), never into a
type you also send or store (`: Codec`).** `Codec` is `Encode + Decode`:
`: Decode` derives only `T.decode` and `T.decode_strict`, `: Encode` only
`T.encode`. A `: Decode`-only type is an INPUT type, and every field of it
is input — so it lists exactly what the client may set. `http.decode_json[T](req)`
accepts only an input type, record or variant (a `Codec` type is E110, so
`{"is_admin": true}` can never reach `User`), decodes strictly (a key outside
`T` at any depth is `400 Bad Request: unknown key '<k>'`, with its path:
`…, at address`), and the handler builds the domain value in code. Records
nested in an input type are input types too. Elsewhere `T.decode` stays
lenient (unknown keys ignored) and `T.decode_strict` refuses them at every
depth:

```almide check
import http
import secret

// Only what the client may set. Every field of a `: Decode` type is input.
// The password stays a Secret: it prints as Secret(***) in logs and asserts.
type SignupInput: Decode = { name: String, email: String, password: Secret[String] }
type User = { name: String, email: String, password: Secret[String], is_admin: Bool }

effect fn signup(req: HttpRequest) -> HttpResponse = match http.decode_json[SignupInput](req) {
  ok(i) => {
    let user = User { name: i.name, email: i.email, password: i.password, is_admin: false }
    http.response(201, user.name)
  },
  err(bad) => bad,   // unknown key, bad JSON, wrong field type → 400
}

// A type that must be Codec both ways (persisted, mirrored) keeps input off a
// field with @skip_decode (never read, still encoded) — it needs a default.
type Account: Codec = { name: String, @skip_decode is_admin: Bool = false }
```
`@skip` keeps a field out of both `decode` and `encode`. Field attributes are
exactly `@skip`, `@skip_decode` (and WGSL's `@builtin`/`@location`); serde- or
pydantic-style spellings (`@serde(skip)`, `@json_ignore`, `@redact`) are the
error E053, never silently ignored.

**Rule 6 — a response's Content-Type is its body's type.** `http.response(status, body)`
takes a `Body`: a String is `text/plain; charset=utf-8`, Bytes
`application/octet-stream`, a `Value` `application/json`, `html.*` builds
`text/html`. Build HTML with `html.escape` (text),
`html.attr` / `html.url_attr` (attributes) and `html.script_json` (data in
`<script>`), and `html.raw(s)` only for trusted markup. Any other media type is
`http.typed("text/csv", bytes)` with the type written as a literal from its
closed table of standard non-script types (text/plain, text/csv, text/css,
application/json, application/octet-stream, image/png, image/jpeg, image/gif,
image/webp, and similar); any other type is E117 unless the application grants
it to itself in `almide.toml`, `[trust] media = { "self" = ["application/vnd.acme"] }`.
E117 also refuses a computed type, and HTML / XHTML, unless the application grants itself every type (`"self" = ["*/*"]`: a CGI host or a proxy, which answers for what it serves). A script-capable type (JavaScript, SVG, XML) is
served by `http.typed` only when the `"self"` grant names that exact type (`"self" = ["text/javascript"]`; a pattern such as
`"*/*+xml"` is E118), and every `http.serve` response carries `X-Content-Type-Options: nosniff`, which a handler cannot replace. SVG also comes from a package such as
almide/svg, which the application grants in `almide.toml` with `[trust]
media = { "github.com/almide/svg" = ["image/svg+xml"] }`, E118 otherwise). Content-Type is never written by name:
`set_header` / `with_headers` refuse it (E116), and `set_body` /
`http.with_body(resp, body)` replace the body and its type together. A
fetched response keeps the type it arrived with:

```almide check
import html
import http

fn greet(req: HttpRequest) -> HttpResponse = {
  let name = http.param(req, "name") ?? "guest"
  http.response(200, html.escape("Hello, ${name}"))
}

fn report(rows: String) -> HttpResponse = http.with_headers(200, http.typed("text/csv", bytes.from_string(rows)), [("X-Rows", "1")])
```

Codec field types are `String`/`Int`/`Float`/`Bool`/`Value`, other Codec
types, and any nesting of `Option`/`List` over those (`List[Option[Int]]`
keeps element nulls; `Option[List[T]]` omits when none). Rejected at
declaration: `Option[Option[T]]` (indistinguishable on the wire), `Option[Value]`
outside field position, and non-wire leaves (Map, Bytes, tuples, sized ints,
fn types, Result) — wrap those in a named Codec type or convert at the boundary.

**Secrets: `Secret[A]` (`import secret`).** Every value prints structurally
unless its type declares a repr, so a password in a plain `String` field
shows up in `"${user}"`, in an `assert_eq` failure and in the `almide test`
report. Hold it as `Secret[String]`: every renderer prints `Secret(***)`,
`secret.reveal(s)` is the one way out, `==` on `Secret[String]` /
`Secret[Bytes]` is constant time (any other `Secret` has no `==`, E103), and a
record with a Secret field is read, never written: declare it `: Decode`
(a `: Codec` one derives `decode` only and `T.encode` is E023), and build an
outgoing Value by hand with `secret.reveal`. A token from the environment is
born a Secret: `env.secret(name)` answers `Option[Secret[String]]`.

```almide check
import json
import secret

type LoginInput: Decode = { user: String, password: Secret[String] }

effect fn main() -> Unit = {
  let input = LoginInput.decode(json.parse("{\"user\":\"ana\",\"password\":\"hunter2\"}")!)!
  println("${input}")   // LoginInput { user: "ana", password: Secret(***) }
  println(if input.password == secret.new("hunter2") then "ok" else "denied")
}
```

## A server and its state: `http.serve` + `kv`

`http.serve(port, app)` runs the handler for many requests **at once**:
natively up to 64, each on its own worker with its own instance of `app`; on
`almide run --target wasm` one at a time, with the same answers. So requests
share nothing in memory:

- the app reads top-level items only — a local of `main` is E095;
- a handler reaches no top-level `var` — E008;
- what outlives a request lives in a **`kv` store**: `let s = kv.store("name")`
  at top level (the name is a string literal, E123), and every read and write
  is an effect call that takes `!`.

```almide check
import http
import kv

let counts = kv.store("counts")

effect fn hit(req: HttpRequest) -> HttpResponse = {
  let n = kv.incr(counts, "hits", 1)!
  http.response(200, "n=${n}")
}

let app = http.router([http.route("GET /hit", hit)])

effect fn main() -> Unit = http.serve(8080, app!)!

test "two hits count to two" {
  let h = app!
  let _ = h(http.new_request("GET", "/hit", "", []))!
  let r = h(http.new_request("GET", "/hit", "", []))!
  assert_eq(http.body(r), "n=2")
}
```

| To do this | Write |
|---|---|
| read | `kv.get(s, k)!` → `String?` |
| write, whatever is there | `kv.set(s, k, v)!` |
| count | `kv.incr(s, k, 1)!` → the new count |
| change a value by what it holds | `kv.update(s, k, (cur) => some(...))!` — `cur` is `String?`; returning `none` removes the key |
| store only if absent | `kv.update(s, k, (cur) => some(cur ?? v))!` |
| read once and remove | `kv.take(s, k)!` |
| remove | `kv.delete(s, k)!` |

**Never `kv.get` then `kv.set` the same key** (E124): another request writes in
between. `update`, `incr` and `take` are one step, so 64 requests each calling
`kv.incr(s, k, 1)` end at exactly 64. Values are `String`s. A store holds up to
65536 keys and 64 MiB unless `kv.store_with_limits(name, { ...kv.limits(),
max_keys: 1000, ttl_ms: 60000 })` says otherwise, and a write past a limit is
an `err` that changes nothing. Tokens go in `kv.secrets(name)`
(`kv.set_secret` / `kv.get_secret`; the values are `Secret[String]`). Each
`test` block starts with every store empty. A store lives as long as the
process; `almide build --target wasm` refuses a program that uses one (E081) —
run it natively or with `almide run --target wasm`.

`http.serve` listens on every interface (`0.0.0.0`), reads at most 1 MiB of
body (`413` beyond it), answers `503` at 30 s and runs up to 64 handlers at
once. `http.serve_with_limits` changes those:

```almide check
import http

effect fn hello(req: HttpRequest) -> HttpResponse = http.response(200, "hello ${http.path(req)}")

effect fn main() -> Unit = {
  let limits = { ...http.serve_limits(), host: "127.0.0.1", max_body_bytes: 65536 }
  http.serve_with_limits(8080, hello, limits)!
}
```

`host` is an IP address (`"127.0.0.1"`: this machine only), never a name: a
`host` such as `"localhost"` stops the program before it serves. The other
fields are `max_in_flight`, `request_timeout_ms`, `body_timeout_ms`,
`stop_timeout_ms` (how long a stop waits for running requests, 0: none) and
`handler_reads_body`: with `true` the handler gets the head alone, can refuse
it, and reads the body with `let whole = http.receive(req)!`. Every answer closes its
connection; `http.serve_keep_alive(8080, hello, limits, 5000)!` keeps it up to
5000 ms for the same client's next request.

## Verifying a webhook signature (HMAC)

`import hash` and `import secret`. The key and the tag are `Secret[Bytes]`;
read the key with `env.secret(name)!`, which answers `Option[Secret[String]]`. Handle absence before converting the revealed string to key bytes. Verify
with the `is_valid_` cell, key first: it computes HMAC-SHA256 and compares in
constant time. A tag's own `==` is the constant-time one too (it is a
`Secret[Bytes]`), so never `secret.reveal` two tags to compare them, and never
`hash.sha256(key + body)` (forgeable by length extension). The header's hex
goes through `hex.decode`; bad hex becomes an empty tag, which verifies
`false`, never an abort. To sign, the header value is
`hex.encode(secret.reveal(hash.hmac_sha256(key, body)))`.

```almide check
import env
import hash
import hex
import secret

fn is_signed(key: Secret[Bytes], body: String, header: String) -> Bool = {
  let sig = string.strip_prefix(header, "sha256=") ?? header
  let tag = secret.new(hex.decode(sig) ?? bytes.from_list([]))   // bad hex -> empty tag -> false
  hash.is_valid_hmac_sha256(key, bytes.from_string(body), tag)
}

effect fn main() -> Unit = {
  match env.secret("WEBHOOK_SECRET")! {
    some(s) => {
      let key = secret.new(bytes.from_string(secret.reveal(s)))
      println("${is_signed(key, "{}", "sha256=00")}")
    },
    none => println("WEBHOOK_SECRET is not set"),
  }
}
```

Comparing two tokens yourself: hold both as `Secret[String]` (`env.secret`,
`secret.new`) and compare with `==`, which is constant time (C-426).
`hash.md5` / `hash.sha1` are not in the stdlib: they were removed at dialect
epoch 15; use `hash.sha256`.

## Key rules
- Newline = statement separator (no semicolons needed)
- `[]` for generics, NOT `<>`
- `<` `>` are always comparison operators
- `effect fn` for side effects, NOT `fn name!()`
- Every effect call is written `f()!` — read it like Swift `await`; it is Swift `try`, never `try!`
- Predicate functions return `Bool` (no special suffix)
- No exceptions — use `Result[T, E]` everywhere
- No null — use `Option[T]`
- No inheritance — use composition
- No macros or user-defined operator declarations; built-in operator dispatch is type/protocol-directed. No implicit numeric conversions
- Empty list = `[]`, empty map = `[:]` (with type annotation)
- `_` is a wildcard/discard in patterns and ignored bindings/parameters, or a typed hole in expression position; it is not an ordinary variable name
- The module table above is navigation only; use the [generated standard-library reference](stdlib/README.md) for the complete public API
- Use `for x in xs { ... }` for iteration
- **No nested functions.** All `fn` must be at the top level. Use lambdas for local helpers
- **No `let mut`.** Use `var` for mutable bindings. `mut` itself is a real keyword, but only as a parameter modifier (`fn f(mut x: Int)`) — see Functions
- Almide is NOT Rust. No `&`, `trait` (use `protocol`) or `impl` (use convention methods: `fn Type.method(...)`). Visibility uses `local` / `mod`; `pub` is an optional explicit synonym for default-public functions and bindings, not types

## Naming conventions across stdlib

- `bytes`: typed byte IO is one matrix — `get_<t>(b, pos) -> T?` reads at a position (none out of range), `next_<t>(b, pos) -> (T?, next_pos)` reads and advances (the position stays when nothing is read), `put_<t>(b, pos, x)` overwrites in place (a window outside the buffer aborts), `append_<t>(b, x)` grows; `get_<t>_array(b, pos, count) -> List[T]?` for bulk. Every type of 2+ bytes carries `_le` / `_be`; `<t>` ∈ `u8|i8|u16|i16|u32|i32|i64|f16|f32|f64|bool` (no u64: `get_i64_*` reads the same bits). `bytes.new()` is empty, `bytes.zeros(n)` is n zero bytes.
- `matrix` holds the generic dense ops; the neural-network kernels (`gelu`, `softmax_rows`, attention, RoPE, norms, Q1_0/Q8_0, Qwen3 blocks) are module `nn.kernels` of package `almide-graphics/nn` and the OpenAI / Anthropic streaming clients package `almide/llm` since dialect epoch 14 (`import nn.kernels`, `kernels.gelu(m)`).
- `matrix`: row-shaped ops use `_rows` suffix (`slice_rows`, `gather_rows`); singular `_row` when an op consumes/produces *one* row (`dot_row`, `broadcast_add_row`); column ops use `_cols` (`split_cols_even`, `concat_cols`).
- `from_X` builds from another representation, `to_X` is its inverse (e.g. `from_bytes_f64_le` ↔ `to_bytes_f64_le`).
- numeric conversions are named after the type they build (`int`, `float`, `int8`…`int64`, `uint8`…`uint64`, `float32`, `float64`): `T.from(x)` takes any numeric `x` and aborts when the value is not a `T` (a Float is truncated toward zero first); `T.from_checked(x)` → `Option` (`none` unless `T` holds x exactly); `T.from_saturating(x)` clamps (NaN 0); `T.from_wrapping(x)` keeps the low bits of an integer (two's complement). E.g. `float.from(n)`, `int.from_saturating(f)`, `uint8.from_wrapping(n)`. Every integer carrier has `min_value()`/`max_value()`.

## Common mistakes (DO NOT)
- `list[1, 2, 3]` → **WRONG**. Write `[1, 2, 3]`. `list` is a module, not a type constructor
- `map(xs, f)` → **WRONG**. Write `list.map(xs, f)`. All stdlib functions need module prefix
- `list.each(xs, f)` / `list.for_each(xs, f)` → **WRONG**. There is no plain `each`; run a side effect per element with `for x in xs { ... }`
- `map[K, V]` as a value → **WRONG**. Write `[:]` with type annotation to create an empty map
- `List.new()` → **WRONG**. Write `[]`. There is no `new()` for List
- `{"a": 1}` as a map → **WRONG**. Write `["a": 1]`. Braces `{}` are for records/blocks, brackets `[]` for lists and maps
- `string.length(s)` → **WRONG**. Write `string.len(s)`. No synonyms
- `string.chars(s)` → **WRONG** (renamed in dialect epoch 15). Write `string.to_list(s)`: the same `List[String]` of one-character strings, in order
- `for k in m` over a Map, with `k` used as the key → **WRONG**. `k` is the `(key, value)` pair. Write `for (k, v) in m` or `for k in map.keys(m)`
- `list.length(xs)` → **WRONG**. Write `list.len(xs)`. No synonyms
- `matrix.row_dot(m, r, v)` / `matrix.concat_cols_many(ms)` → **WRONG**. Write `matrix.dot_row(m, r, v)` / `matrix.concat_cols(ms)`. No synonyms
- `string.to_lowercase(s)` → **WRONG**. Write `string.to_lower(s)`. No synonyms
- `string.to_uppercase(s)` → **WRONG**. Write `string.to_upper(s)`. No synonyms
- `string.substring(s, i, j)` → **WRONG**. Write `string.slice(s, i, j)`. No synonyms
- `println(x)` where x is Int → **WRONG**. Write `println(int.to_string(x))`. No implicit conversion
- `1 :: 2 :: []` → **WRONG**. Write `[1, 2]`. There is no cons operator `::`
- `fn foo<T>(x: T)` → **WRONG**. Write `fn foo[T](x: T)`. Use `[]` for generics, not `<>`
- `let mut x = 1` → **WRONG**. Write `var x = 1`. `mut` is only a parameter modifier (`fn f(mut x: Int)`), not a binding modifier
- `let err = f()` → **WRONG**. `ok`/`err`/`some`/`none` (and capitalized forms) are the built-in Result/Option constructors — reserved words. Rename the binding (`let msg = f()`), or backtick-escape to keep the name (`let `err` = f()`)
- Nested `fn` inside a function → **WRONG**. All `fn` must be top-level. Use `let helper = (x) => ...` for local functions
- `match x { ... pattern => expr }` with `...` → **WRONG**. No spread in patterns
- `random.int(0, 255)` in a loop for a token, key or password → **WRONG**. `random.int` / `float` / `choice` / `shuffle` are not for secrets. For secrets use `random.bytes(n)`, the OS cryptographic source
- `try f()` / `try! f()` / `f()?` for an effect call → **WRONG**. Write `f()!`. Almide's `!` is Swift's `try` (propagate), never `try!` (trap); `?` converts Result → Option
- `async fn` / `await` → **WRONG**. Almide has no async/await. Use `fan { }` / `fan.map` / `fan.settle` / `fan.min(clock)` / `fan.bounded` / `fan.timeout`
- `fan.race { … }` → **WRONG** (renamed in dialect epoch 14, E027). Write `fan.min(compute.ms(5)) { … }` — the clock argument is required and says what "least" is measured on
- `fan.any { a(), b() }` / `fan.any(xs, f)` / `fan.first_ok` → **WRONG** (removed in dialect epoch 14, E027). The first Ok in order is sequential, not a fan: write `a() ?? b() ?? fallback`, or over a list `list.find_map(xs, (x) => f(x)?) ?? fallback`
- `fan.min { a(), b() }` / `fan.min(xs, f)` → **WRONG**. The clock argument is required: `fan.min(compute.ms(5)) { a(), b() }` / `fan.min(compute.ms(5), xs, f)`
- `fan.settle([...])` → **WRONG**. The thunk-list form was removed. Write `fan.settle { a(), b() }`
- `fan.bounded(100) {...}` / `fan.min(5000) {...}` → **WRONG**. A bare Int is not a time. Write `compute.ms(100)`
- `compute.msec(5)` / `compute.sec(5)` / `compute.m(5)` → **WRONG**. The unit set is closed: `ns / us / ms / s / min / h`
- `100ms` / `5s` as a literal → **WRONG**. There are no time literals. Write `compute.ms(100)` / `duration.s(5)`
- `let list = [1, 2]` then `list.len(list)` → **WRONG**. A local binding shadows the module of the same name in member position too, so this reads as the LOCAL's `len` method with the receiver as its first argument, and the one you wrote as a second (E004). Do not name a binding after a module you still need — `list`, `string`, `map`, `set` are the ones that get written by accident. Two fixes, both accepted: rename the binding (`let xs = [1, 2]`, then `list.len(xs)`), or drop the argument and call the method on the local — `list.len()` prints `2`, because the shadowed name IS the local. The auto-imported modules shadow SILENTLY: there is no import statement to report as unused, so nothing warns you
- `io.read_line_opt()` → **WRONG** (removed). `io.read_line()` itself returns `String?`: `none` at end of input
- `io.read_byte()` / `io.read_n_bytes(n)` / `io.write_bytes(xs)` / `io.write(data)` → **WRONG** (removed). Bytes go through a handle: `io.read(io.stdin()!, 1)!`, `io.read_exact(io.stdin()!, n)!`, `io.write(io.stdout()!, data)!` (`data: Bytes`)
- `net.tcp_read(s, n)` / `net.tcp_read_exact` / `net.tcp_write` / `net.tcp_close` / `net.tcp_close_listener` → **WRONG** (removed). A `net.TcpStream` is an io handle: `io.read(s, n)!`, `io.read_exact(s, n)!`, `io.write(s, data)!`, `io.close(s)!` — `import io` beside `import net`
- `net.unix_connect` / `net.unix_send` / `net.shm_create` / … → **WRONG** (moved). `import unix`: `unix.connect`, `unix.write_fds`, `unix.select` (was `unix_wait`), `unix.shm_create`; bytes via `io.read` / `io.write` / `io.close` on the `unix.Fd`
- `process.exec_status` / `exec_status_timeout` / `exec_in` / `exec_with_stdin` → **WRONG** (removed). One record: `process.output(process.ProcessCommand { cmd: "git", args: ["status"], dir: "repo", stdin: "", timeout_ms: 5000 })!` → `{code, stdout, stderr}`; write the type name so `dir` / `stdin` / `timeout_ms` can be left out
- `process.run(cmd, args)` / `process.run_in(dir, cmd, args)` / `process.exec_attached` → **WRONG**. `process.run(process.ProcessCommand { cmd: "cargo", args: ["build"] })!` runs it on this terminal and stops on a failed command (any non-zero exit is an err); read the exit code of a child on the terminal with `process.run_code(c)!` (`Result[Int, String]`, `-1` for a signal), or with the output captured with `process.output(c)!.code`
- a background child: `let c = process.start(process.ProcessCommand { cmd, args })!`, then `process.poll(c)!` (`none` while running), `process.wait(c)!`, `process.stop(c, 500)!`, `process.child_pid(c)!`
- `process.exec("sh", ["-c", "git status | head"])` to get a shell → avoid. Programs take argv lists: `process.exec("git", ["status"])!`, and do the piping in Almide

## Complete example
```almide check
import fs
import env

type AppError =
  | NotFound(String)
  | Io(String)

effect fn greet(name: String) -> Result[Unit, AppError] = {
  guard string.len(name) > 0 else err(NotFound("empty name"))
  println("Hello, ${name}!")
  ok(())
}

effect fn main() -> Result[Unit, AppError] = {
  let args = env.args()
  let cmd = list.get(args, 0) ?? "help"
  match cmd {
    "greet" => {
      let name = list.get(args, 1) ?? "world"
      greet(name)
    },
    "read" => {
      let path = list.get(args, 1) ?? "input.txt"
      let content = fs.read_text(path).map_err((e) => Io(e))!
      println(content)
      ok(())
    },
    other => {
      println("Usage: app <greet|read> [arg]")
      ok(())
    },
  }
}

test "greet succeeds" {
  assert_eq(string.len("hello"), 5)
}
```

## Common mistakes from other languages

These are the most frequent errors when generating Almide from LLM training on Rust/Python/JS/Scala.

### ✗ `if cond { }` → ✓ `if cond then ... else ...`
```
✗ if x > 0 { "positive" } else { "negative" }
✓ if x > 0 then "positive" else "negative"
```

### ✗ `x => expr` → ✓ `(x) => expr`
Lambda parameters **must** be wrapped in parentheses.
```
✗ list.map(xs, x => x + 1)
✓ list.map(xs, (x) => x + 1)
```

### ✗ `module::func()` → ✓ `module.func()`
Almide uses `.` for module access, not `::`.
```
✗ list::len(xs)
✓ list.len(xs)
```

### ✗ `list.push(xs, item)` for value → ✓ `xs + [item]`
`list.push` mutates a `var` and returns `Unit`. For immutable list building, use `+`.
```
✗ some(list.push(stack, "("))     // returns Option[Unit]
✓ some(stack + ["("])             // returns Option[List[String]]
```

### ✗ `let x = e in body` → ✓ `{ let x = e; body }`
ML-style let-in is not supported. Use a block.
```
✗ let y = f(x) in y + 1
✓ { let y = f(x); y + 1 }
```

### ✗ `foldLeft` / `foldRight` → ✓ `list.fold`
```
✗ xs.foldLeft(0, (acc, x) => acc + x)
✓ list.fold(xs, 0, (acc, x) => acc + x)
```

### ✗ `Char` type → ✓ `String`
Almide has no `Char` type. Single characters are `String`: `"a"`, `"("`.

### Loop control: `break` / `continue`
Both are supported inside loops. `break` exits immediately; `continue` skips
the rest of the current iteration (a range loop still advances its index).
```
while cond {
  if done then break
  if skip then continue
  work()
}
```
Use a recursive helper when it expresses the algorithm more clearly, not
because loop control is unavailable.

### ✗ counted recursion `f(n - 1)` → ✓ `for _ in 0..<n`
When the iteration count is known up front, write a range `for` and thread state with `var`. Use `break` / `continue` for loop control; recursion remains useful for recursive data or state transitions when it expresses the algorithm more clearly.
```almide
// ✗ correct (tail calls are optimized), but the shape says nothing a `for` would not,
//   reads as a stack risk, and drags `!` onto every iteration in an effect fn
fn fib(a: Int, b: Int, n: Int) -> Int =
  if n == 0 then a else fib(b, a + b, n - 1)
```
```almide check
// ✓ known bound: range for, state in var
fn fib(n: Int) -> Int = {
  var a = 0
  var b = 1
  for _ in 0..<n {
    let next = a + b
    a = b
    b = next
  }
  a
}

fn main() -> Unit = println(int.to_string(fib(10)))
```

### ✗ `return expr` → ✓ just `expr`
The last expression in a block is the return value. No `return` keyword.
```
✗ fn f(x: Int) -> Int = { return x + 1 }
✓ fn f(x: Int) -> Int = x + 1
```

### ✗ Reassigning function parameters → ✓ `var` copy
Ordinary function parameters are immutable. Copy to `var` for local state; declare a `mut` parameter only when the caller's `var` binding should be updated (see Mutable parameters).
```
✗ fn f(n: Int) -> Int = { n = n - 1; n }
✓ fn f(n: Int) -> Int = { var m = n; m = m - 1; m }
```
