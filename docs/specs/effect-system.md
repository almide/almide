> Last updated: 2026-12-08

# Effect System

Almide's effect system enforces a hard boundary between pure computation and side-effecting operations. The compiler tracks effect context at the function level and rejects violations at compile time.

## 1. `fn` vs `effect fn`

Every function in Almide is either **pure** (`fn`) or **effectful** (`effect fn`). The `effect` modifier is part of the function signature and propagates through the call graph.

```almide
import fs

fn add(a: Int, b: Int) -> Int = a + b

effect fn read_config(path: String) -> Result[String, String] =
  fs.read_text(path)
```

A pure `fn` guarantees no I/O, no concurrency and no environment access, with one exception: it may write to stdout/stderr or abort through the six builtins of §2.1. An `effect fn` may perform any of these.

The checker sets `can_call_effect = true` when entering an `effect fn` body and `can_call_effect = false` for plain `fn`. This flag gates all effect-related operations.

Test: `spec/lang/effect_fn_test.almd`

## 2. Effect Isolation (E006)

A pure function cannot call an effect function. The compiler enforces this at every call site by checking the callee's `is_effect` flag against the caller's `can_call_effect` context.

```almide check-fail=E006
import http

effect fn fetch() -> Result[String, String] = http.get("https://example.com")

// Compile error E006: cannot call effect function 'fetch' from a pure function
fn bad() -> String = fetch()!
```

The diagnostic includes a secondary span pointing to the effect function's declaration site.

This rule applies uniformly to user-defined functions, stdlib effect functions (e.g., `fs.read_text`, `http.get`), and cross-module effect function calls.

Test: `spec/integration/modules/vis_effect_test.almd`

### 2.1 Output and abort builtins are admissible in a pure fn

*Added 2026-09-27 ([ADR-0022](../adr/0022-output-and-abort-builtins-are-admissible-in-a-pure-fn.md)). This writes down behaviour the checker has always had. It changes nothing.*

Six builtins may be called from a pure `fn`: **`println`, `eprintln`,
`panic`, `assert`, `assert_eq`, `assert_ne`**. The set is closed. Every other
output path is a stdlib effect fn and stays E006 from a pure fn, including
`io.print`, `io.eprint` and `io.write` (on `io.stdout()` or any other
handle).

1. **They write, or they abort. They never read.** `println` appends to stdout
   and `eprintln` to stderr. `panic` and a failing assert end the process
   (stderr block, exit 1; for the assert family the form is C-153). None of
   them returns information from outside the program, so a pure fn's result is
   still a function of its arguments.
2. **They do not make the caller effectful, and they do not propagate.** They
   return `Unit` (`println`, `eprintln`, the assert family) or `Never`
   (`panic`), never a `Result`. `println(s)!` is E034 in every context, a
   pure fn that prints keeps a pure signature in its module interface, and an
   effect fn calls it as a plain value, with no `!`.
3. **Served handlers (ADR-0020 §5.5 / §7.2).** Output from a pure helper that a
   handler calls follows the handler rule: each call's bytes reach their
   stream contiguously (a line is atomic), lines from one request keep program
   order, and the order of lines from different in-flight requests is
   unspecified.
4. **`fan` bodies.** A pure fn called from a `fan` arm prints as part of that
   arm. The exemption adds no ordering promise beyond §5's determinism
   contract: C-004 fixes list/arm order for `fan.map` (and a `??` chain is sequential by definition), while the
   `fan.settle` forms expand sequentially on both targets as stated in §5. `fan` itself still requires an effect context (E007).
5. **Reference evaluators.** The in-process interpreter and the judge's
   reference evaluator treat these six names as prelude builtins with no effect
   context. They evaluate them the same way wherever they are called, so the
   three-way oracle compares a pure fn's output the same way it compares an
   effect fn's. Only the checker enforces the pure/effect distinction.
6. **Buffering (C-162, and the stream statement in C-367).** A pure fn's output
   uses the same streams as an effect fn's. Native stdout is one buffer,
   flushed at every line end (and on every write when stdout is a
   terminal); stderr is unbuffered. The cross-target promise is **per
   stream**: stdout bytes, stderr bytes and the exit code are byte-identical
   between native and wasm. How the two streams interleave when both go to one
   file is not promised. An abort flushes the stdout written before it.
7. **`scoped` is stricter.** `println` inside a `scoped fn` stays E087. A
   `@bounded` fn admits the output builtins (C-316).

```almide check
fn show(label: String, n: Int) -> Unit = println("${label}=${n}")

fn half(n: Int) -> Int = {
  assert_eq(n % 2, 0)
  eprintln("halving ${n}")
  n / 2
}

fn main() -> Unit = show("half", half(8))
```

A read from the same place is still E006:

```almide check-fail=E006
import fs

fn load(p: String) -> String = fs.read_text(p) ?? ""
```

`main` follows the same rule: a plain `fn main() -> Unit` is correct when
`main` performs no real effect. Write `effect fn main()` only when it reads,
writes a file, uses the network, uses `fan`, or propagates with `!`.

Tests: `tests/checker_test.rs` (`pure_fn_admits_output_and_abort_builtins`,
`pure_fn_still_rejects_a_real_read_with_e006`),
`spec/lang/pure_fn_output_builtins_test.almd`,
`spec/wasm_cross/pure_fn_output_and_assert_abort.almd` (C-153).

### 2.2 Stdlib readers are effect fns

*Dialect epoch 8 (#3248).* `io.read_byte`, `io.read_n_bytes` and the
`process` argv reader read stdin or argv, and became `effect fn`s like
`io.read_line` and `env.args` (argv now lives only in `env.args`). They were plain `fn`s, so a pure fn could read the outside
world through them; a call from a pure fn is now E006. The byte readers have
since been replaced by `io.read`, `io.read_exact` and `io.read_to_end` over a
`Read` handle (`io.stdin()`, a `net.TcpStream`, a `unix.Fd`), which are
`effect fn`s the same way.

*Dialect epoch 13.* The `args` module's readers (`args.has_flag`,
`args.option`, `args.positional`) read argv the same way and are `effect fn`s too (#848's ruling: argv is an
effect). Mark the caller `effect fn`, or read the arguments in
`effect fn main` and pass the value in. Unlike the template-dispatched
readers above, they have Almide bodies, so a call is typed
`Result[T, String]` like a user effect fn's and is propagated with `!`
(`args.has_flag("verbose")!`).

```almide check-fail=E006
import io

fn first_byte(h: io.Stdin) -> Int = match io.read(h, 1) {
  ok(b) => bytes.get(b, 0) ?? -1,
  err(_) => -1,
}
```

```almide check-fail=E006
import args

fn verbose() -> Bool = args.has_flag("verbose")
```

Tests: `tests/diagnostics/e006-io-read-in-pure-fn/`,
`tests/diagnostics/e006-io-read-exact-in-pure-fn/`,
`tests/diagnostics/e006-process-args-in-pure-fn/`,
`tests/diagnostics/e006-args-*-in-pure-fn/` (one per `args` reader).

