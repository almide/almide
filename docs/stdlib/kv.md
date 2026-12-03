# kv

State that outlives one request: named key-value stores of `String` values.
`import kv`.

A handler passed to `http.serve` cannot reach a `var` (E008), because several
handlers run at once. What must outlive a request lives in a store instead. A
store answers the same on native and on the embedded wasm host
(`almide run --target wasm`), and the design is recorded in ADR-0020 §4 and
ADR-0040.

```almd check
import kv

let counts = kv.store("counts")

effect fn main() -> Unit = {
  let n = kv.incr(counts, "hits", 1)!
  println("${n}")
}
```

`kv.store(name)` is pure, so a top-level `let` holds the handle. Every read
and write is an `effect fn` returning a `Result`.

## What a store guarantees

- **One read-modify-write.** `kv.update(s, key, f)` reads the value, applies
  `f` once and stores the result, and no other write of that key happens in
  between. `kv.incr` and `kv.take` are atomic the same way: 64 concurrent
  `kv.incr(s, key, 1)` leave exactly 64.
- **No read-then-overwrite.** A `kv.set` or `kv.delete` after a `kv.get` of
  the same key, when the function kept what it read (bound it, tested it, or
  passed it to the write), is refused at check time (E124): another handler
  may have written in between. Use `kv.update`, `kv.incr` or `kv.take`.
- **Bounded.** Every write is held to the limits of the handle it comes
  through, and a write that would pass one is an `err` that changes nothing.
  `kv.store(name)` carries `kv.limits()`: 65536 keys, 1 KiB a key, 1 MiB a
  value, 64 MiB in all.
- **Owned by the package that names it.** The name is a string literal (E123),
  and the store belongs to the package whose source holds the call: the same
  name in a dependency is another store. A handle is opaque, so a package
  reaches another's store only when it is handed the handle.
- **Secrets stay secrets.** `kv.secrets(name)` is a store whose values are
  `Secret[String]` going in and coming out. It is a type of its own, and it is
  not the `kv.store` of the same name.
- **Per test block.** Under `almide test`, each `test` block starts with every
  store empty.

A store lives as long as the process (on the embedded host, the run). No stock
wasm host keeps a store that an update is atomic on, so
`almide build --target wasm` refuses a program that reads or writes one
(E081). The same program runs natively and with `almide run --target wasm`.

## Reading and writing

```almd check
import kv

let prefs = kv.store("prefs")

effect fn main() -> Unit = {
  kv.set(prefs, "theme", "dark")!
  println(kv.get(prefs, "theme")! ?? "unset")
  println(kv.take(prefs, "theme")! ?? "unset")
  println(kv.get(prefs, "theme")! ?? "unset")
}
```

| Function | Answers |
|---|---|
| `kv.get(s, key)` | `some(v)`, or `none` for a key that holds no value. The empty text is a value |
| `kv.set(s, key, value)` | stores `value`, replacing any value there |
| `kv.delete(s, key)` | removes the key; nothing happens if it is absent |
| `kv.take(s, key)` | removes the key and answers the value it held |
| `kv.update(s, key, f)` | applies `f` to the value (`none` if absent); `some(v)` is stored, `none` removes the key; answers `f`'s result |
| `kv.incr(s, key, delta)` | adds `delta` to the Int at the key (absent counts as 0) and answers the sum |

`kv.incr` is an `err` when the stored value is not an Int
(`kv.incr: the stored value is not an Int`) or the sum does not fit in one
(`kv.incr: the sum does not fit in an Int`); the value stays as it was.

## One read-modify-write: `kv.update`

`f` is a pure function from the current value to the next one. It runs exactly
once, and the key is held while it runs.

```almd check
import kv

let carts = kv.store("carts")

effect fn add(user: String, item: String) -> String = {
  let cart = kv.update(carts, user, (cur) => some((cur ?? "") + item + ";"))!
  cart ?? ""
}

effect fn main() -> Unit = {
  let _ = add("ana", "apple")!
  println(add("ana", "pear")!)
}
```

| To do this | Write |
|---|---|
| append, or change a value by what it holds | `kv.update(s, k, (cur) => some(...))` |
| count | `kv.incr(s, k, 1)` |
| read once and remove | `kv.take(s, k)` |
| store only if absent | `kv.update(s, k, (cur) => some(cur ?? v))` |
| remove only if it holds a given value | `kv.update(s, k, (cur) => if cur == some(v) then none else cur)` |

## Limits and expiry

`kv.store_with_limits(name, limits)` carries the limits you give it. A
`KvLimits` is six Ints, and `kv.limits()` is the default to start from.

| Field | Meaning | `kv.limits()` |
|---|---|---|
| `max_keys` | how many keys the store holds | 65536 |
| `max_key_bytes` | the longest key, in UTF-8 bytes | 1024 |
| `max_value_bytes` | the longest value, in UTF-8 bytes | 1048576 |
| `max_bytes` | all keys and values together | 67108864 |
| `ttl_ms` | how long an entry lives after it is written; 0 = until removed | 0 |
| `max_update_ms` | how long an update may hold its key | 30000 |

```almd check
import kv

let sessions = kv.store_with_limits("sessions", { ...kv.limits(), max_keys: 10000, ttl_ms: 1800000 })

effect fn main() -> Unit = {
  match kv.set(sessions, "s-1", "ana") {
    ok(_) => println("stored"),
    err(e) => println("refused: ${e}"),
  }
}
```

A refused write is one of four fixed texts, and none of them names a store, a
key or a value:

- `kv: the key is longer than the store's max_key_bytes`
- `kv: the value is longer than the store's max_value_bytes`
- `kv: the store is full (max_keys)`
- `kv: the store is full (max_bytes)`