### 2.3 `@pure`: the empty effect set (E092)

*Added with #3250.* `@pure` on a fn is checked: the fn, and everything it
calls, has no effect category (§8), no output and no declared abort. It is
E092 when the fn is an `effect fn` or an `@extern`, or when anything it
reaches calls one of the six builtins of §2.1, a stdlib function that carries
a category, or an `@extern` fn. The error is located at the call that leads
there and names the path.

A call through a fn-typed parameter is judged where the argument is written,
so `@pure fn apply(f: (Int) -> Int, x: Int) -> Int = f(x)` is pure. A
language-defined trap — division by zero, an index out of bounds — is not a
declared abort and does not count.

```almide check
@pure
fn area(w: Int, h: Int) -> Int = w * h

fn main() -> Unit = println("${area(2, 3)}")
```

```almide check-fail=E092
@pure
fn area(w: Int, h: Int) -> Int = {
  println("w=${w}")
  w * h
}
```

ADR-0027 (draft) proposes a `pure fn` modifier with this meaning and retiring
the attribute in its favour; `@pure` means the same set, so the two never
disagree.

Tests: `tests/diagnostics/e092-pure-calls-println/`,
`tests/diagnostics/e092-pure-reaches-assert-via-helper/`,
`tests/diagnostics/e092-pure-calls-categorised-stdlib/`,
`tests/diagnostics/e092-pure-on-effect-fn/`.

### 2.4 Effect fns reached as values (E006, E109)

*Added with #4151.* The guarantee of §1 holds for an effect fn reached as a
VALUE too: a callback, a record field, a list element, a closure another
function built. Two rules carry it (ADR-0009 D2, ADR-0026 D1):

1. **Naming an effect fn as an argument is an effect call.** A bare fn-typed
   parameter is transparent: `apply(fs.read_text, p)` runs whatever `apply`
   runs, so the call is an effect call, and from a pure fn it is E006 — for a
   bare name (`list.map(xs, eff)`) and a module path (`list.map(xs,
   fs.read_text)`) alike. An explicit `effect (A) -> B` slot is exempt: it
   asks for an effect fn, and only an effect context may call it.
2. **The effect bit rides the value.** A function value carries the bit when
   it is an `effect fn` or a closure that calls one, and keeps it wherever it
   is stored. A pure fn whose body runs a value carrying the bit — not through
   a fn-typed parameter of its own, which rule 1 charges at its call sites —
   is E109, with the path from the pure fn to the effect fn.

```almide check-fail=E109
import fs

type Reader = { read: (String) -> Result[String, String] }

// E109: `main` stored fs.read_text in the field; this pure fn runs it.
fn pure_looking(r: Reader) -> Result[String, String] = (r.read)("s.txt")

effect fn main() -> Unit = {
  let r = Reader { read: fs.read_text }
  println(pure_looking(r) ?? "none")
}
```

```almide check-fail=E006
import fs

fn apply(f: (String) -> Result[String, String], p: String) -> Result[String, String] = f(p)

// E006: `apply` is transparent, so this call reads the file.
fn sneaky(p: String) -> Result[String, String] = apply(fs.read_text, p)
```

From an `effect fn` both programs are accepted: `effect fn reads(r: Reader)`
may run the field, and `apply(fs.read_text, p)` in an effect fn is an effect
call like any other. `process.exit` returns `Never` but is still an effect
function: a pure caller is rejected with E006. It is not one of ADR-0022's
six exempt prelude builtins; the capability ledger accounts for its abort.

The analysis is whole-program, after type checking, on every route (`check`,
`build`, `run`, `test`, both targets) and conservative: a value that leaves the
tracked positions is pooled with every other value of its signature (§8,
*Callbacks*), so a pure fn calling a function it read from a list is refused
when any function of that signature that runs an effect fn was put in a list
anywhere in the program. `almide check` judges the entry file's own functions;
a module's functions are judged by the build routes, which lower every module.

Tests: `tests/diagnostics/e109-*`, `tests/diagnostics/e006-effect-fn-path-to-user-hof/`,
`tests/diagnostics/e006-effect-fs-remove-as-value/`, `tests/effect_value_laundering_test.rs`.

## 3. Return Type Wrapping

The checked source interface already treats effect calls as fallible (apart
from never-error intrinsic declarations). Source `!` is explicit and shared
frontend lowering records the explicit operation in typed IR. In the native representation,
`effect fn` return types are lifted to `Result[T, String]` during codegen if they are not already `Result`. The `ResultPropagationPass` performs this transformation:

1. If an effect fn declares `-> T` where T is not Result, the codegen rewrites it to `-> Result[T, String]`
2. The body's tail expression is wrapped in `ok(...)`
3. Already-Result return types (e.g., `-> Result[Int, String]`) are left unchanged

```almide
// Source: returns String
effect fn greet(name: String) -> String = "hello ${name}"

// After ResultPropagationPass (Rust codegen): returns Result<String, String>
// Body becomes: Ok("hello ${name}".to_string())
```

The type checker handles this flexibility through `constrain_effect_body`, which accepts:

- `Unit` body (control-flow returns via guard)
- Unwrapped `T` (auto-wrapped to `ok(T)`)
- Full `Result[T, E]` (passed through as-is)

Test: `spec/lang/effect_fn_test.almd` -- `safe_div`, `require_positive`

## 4. Explicit Propagation: the `!` Operator

Almide uses the `!` operator for explicit Result/Option unwrapping with error propagation. Inside an `effect fn`, `expr!` unwraps the value and propagates the error to the caller.

```almide
effect fn add_strings(a: String, b: String) -> Result[Int, String] = {
  let x = int.parse(a)!   // unwrap or propagate err
  let y = int.parse(b)!
  ok(x + y)
}
```

### How it works

**Type checker (`infer.rs`):** The `Unwrap` expression extracts the inner type -- `Result[T, E]` becomes `T`, `Option[T]` becomes `T`. Implicit narrowing of un-annotated `let` bindings was REMOVED with ADR-0008 (v0.55.0): a fallible call yields a Result VALUE in every position, the formerly-implicit sites are the hard errors E041/E042, and `let _ = f()` is the sanctioned discard (C-217). See docs/specs/result-option-effect.md §3.

**Lowering/codegen:** the frontend records explicit `!` as an IR `Unwrap`
node (erasing a permitted no-op on bare values). Target lowering/emission
realizes its channel-dependent control flow.
Native `pass_result_propagation.rs` adapts Result signatures and call shapes
to Rust; the structural Wasm route uses the shared typed IR through its own
emitter. Neither restores source-level auto-propagation. Matching a Result
value inspects `ok`/`err` without implicitly unwrapping it.

```almide
fn require_positive(n: Int) -> Result[Int, String] =
  if n > 0 then ok(n) else err("must be positive")

effect fn classify(s: String) -> Result[String, String] = {
  let n = int.parse(s)!           // ! propagates parse error
  let valid = require_positive(n)! // ! propagates validation error
  ok(if valid > 100 then "big" else "small")
}

test "each ! is a propagation point" {
  assert_eq(classify("500"), ok("big"))
  assert_eq(classify("-1"), err("must be positive"))
  assert_eq(classify("x"), err("invalid digit found in string"))
}
```

Test: `spec/lang/effect_fn_test.almd` -- `parse_num`, `add_strings`, `double_parsed`, `classify_str`

## 5. `fan` Blocks

`fan` blocks execute expressions concurrently. They have two restrictions enforced at compile time:

### E007: `fan` requires effect context

A `fan` block can only appear inside an `effect fn` or `test` block. Using `fan` in a pure `fn` produces error E007.

```almide check-fail=E007
effect fn compute_a() -> Result[Int, String] = ok(1)
effect fn compute_b() -> Result[Int, String] = ok(2)

// Compile error E007: fan block can only be used inside an effect fn
fn bad() -> (Int, Int) = fan { compute_a(), compute_b() }
```

The same check applies to `fan.map()` / `fan.settle()` / `fan.min()` calls via `static_dispatch.rs`.

### E008: No mutable variable capture

A `fan` block cannot capture `var` bindings from the enclosing scope. This prevents data races. Only `let` bindings may be captured.

```almide check-fail=E008
effect fn use(n: Int) -> Result[Int, String] = ok(n)

effect fn bad() -> Result[Unit, String] = {
  var count = 0
  // Compile error E008: cannot capture mutable variable 'count' inside fan block
  let (a, b) = fan { use(count), use(count) }
  ok(())
}
```

### Type behavior

A `fan` ALL-block / `fan.settle` yields its tuple (no Result wrapper — nothing to unwrap). The Result-yielding forms (the mappers, `fan.min`) follow ADR-0008: the Result is a VALUE, and a binding spells its propagation explicitly (`let v = fan.map(xs, f)!`). Test: `spec/wasm_cross/fan_any_early_winner.almd` and the fan fixtures migrated at the 0.55 switch.

```almide
effect fn add(a: Int, b: Int) -> Result[Int, String] = ok(a + b)
effect fn mul(a: Int, b: Int) -> Result[Int, String] = ok(a * b)

effect fn example() -> Result[Unit, String] = {
  let (sum, product) = fan {
    add(3, 4)    // Result[Int, String] -> Int
    mul(3, 4)    // Result[Int, String] -> Int
  }
  // sum: Int, product: Int
  assert_eq(sum, 7)
  assert_eq(product, 12)
  ok(())
}

test "the tuple carries the unwrapped values" {
  assert_eq(example(), ok(()))
}
```

### Determinism contract (C-004)

`fan` の並行 API は**決定的核**を契約として持つ(native ⇄ wasm byte-identical、
契約台帳 C-004、fixture: `spec/wasm_cross/fan_deterministic.almd`,
`spec/wasm_cross/fan_pure_thunks.almd`):

- thunk リストを取る呼び出し形 `fan.race(thunks)` / `fan.any(thunks)` /
  `fan.settle(thunks)` は撤去済み(E027 トンボストーン)。旧 `fan.race(thunks)` は
  決定的モデルの下では `thunks[0]()` そのもので、名前だけが言語にないタイミング意味論を
  約束していた。
- `fan.min(compute.X(n)) { }` / `fan.min(compute.X(n), xs, f)` — 現行の形。時計引数は
  必須(型が「何で測って最小か」を言う)。腕は純粋(E006)で、ソース順に一本ずつ
  実行され、予算内で決定的な計算量が最小の Ok を選ぶ(同量ならソース順で先のもの)。
  (Go の select が仕様で RANDOM を要求するのと対照的な設計選択。)
  `fan.min(duration.X(n)) { }` — 実時間で最初に成功した腕(oracle 層、I/O 可、負けた腕は
  次の区切りで止めて待つ)は決定済み(ADR-0028)で、#3788 で入る。
- 順に試して最初の Ok は fan ではない: `a() ?? b() ?? 既定値`(`??` の右辺は左辺が
  失敗したときだけ評価される)、リストなら `list.find_map(xs, (x) => f(x)?) ?? 既定値`。
  旧 `fan.any { }` / `fan.any(xs, f)` は方言 epoch 14 で撤去(E027 が置換先を示す)。
- `fan.settle { }` / `fan.settle(xs, f)` — 全要素の Result。どちらもターゲットを問わず
  逐次に展開される(ブロックはタプル、マッパーは `list.map`)。