An entry past its `ttl_ms` is absent: `kv.get` answers `none`, and it counts
toward no limit. Writing the key again restarts its time. An update that holds
its key longer than `max_update_ms` is abandoned
(`kv: the update ran past the store's max_update_ms and was abandoned`), so one
slow update cannot stop every other writer of that key.

An update of a key that holds no value keeps that key until it ends. A store
keeps at most `max_keys` keys this way: past that, the ones whose
`max_update_ms` has passed are dropped, and if none has, `kv.update`,
`kv.incr` and `kv.take` of one more absent key answer
`kv: the store is full (max_keys)`. An update that never ends leaves nothing
behind that the limits do not count.

## Secret stores

```almd check
import kv
import secret

let tokens = kv.secrets("tokens")

effect fn main() -> Unit = {
  kv.set_secret(tokens, "ana", secret.new("t-123"))!
  let token = kv.take_secret(tokens, "ana")!
  println("${token}")
}
```

`kv.get_secret`, `kv.set_secret`, `kv.delete_secret`, `kv.take_secret` and
`kv.update_secret` answer as the functions without the suffix do, with
`Secret[String]` where those have `String`. What comes out prints as
`Secret(***)` and is read only by `secret.reveal`. There is no secret form of
`incr`. `kv.secrets_with_limits(name, limits)` carries limits as
`kv.store_with_limits` does.

## Diagnostics

| Code | When |
|---|---|
| E123 | the store's name is not a string literal of 1 to 64 of `a-z A-Z 0-9 _ - .`, or `kv.store` is named as a value or piped into |
| E124 | `kv.set` / `kv.delete` after a `kv.get` of the same key whose value the function kept |
| E033 | a handle's field is read or assigned, or a handle is built as a record, outside `kv`; a `KvSecrets` is passed to `kv.get` |
| E081 | `almide build --target wasm` of a program that reads or writes a store |

<!-- BEGIN GENERATED SIGNATURE INDEX (make stdlib-docs) — do not edit by hand -->

## Signature index (16 functions)

```
// The default bounds: 65536 keys, 1 KiB a key, 1 MiB a value, 64 MiB in all, no expiry, 30 s an update.
// @since unreleased
kv.limits() -> KvLimits

// The calling package's store called name (a literal), under kv.limits(). Pure: a top-level `let` can hold it.
// @since unreleased
kv.store(name: String) -> KvStore

// The calling package's store called name (a literal), under limits.
// @since unreleased
kv.store_with_limits(name: String, limits: KvLimits) -> KvStore

// The calling package's secret store called name (a literal), under kv.limits(). Its values are Secrets, and it is not the kv.store of the same name.
// @since unreleased
kv.secrets(name: String) -> KvSecrets

// The calling package's secret store called name (a literal), under limits.
// @since unreleased
kv.secrets_with_limits(name: String, limits: KvLimits) -> KvSecrets

// The value at key, or none: absent, or past the ttl_ms it was written under.
// @since unreleased
effect kv.get(s: KvStore, key: String) -> Option[String]

// Stores value at key, replacing any value there; err, with nothing changed, when a limit refuses it.
// @since unreleased
effect kv.set(s: KvStore, key: String, value: String) -> Unit

// Removes key; nothing happens if it is absent.
// @since unreleased
effect kv.delete(s: KvStore, key: String) -> Unit

// Removes key and returns the value it held, or none. Atomic: of two callers, one gets the value.
// @since unreleased
effect kv.take(s: KvStore, key: String) -> Option[String]

// Atomic per key: f gets the value (none if absent); its result is stored (none removes the key) and returned. Err, with the value as it was, when a limit refuses the result or the update ran past max_update_ms.
// @since unreleased
effect kv.update(s: KvStore, key: String, f: (Option[String]) -> Option[String]) -> Option[String]

// Adds delta to the Int at key (absent counts as 0) and returns the sum; err, with the value as it was, when it is not an Int or the sum does not fit in one.
// @since unreleased
effect kv.incr(s: KvStore, key: String, delta: Int) -> Int

// The Secret at key, or none: absent, or past the ttl_ms it was written under.
// @since unreleased
effect kv.get_secret(s: KvSecrets, key: String) -> Option[Secret[String]]

// Stores value at key, replacing any value there; err, with nothing changed, when a limit refuses it.
// @since unreleased
effect kv.set_secret(s: KvSecrets, key: String, value: Secret[String]) -> Unit

// Removes key; nothing happens if it is absent.
// @since unreleased
effect kv.delete_secret(s: KvSecrets, key: String) -> Unit

// Removes key and returns the Secret it held, or none. Atomic: of two callers, one gets the value.
// @since unreleased
effect kv.take_secret(s: KvSecrets, key: String) -> Option[Secret[String]]

// Atomic per key, as kv.update: f gets the Secret (none if absent); its result is stored (none removes the key) and returned.
// @since unreleased
effect kv.update_secret(s: KvSecrets, key: String, f: (Option[Secret[String]]) -> Option[Secret[String]]) -> Option[Secret[String]]
```

## Type index (1 types)

```
// The bounds of a store: how many keys, how long a key and a value (UTF-8 bytes), the bytes of all keys and values together, how long an entry lives after it is written (0 = until removed), and how long one update may hold its key.
// @since unreleased
type kv.KvLimits = { max_keys: Int, max_key_bytes: Int, max_value_bytes: Int, max_bytes: Int, ttl_ms: Int, max_update_ms: Int }
```

<!-- END GENERATED SIGNATURE INDEX -->