- `fan.timeout(duration.X(n)) { }` — 純粋な本体に壁時計の期限を課す oracle 層の形
  (本体に I/O を許すのは決定済み、#3788)。
  旧呼び出し形 `fan.timeout(ms, f)` は E027(C-006)。

テスト: `tests/fan_acceptance_test.rs`(4 レッグで stdout 一致を固定)。
全形の現状と既知の食い違いは `docs/design/fan-semantics-audit.md`。

### Historical thunk adapters (not a list of current public forms)

旧 thunk API の実装では `race` / `any` / `settle` の thunk は純粋(`fn() -> T`)でも effect
(`fn() -> Result[T, String]`)でもよい — 非 Result thunk は FanLowering が
両ターゲット共通で `Ok` アダプタに包む(v0.27.3+、#514)。
**`fan.map` だけは mapper が明示的に Result を返す必要がある**
(`(x) => ok(x * 10)`)— mapper の戻り型推論は thunk と違い困難なため、
純粋 mapper は check 時に拒否される(意図的な非対称、診断改善は #547)。

Test: `spec/lang/fan_test.almd`, `spec/lang/fan_map_test.almd`, `spec/wasm_cross/fan_pure_thunks.almd`, `spec/wasm_cross/fan_block_err_list_order.almd` (C-199), `spec/wasm_cross/fan_sibling_trap.almd` (C-200)

## 6. `test` Blocks

Test blocks are implicitly in effect context. The checker sets `can_call_effect = true` when entering a test body, and the lowerer emits test functions with `is_effect: true`.

This means test blocks can:

- Call effect functions directly
- Use `fan` blocks
- Use the `!` operator for unwrapping

```almide
import fs

effect fn load_config() -> Result[String, String] = ok("port=8080")

test "calls effect functions directly" {
  let content = load_config()!
  assert(string.len(content) > 0)
  assert_eq(fs.exists("/nonexistent/almide-doctest"), false)
}
```

Test functions do not return `Result` -- they return `Unit`. An effect fn called inside a test yields its EXPLICIT Result value: unwrap it with `!` (panics the test on err), or consume it with `??` / an ok/err match. See docs/specs/result-option-effect.md §5.

Test: `spec/lang/effect_fn_test.almd` -- all test blocks call effect functions directly

## 7. Cross-Module Effects

Effect function signatures are preserved across module boundaries. When module A exports an `effect fn`, any module that imports A can call it -- but only from an effect context.

```almide project
// file: effectlib/mod.almd
effect fn read_config() -> Result[String, String] = ok("config_value")
fn pure_() -> String = "pure"
// file: main.almd
import effectlib

effect fn main() -> Unit = {
  let config = effectlib.read_config()!  // ok: effect context — the Result is a value, `!` propagates
  assert_eq(config, "config_value")
  assert_eq(effectlib.pure_(), "pure")   // pure fn also callable
}

test "the imported effect fn keeps its signature" {
  assert_eq(effectlib.read_config(), ok("config_value"))
  assert_eq(effectlib.pure_(), "pure")
}
```

The `is_effect` flag is part of the function signature stored in `TypeEnv.functions` and propagated through module interfaces. The E006 check at call sites works identically for local and imported functions.

Test: `spec/integration/modules/vis_effect_test.almd`

## 8. Permissions

The `[permissions]` section in `almide.toml` restricts which effect categories a package may use. This is Security Layer 2 of Almide's capability system.

### Configuration

```toml
[permissions]
allow = ["FS.read", "IO.stdout", "Net.fetch"]
fs    = { read = ["./data"] }
net   = ["api.example.com:443"]
```

`allow` says which kinds of effect the program may perform, and a kind that
has a place says where (ADR-0041 D2): `fs` for `FS.read` / `FS.write`, `net`
for `Net.fetch`, `env` for `Env.read` / `Env.write`, `proc` for `Proc`, `kv`
for `KV`. A granted kind with no place list is refused, never read as "every
place": every place is written `"*"`, and a kind the program uses nowhere it
can be named is written `[]`. The whole table:

```toml
[permissions]
allow  = ["IO.stdout", "FS.read", "FS.write", "Net.fetch", "Env.read", "KV"]
fs     = { read = ["./data"], write = ["./out"] }   # fs = ["./data"] is both sides
net    = ["api.example.com:443"]                    # a host, or host:port
env    = ["HOME"]
kv     = ["sessions"]                               # the stores this package names
native = ["nat", "."]                               # "." is this package's own native code

[permissions.of.fetcher]                            # one dependency, named as [dependencies] names it
allow = ["Net.fetch"]
net   = ["api.example.com:443"]

[permissions.test]                                  # added to the above in a test run only
allow = ["FS.write"]
fs    = { write = ["./tmp"] }

[permissions.except]                                # refused though a list allows it
net = ["169.254.169.254"]
fs  = [".env"]
```

The sections below take these one at a time. ADR-0041 is the design; this is a
first implementation of it, and what that implementation chose where the ADR
ruled nothing is listed there.

**A project that has an `almide.toml` is allowed what its table writes and
nothing else** (ADR-0041 D12, dialect epoch 18). If `[permissions]` is absent,
or it has no `allow` key, nothing is allowed, to the program's own code as to
its dependencies: the manifest reads as `allow = []` does (#4101), and every
function that reaches a capability is a capability violation. Before epoch 18
an absent key left the program's own capabilities unchecked.

The table is read before it is enforced. In the release that first reads the
tables, a manifest that writes no `[permissions]` table at all is judged as
above, and what is refused is printed as `warning: capability violation: …`
with the table to write; the command goes on, with no place bound on its
dependencies at run time. The release after refuses it. The environment
variable `ALMIDE_ENFORCE_PERMISSIONS=1` refuses it already. A manifest that
writes any `[permissions]` table, `[permissions.of.<package>]` and
`[permissions.test]` included, is held to it in full. Test:
`tests/manifest_permissions_test.rs::a_manifest_with_no_table_is_told_what_to_write_and_is_not_refused_yet`.

Output counts:
`println` is `IO.stdout` (the table below), so a program that prints is refused
until the table grants it, even though a plain `fn` may call `println`
(ADR-0022). `almide init` writes the table of the program it writes
(`allow = ["IO.stdout"]`), and `almide grant` writes the table of any other.
A program that reaches nothing needs no table. A single file with no
`almide.toml` at or above it is not judged.

`almide.toml` is read as TOML, so `allow` may use any array spelling: one
line, several lines, a trailing comma, comments between the items (#3253).
A multi-line array used to read as empty, which permitted everything.

### Effect categories

Categories are ADR-0026 D2's closed two-level hierarchy (#4155). Inference and
`[permissions]` work in **leaves**. A **parent** groups the leaves listed under
it here, and a grant does not name one (ADR-0041 review): a table that writes
`IO` is refused on every run that judges it, and the refusal's hint and
`almide grant` write the leaves of it that are reached. The `--allow` flag of
`check --profile critical` still takes a parent.
Tests: `tests/review_rulings_test.rs` (`a_parent_name_is_refused_even_when_every_leaf_is_reached_and_the_command_writes_the_leaves`,
`a_parent_name_in_the_test_table_is_refused_on_the_test_run`, `every_parent_spelling_is_refused`).

| Parent | Leaves | What carries them |
|--------|--------|-------------------|
| `FS` | `FS.read`, `FS.write` | `fs`: reading and listing is `FS.read`; writing, removing, renaming, creating is `FS.write` (`fs.copy` both). Every call that reaches a file entry by name carries one (C-460): `unix.connect` also `FS.read`, `unix.listen` and `unix.shm_create` `FS.write`. `fs.temp_dir` touches no entry and is `Env.read` |
| `Net` | `Net.fetch`, `Net.listen` | `http`'s `effect fn`s are `Net.fetch`, `http.serve` `Net.listen`; `net.tcp_connect` / `unix_connect` `Net.fetch`, the listen/accept fns `Net.listen`, and an operation on an open stream or a shared-memory region both (it cannot tell which side opened it) |
| `IO` | `IO.stdin`, `IO.stdout`, `IO.stderr` | the `io` readers are `IO.stdin`, `io.print` / `write` / `write_bytes` and `println` are `IO.stdout`, `eprintln` is `IO.stderr` |
| `Env` | `Env.read`, `Env.write` | `env` and `args` read (`Env.read`); `env.set` writes (`Env.write`); `process.pid` reads |
| — | `Proc` | starting and signalling a process: `process.exec` and friends, `kill`. No parent grants it: a started command can reach every other capability |
| — | `Time` | the clock: `datetime.now` / `now_ms` / `monotonic_ns`, `env.sleep_ms` |
| — | `Rand` | `random` |
| — | `Fan` | `fan` |
| — | `Abort` | `panic`, a failing `assert*`, `process.exit` (`panic` and a failing assert also write `IO.stderr`) |
| — | `KV` | `kv`: every operation on a store (`get`, `set`, `delete`, `take`, `update` and their `_secret` twins, and `incr`). Naming a store (`kv.store`, `kv.secrets`, the `_with_limits` forms, `kv.limits`) carries none. No parent grants it: a store outlives the request that wrote it (ADR-0040) |
| — | `Wasm` | `wasmhost.run`: running a WebAssembly guest (ADR-0043). No parent grants it, and it grants nothing else: a guest reaches what its command opens to it |
| — | `System` | `linux`: changing the system the program runs on — mounts, network interfaces, power, being the first process its orphans and signals go to (ADR-0044). `linux.start_workload` carries `Proc` too. No parent grants it |

The `effects` of a module's `// @module` line in `stdlib/<module>.almd`
is its default; a function whose operation differs declares its own leaves on
its declaration, `@category("FS.write")`. The build refuses a module line
with no `effects`, and the gate in `crates/almide-ir/src/effect.rs` an `@intrinsic` whose runtime symbol classifies
unlike the function that declares it (#3246), a `@category` naming no leaf,
and an `effect fn` of a classified module with no category.

`path`, `url`, `json`, `regex`, `zlib`, the collections and numerics carry
none. A call to an **`@extern` fn is every leaf** (⊤, #3245): its body is
foreign, so it passes `[permissions]` only when `allow` grants all seventeen.
An **`@inline_rust` fn outside the stdlib is every leaf too** (#4100): the
native build splices its Rust template in place of the Almide body, so the
body inference reads is not the code that runs. The stdlib's own templates
are categorised by the call table above.

**Since dialect epoch 15** `IO` no longer covers files (they are `FS`), `Env`
no longer admits starting a process (it is `Proc`), and the output and abort
builtins carry `IO.stdout` / `IO.stderr` / `Abort`. A refused leaf the old
name would have covered prints a `note:` naming the new one.

`[permissions].allow` granting `Proc` writes its command list (`proc = [...]`,
ADR-0025): with no list the project is refused, as every kind that has a place
is (Places, below). Every command is written `proc = ["*"]`, which is an error
under `almide check --profile critical`. It was a warning before dialect
epoch 18.

Tests: `tests/effect_permissions_test.rs`, `tests/proc_category_test.rs`; the
table's gate is the `classification_gate` module in `crates/almide-ir/src/effect.rs`.

### Unknown names

`allow` reads the four parents and the seventeen leaves; a parent is read so that
the judgment can name it and propose its leaves (above). Any other
name, including a different case (`io`), is an error on the manifest line that
writes it, before any command runs (#3247):

```
error: almide.toml:6: unknown capability `Fil` in [permissions].allow — grantable capabilities are FS, Net, IO, Env, FS.read, FS.write, Net.fetch, Net.listen, IO.stdin, IO.stdout, IO.stderr, Env.read, Env.write, Proc, Time, Rand, Fan, Abort, KV
  hint: did you mean `FS`?
```

The hint names the nearest capability, the same way `almide check --profile
critical --allow` reports an unknown name (`docs/specs/cli.md`).

Test: `tests/manifest_permissions_test.rs`, `tests/manifest_toml_reader_test.rs`,
`tests/diagnostics/permissions-unknown-capability/`, `tests/diagnostics/permissions-unknown-capability-multiline/`

### Enforcement

After codegen, the compiler runs `EffectInferencePass` to compute per-function transitive effects (direct stdlib calls + effects from called functions, via fixpoint iteration). If any function uses a capability not listed in `allow`, the build fails with a capability violation error.

```almide project build-fail=capability
// file: almide.toml
[package]
name = "permdemo"
version = "0.1.0"

[permissions]
allow = []
// file: main.almd
import http

// This function uses Net.fetch (http.get) -> build error
effect fn fetch() -> Result[String, String] = http.get("https://example.com")
//   error: capability violation: the program reaches what [permissions] does not allow
//     Net.fetch is not in [permissions].allow
//     path: fetch → http.get (line 5:47)
//     hint: what almide.toml writes to allow exactly this (`almide grant` writes it):
//       [permissions]
//       allow = ["Net.fetch"]
//       net = ["example.com:443"]
```

There is one refusal for the program and one for each dependency (ADR-0041
D4): each names the package, gives one line and one path per kind, and ends
with the lines that grant exactly what was reached. What is judged is what the
program reaches from `main`, from an exported function, or from a top-level
`let` (D6): a function nothing reaches needs no grant.

Every route applies the gate: `almide check`, `build`, `run`, `emit` and both
`almide test` lanes, on both targets. The manifest is the entry file's project
— the nearest `almide.toml` at or above the entry file, else the working
directory's — and `check` judges every user module, not only the entry file.
`check` and `build` never change the manifest.

A command that only looks at a project judges nothing and prepares nothing
for a build: `almide fmt`, `almide query outline`, `almide query doc`,
`almide query stdlib` and the language server read the source, fetch no
dependency, write no lock and are not stopped by the manifest's compiler
version (#4128).

Tests: `tests/permissions_routes_test.rs`, `tests/package_grants_test.rs`,
`tests/permission_table_attack_test.rs` (every route, for a manifest with no
table, a table with every key but `allow`, a table for tests only, and an
entry below the manifest's directory), `tests/ide_cache_only_test.rs`.

### Exact grants (ADR-0041 D14)

The kinds a table lists are exactly the kinds reached by what the table is
written for. A kind that is reached and not granted is refused, as above. A
kind that is granted and not reached is refused too, with the line to remove
(dialect epoch 18):

```
error: capability violation: [permissions] allows what the program does not reach
  Net.fetch is in [permissions].allow and nothing the program reaches uses it: a grant lists exactly what is reached, so remove it
  [permissions] `net` lists places and no kind that has them is granted: a place list goes with its kind, so remove it
  hint: what almide.toml writes to allow exactly this (`almide grant` writes it):
    [permissions]
    allow = ["IO.stdout"]
```

The hint is the table as it should read, every line of it, so that copying it
is always right.

- `[permissions].allow` is exact for the program: what `main`, the exported
  functions and the top-level `let`s reach, in the application and in its
  dependencies. A kind only tests reach moves to `[permissions.test].allow`
  (`… and only tests reach it`), with its place list.
- `[permissions.of.<package>].allow` is exact for what the program and its
  tests reach in that package. A table that names no package of the program is
  refused.
- `[permissions.test].allow` is exact for what tests reach past the program's
  list: a kind no test reaches, and a kind the program's `allow` already holds
  for the program, are refused.
- A parent (`FS`, `IO`, …) is refused, and the hint writes the leaves of it that
  are reached.
- A place list is not judged for unused entries, since a place may be computed
  when the program runs. A place list whose kind is not granted goes with the
  kind.

Each run judges the tables it holds: a run of the program (`check`, `run`,
`build` of an entry that is not a test file) judges `allow` and the packages'
tables; a test run judges `[permissions.test]`; a file under `src/` of an
application, checked by itself, judges neither. A project can hold several
entries (more than one file with a `main`, the `src/mod.almd` of a library,
files with tests), and a kind is unused only when none of them reaches
it: when the entry being judged does not reach a granted kind, the toolchain
reads what the project's other entries reach (it runs its own front end on
each, in a child process) before it refuses. An entry that does not compile is
named in a `note:` and no grant is judged unused on its account.

So a change in what a dependency reaches is refused in both directions: an
update that reaches more is refused until a line is added, and one that
reaches less until a line is removed, and the change of the manifest is the
record that someone accepted it.

Not judged for this in the first implementation: the `native` lists (#4093
asks a line for a dependency that brings native code whether or not the
program reaches it), and a kind reached when the program is built for one
target and not for another.

Test: `tests/package_grants_test.rs` (`a_kind_that_is_granted_and_not_reached_is_refused_with_the_line_to_remove`,
`a_dependency_that_comes_to_reach_less_is_refused_until_its_line_is_removed`,
`what_only_the_tests_reach_is_exact_in_the_list_for_tests`).

### The command: `almide grant`

`almide grant` judges the project as `check` does and writes what its
refusals propose into `almide.toml` (`--dry-run` prints it instead), in either
direction: it adds the kinds that are reached and not granted, and removes the
kinds and the place lists that are granted and not reached. It writes leaves,
never a parent or `"*"`; it writes the places the source spells as literals,
and appends to a list that exists. It judges again after it writes, until
nothing changes. A literal that covers every place of its kind (`"/"`, or a
relative path that climbs to it) is not written either: like `"*"`, it is a
line a person writes, and the command says so and exits non-zero
(`tests/review_rulings_test.rs::the_command_hands_a_place_that_covers_everything_to_a_person`).
A place the program computes
when it runs is left to a person, and the command says so and exits non-zero —
except for a dependency whose own `almide.toml` states places of that kind:
those are proposed, and the command prints that they are `as stated by` the
dependency, not read from its source (D17). Nothing is granted until the
changed manifest is kept.

Test: `tests/package_grants_test.rs` (`checking_and_building_never_change_the_manifest_and_the_command_writes_the_leaves`,
`the_command_proposes_the_places_a_dependency_states_and_never_every_place`,
`a_kind_that_is_granted_and_not_reached_is_refused_with_the_line_to_remove`).

### Dependencies: `[permissions.of.<package>]`

A dependency with no grant reaches nothing (ADR-0041 D1): the program's `allow`
is not handed down. Each dependency is judged by what its own reached code
does, against its own table, and what it does must also be inside the
program's `[permissions]`. A dependency of a dependency has its own table,
named by its origin (D5). A project that writes no `[permissions]` at all
grants nothing to a dependency either (D11, D12); until the release after the
one that reads the tables, that is a warning (above).

```toml
[permissions]
allow = ["IO.stdout", "Time"]

[permissions.of.clock]
allow = ["Time"]
```

A package is the place it was resolved from, never its name: a dependency that
declares the application's name, or a stdlib module's, is that dependency. A
closure a dependency writes is charged to that dependency; one the application
hands it is charged to the application. Foreign code (`@extern`, `native/`,
`@inline_rust`) is granted under `native`, by package (D7).

Test: `tests/package_grants_test.rs`.

### Tests: `[permissions.test]`

What only the tests reach is granted in `[permissions.test]`, with the same
keys, and a test run (`almide test`, or `almide check` of a `_test.almd` file)
is judged against the program's lists joined with it (D13). `run` and `build`
never take the test lists, so what a test needs is not what the program may do.

A test run is judged on the tests as written. What the toolchain adds to run
them — the line the runner prints for each test, its choice of the abort site
a fresh instance was started for — is the runner's and is charged to no table,
so the same `[permissions.test]` serves the native lane and the wasm lane, one
file at a time or many files as one program: tests that reach nothing need no
table, and a test that prints needs `IO.stdout` on every lane.
What `testing.assert_aborts` does inside is the runner's too (ADR-0041
review): starting the child that runs the site asks for no `Proc`, and the test
lane's certificate grants it. What the site's own body does is charged as
written, so a site that starts a process needs `Proc` like any other test
(`tests/review_rulings_test.rs`: `an_abort_site_asks_for_no_proc_on_either_lane`,
`what_the_abort_site_itself_starts_is_still_charged`).

Test: `tests/package_grants_test.rs` (`what_only_the_tests_reach_is_granted_in_the_test_list`,
`the_test_list_does_not_widen_what_the_program_may_do`,
`a_place_listed_for_the_tests_is_held_in_a_test_run_and_is_not_a_place_of_the_program`),
`tests/permission_table_attack_test.rs` (`what_the_test_runner_prints_is_not_charged_and_what_a_test_prints_is`).

### Places: where a kind may reach (ADR-0041 D2, D9)

A place list is judged twice. A place the source writes as a literal is judged
by the build, with the refusal ``<call>("<place>") (line N): `<place>` is not in [<table>] <kind>``.
A place computed when the program runs is judged where it
is used, in the program, and the refusal comes back as that call's own failure:
`err` with the same text for a call that returns a `Result`, `none` for an
`Option`, `false` for a `Bool`. A call that returns none of these is refused
by aborting the program with that text, since it has no failure value to give
back. A place-taking function passed as a value (`list.map(paths, fs.read_text)`)
is judged at each call it makes, as if written `(p) => fs.read_text(p)` (ADR-0041
review: a list never forces a rewrite of the code). Tests:
`tests/review_rulings_test.rs` (`a_place_taking_fn_passed_as_a_value_is_judged_at_each_call`). The list a place is held to is
the list of the package whose source writes the call, then the program's.

| Key | Kind | An entry | Judged at use by |
|---|---|---|---|
| `fs` | `FS.read`, `FS.write` | a directory (or file); `fs = [..]` is both sides, `fs = { read = [..], write = [..] }` one each | where the path lands (below) |
| `net` | `Net.fetch` | `host` or `host:port` | the url's host and port; a url is read only as `scheme://host[:port]/…` with no user part, any other form is refused. `http.start_to` connects to its addresses and not to the host, so each address is judged too, at the url's port |
| `env` | `Env.read`, `Env.write` | a variable's name | the name, exactly; `env.vars()` returns only the listed names |
| `proc` | `Proc` | a command | the build only: a command that is not a literal is refused under a list, but for `"."` (below). `proc = ["*"]` is every command, which `--profile critical` refuses |
| `kv` | `KV` | a store's name | the build only: a store's name is a literal (E123). The list is exact (below) |

**The program itself.** `proc = ["."]` lets a program start itself again, written
`process.current_exe()!` where the command goes: the argument, or the `cmd` field
of a record written in the call. The same path held in a variable, given a
fallback or passed through a function is a computed command, and is refused as
one. A path is read before the program at it is started, so the entry says what
the source starts, not what is at that path by then. `"."` is the program's own
entry: `[permissions.of.<package>]` cannot hold it, and a dependency that starts
`process.current_exe()!` is refused unless its own list is every command. Tests:
`tests/proc_allowlist_test.rs`, `tests/package_grants_test.rs`
(`a_dependency_is_never_granted_the_program_itself`).

**Stores (D16).** `kv` lists the stores the package names in its own source,
and nothing else: a store it names and the list lacks is refused, and so is a
name in the list that it does not name. `"*"` is not read there. A package that
only uses a store it is handed writes `kv = []`. The program's list is the
application's own stores, never a dependency's.

**Exceptions (D15).** `[permissions.except]` lists places that are refused
though a list allows them, for `fs`, `net` and `env`; an exception outranks the
grant. A host exception is judged on the addresses the name resolves to, and
only the addresses that were judged are dialled (`localhost`, an IPv4-mapped
address and `0.0.0.0` do not get past an excepted `127.0.0.1`); a request that
would go through a proxy is refused where a host exception is written. A file
exception is judged where the path lands, links resolved, and refuses a rename
or a removal of a directory that holds the excepted place. The refusals read
`… is excepted by [permissions.except] <kind>`.

**A module built for another host (D10).** `almide build --target wasm` writes
the place lists into the module, and the module judges every place itself, so
on a runtime handed the whole file system it reaches nothing outside its lists.
A relative file place is read from the directory the module is run in. It
compares like with like — a path from the working directory with a place
written from it, an absolute path with an absolute place — and refuses a path
that passes a link, holds a `\`, or holds a `..` after a name. Not implemented:
`[permissions.except]` for `fs` or `net` is refused by that build, because a
module on another host cannot see where a name or a link leads (an open
question of ADR-0041's review).

Tests: `tests/package_grants_test.rs` (`a_name_computed_when_the_program_runs_is_judged_when_it_is_used`,
`a_host_computed_when_the_program_runs_is_judged_before_anything_is_sent`,
`an_address_given_to_start_to_is_held_to_the_list_as_the_host_is`,
`a_path_computed_when_the_program_runs_is_held_to_reading_or_writing_where_it_lands`,
`an_excepted_file_place_is_refused_by_every_way_that_ends_there`,
`a_dependencys_file_places_are_held_to_its_own_lists_when_it_runs`,
`a_wasm_module_built_for_another_host_holds_the_file_places_itself`,
`a_store_a_package_names_is_in_its_list_and_the_list_names_nothing_else`,
`every_route_that_makes_a_program_holds_the_place_lists`).

### File places: `fs`

`[permissions] fs` lists the directories a program may touch at all (#4022):

```toml
[permissions]
fs = ["./data", "/tmp"]
```

A relative entry is a directory of the project, anchored to the directory of
`almide.toml` (as a relative `path` dependency is), so the scope does not move
with the directory the program is started from.

- **Reading and writing.** `fs = { read = ["./data"], write = ["./out"] }`
  holds each directory to one kind: a write under `./data` is refused with
  `fs: "<path>" is outside [permissions] fs.write`, a read under `./out` with
  `… fs.read`. `copy` reads its source and writes its destination; `rename`,
  `remove` and `mkdir_p` write.
- **A dependency's own list** (`[permissions.of.<package>] fs`) is judged in
  the program, by the path's text, before the program's list is judged as
  below: a `\`, a NUL and a `..` after a name are refused, and so is a path
  that passes a link at or below the listed directory (stricter than the
  program's own list, which follows a link that stays inside). Judging asks
  whether a name is a link. That read is the toolchain's own code, as the test
  runner's printing is, and no table is charged for it: a program that only
  writes is granted `FS.write` alone, on every target, and a read in its own
  code or in the dependency's is still refused
  (`tests/permission_table_attack_test.rs`).
- **A call that only writes asks as a write.** `fs.remove` and
  `fs.remove_all` ask whether the path is a directory before they remove it.
  Inside a call whose declaration carries `FS.write` and not `FS.read`, that
  question is judged as a write, so a directory made under a place listed for
  writing only is removed there, while `fs.exists`, `fs.is_dir` and `fs.stat`
  of the same path stay reads and answer nothing
  (`tests/permission_table_attack_test.rs`).
- **Absent** (no `fs` key): every path, as before, when no kind that needs the
  list is granted. `fs = []` allows no path.
- **Resolution, not spelling.** A path is judged by where the OS would reach:
  absolute against the working directory, the longest existing prefix with
  every symlink and `..` resolved by the OS, the rest applied lexically. A
  path that lands outside every granted directory, or passes a dangling
  symlink, is refused before it is touched: `fs.exists`, `fs.is_dir`,
  `fs.is_file` and `fs.is_symlink` answer `false`, every other `fs` call
  `err("fs: \"<path>\" is outside [permissions] fs")`. The no-follow calls
  are judged by where the path leads too, so a link inside a granted
  directory that points out of it can be neither asked about nor removed.
  `copy` and `rename` check both paths, the temp calls the temp dir they
  create in, `glob` its pattern's literal base.
- **Which calls.** Every runtime call whose declaration carries an `FS` leaf
  (C-460) is judged, read off the declaration's category, and its
  declaration says how its path is judged (`@fs_path`, `@fs_glob`,
  `@fs_temp`, `@fs_root`, `@fs_shm_dir`). A program that reaches one with no
  such mark is refused before it is built. The gate
  `every_file_touching_runtime_fn_declares_an_fs_category`
  (`crates/almide-codegen/src/fs_scope.rs`) enumerates the runtime fns that
  touch a file entry from the runtime source and refuses one whose
  declaration carries no `FS` leaf; a `Proc` call is bounded by
  `[permissions] proc` instead.
- **Native** (`almide run`, `almide build`, `almide test`): the build wraps
  each of the program's calls to the fs runtime in the check, with the roots
  baked in and resolved on the first fs call, and calls a scoped twin of the
  runtime fn (`src/cli/fs_scope_twin.rs`: the same bodies with their
  `std::fs` calls made through the scope); the runtime itself is unchanged.
  A test harness build has no `main` and is bounded the same way (#4084).
- **Wasm, embedded host** (`almide run --target wasm`, the wasm leg of
  `almide test`): the same check, from the same source
  (`crates/almide-rt-core/src/fs_scope.rs`), sits in front of the host's one
  fs import, and the host's fs calls go through the same scoped core, so
  both targets refuse the same paths with the same bytes. A
  program that runs as its p3 component (the full-response http family)
  gets the granted directories as its WASI preopens — and, without the key,
  the working directory and the temp dir, no longer `/` — so there the
  refusal is WASI's own error.
- **Wasm, stock runtime**: an artifact from `almide build --target wasm`
  carries the lists and judges each path itself, by its text (above); what
  its operator preopens (`wasmtime --dir`) can only narrow that. The test
  lane's stock runner (`ALMIDE_TEST_WASM_RUNNER=wasmtime`) preopens the listed
  directories. A stock runtime opens a directory for reading and writing
  alike and judges no exception. A place listed for one kind only is opened
  when the other kind is not granted (the front gate then refused every call
  of that kind in the program's own code). A file whose project grants both
  `FS.read` and `FS.write` and
  lists different places for them, or writes `[permissions.except] fs`, is
  not run there: the run says so and the file runs on the native lane
  (`tests/fs_scope_routes_test.rs`,
  `tests/decision_wasmtime_lane_novel_test.rs`).

The check only decides where a path lands; on native and the embedded host
the operation then runs beneath a descriptor of the granted directory it
lands under, opened once on first use (`crates/almide-rt-core/src/fs_scoped_core.rs`,
#4084): the decided segments are walked from that descriptor without
following a symlink (openat2 `RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS` on Linux,
64- and 32-bit, an `O_NOFOLLOW` openat walk on macOS, `NtCreateFile` relative
to the held directory handle with `FILE_OPEN_REPARSE_POINT` on Windows, where
any reparse point — a symlink, a junction — is refused as a symlink is, #4293)
and the last one is opened, created, listed, removed or renamed from its
parent's descriptor. A tree rewritten between the check and the call (a
directory swapped for a symlink) is refused by the call with the same `err`,
never followed. An operation on a granted directory itself runs on its held
descriptor, or from its parent's after the entry there is checked to be the
held directory, and the metadata of an entry the process may not open is taken
by descriptor. On a platform other than Linux, macOS and Windows every scoped
call is refused and the toolchain refuses the key before building. The
p3 component's bound is its preopens, which the runtime (wasmtime-wasi over
cap-std) resolves beneath the preopened descriptor at the call itself. Within a program, `fs.open_root`
(`docs/stdlib/fs.md`) bounds the paths built from untrusted input to one
directory on top of this scope, and its calls refuse a symlink by descriptor
on every leg (#4084), so a rewrite cannot race them.

A project that grants `FS.read` or `FS.write` in `allow` writes the list
(ADR-0041 D2, dialect epoch 18): a program that reads outside its project
(absolute config paths, `$HOME` files, `/dev/stdin`) says so with those places,
or with `fs = ["*"]`. A project with no `allow` key grants neither kind (D12).

Tests: `tests/fs_scope_test.rs`, `tests/fs_scope_routes_test.rs`, `tests/package_grants_test.rs`

### Callbacks: the set rides the value (ADR-0026 D1)

A closure's categories are performed where it is **called**, and the set moves
with the value. Creating a closure performs nothing. The set is solved, never
written:

- **A bare fn-type parameter is transparent.** A function that calls a closure
  it is handed (`f(x)`, or `xs |> list.map(f)`) is reported with the
  parameter, never a guessed callee, and each call site that hands it a
  closure is charged with that closure's set — `apply(paths, (p) => …fs…)`
  carries `IO`, `apply(names, (s) => string.len(s))` carries nothing.
- **A stored or returned value keeps its set**: a `let`/`var` local, a record
  field (the union of every closure stored in that field), a return value, a
  top-level `let`.
- A closure put anywhere else (a list, an option payload, a variant, an
  argument of an unknown callee) joins the pool of its signature (aliases
  expanded, an `effect (A) -> B` slot in its carrier form); calling a value
  read back from such a place is charged with that pool, and a read whose type
  leaves the signature open (a type variable) is charged with every pool it
  could alias. A value passed into a generic parameter is pooled at its
  concrete type by the call site (#4151).
- A stdlib function whose body is the runtime's (`@intrinsic`, `= _`) runs
  each fn-typed argument and keeps none; a value it receives in a type-variable
  parameter is pooled, and its result is read from the pools at the call's
  type. Before #4152 such a body was read as "does nothing", so
  `list.map(paths, fs.read_text)` failed to charge the filesystem-read
  capability. In the current leaf vocabulary it must charge `FS.read`;
  taking a stdlib fn as a value preserves that category.
- **A protocol requirement called through a type variable is charged by the
  type each call passes** (#5064). `drain[H: Read](h: H)` calling `io.read(h, n)`
  is reported as `whatever the read of H does`; a call `drain(stream)` with a
  `TcpStream` is charged `Net.fetch`, a call `drain(io.stdin()!)` `IO.stdin`.
  A generic that passes its own type variable on (`relay[R: Read](r) =
  drain(r)`) carries the slot up to its own callers. When the type at a call
  is not known — the function taken as a value, or a binding the call does not
  fix — the call is charged with every conformer, as before.
  Tests: `tests/effect_category_flow_test.rs`
  (`a_requirement_called_through_a_type_variable_is_charged_by_the_type_each_call_passes`,
  `a_stream_read_through_two_generic_layers_and_a_closure_is_still_charged`).

```
  call_box  → {FS.read}
  make  → {} (effect fn); returns a closure doing {FS.read}
  use_it  → {} + whatever f (arg 1) does
  main  → {FS.read, IO.stdout} (effect fn)
```

`[permissions].allow` is checked on these sets, so a violation names the
function that **runs** the closure, with one path per category (D4). A step
through a callback names the parameter, then the concrete closure when it is
known; where several values may flow (a parameter's other call sites, a
pooled value) the next step is prefixed `e.g.`:

```
error: capability violation: the program reaches what [permissions] does not allow
  FS.read is not in [permissions].allow
  path: main → use_it → f (arg 1 of use_it) → closure (line 3:42 in make) → fs.read_text (line 3:49)
```

The sets live in the effect analysis (`crates/almide-codegen/src/effect_flow/`),
not in `Ty::Fn`: they are computed after type checking and dropped with the
report, so monomorphisation never sees them. No surface syntax is involved.

Tests: `tests/effect_category_flow_test.rs`, `tests/effects_report_callbacks_test.rs`

### Native code from dependencies: `native` (#4093)

The categories above are inferred from Almide code. A dependency's native code
(`native/*.rs`, `[native-deps]` crates and their `build.rs`, `@extern(rust|c)`
fns) runs before and outside that inference, while cargo builds the program.
`[permissions] native` lists the dependency packages allowed to bring it,
each by its origin: a bare name for the root's own dependency entry, a git
source or a directory for a package reached through another dependency:

```toml
[permissions]
native = ["nat", "https://github.com/alice/fastmath", "../vendor/zlibsys"]
```

`build`, `run`, `test` and `bench` refuse an ungranted one on every target;
the root package's own native code needs no grant
([package-system.md §6.4](./package-system.md#64-native-code-from-a-dependency-needs-a-grant-permissions-native)).

### Design layers

- **Layer 1** (implemented): `effect fn` vs `fn` -- the type checker enforces this
- **Layer 2** (implemented): `[permissions].allow` in almide.toml -- restricts stdlib capabilities per package
- **Layer 3** (first implementation, ADR-0041): the consumer grants each dependency its kinds and its places (`[permissions.of.<package>]`), and a dependency with no grant reaches nothing

Test: Effect inference unit tests in `crates/almide-codegen/src/pass_effect_inference.rs` (`#[cfg(test)]` module)

## 9. Error Codes

| Code | Name | Trigger | Fix |
|------|------|---------|-----|
| E006 | Effect isolation violation | Pure `fn` calls an `effect fn` | Mark the caller as `effect fn`; a call whose Result is not already consumed (`!` / `??` / `?` / `match`) also takes `!` — the hint names both steps, and the same expression's `expected T but got Result[T, String]` is not reported separately (#3515, test: `tests/e006_fallible_cascade_test.rs`) |
| E007 | Fan block in pure function | `fan { ... }` used outside effect context | Mark the enclosing function as `effect fn` |
| E008 | Mutable variable capture in fan | `fan` block references a `var` binding | Change `var` to `let`, or copy the value into a `let` before the `fan` |
| E109 | Effect fn run through a value | A pure `fn` runs an `effect fn` it reached as a value (a field, a list element, a stored closure) | Mark the fn `effect fn`, or hand it a value that does no I/O |
| E092 | `@pure` fn is not pure | A `@pure` fn reaches output, an abort, a categorised stdlib call or an `@extern` | Move the call to a caller, or remove `@pure` |
