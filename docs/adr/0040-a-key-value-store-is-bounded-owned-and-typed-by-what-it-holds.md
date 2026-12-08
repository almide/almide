# ADR-0040: A key-value store is bounded, owned by the package that names it, and typed by what it holds

- **Status**: Accepted (2026-12-02). The owner ruled on 2026-12-02 that the dangers `kv` would otherwise leave to the caller are to be closed by construction, because the language is meant for security work too. The mechanisms and the default values below are the implementer's choices under that ruling.
- **Date**: 2026-12-02
- **Scope**: the `kv` module (ADR-0020 §4) on every leg that serves it: native, the embedded wasm host, the reference interpreter. A stock wasm artifact still refuses `kv` at check time (E081, ADR-0020 §4.4).
- **Related**:
  - ADR-0020 §4 (state lives in `kv`; `update` is the one read-modify-write), §4.4 (which hosts keep a store). This ADR adds to §4.2's surface and changes none of its semantics.
  - ADR-0024 D3 (every `kv` function is `@ordered`).
  - ADR-0026 D2 (the effect category `KV`).
  - Security table rows 9 (resource exhaustion), 17–19 (capabilities), 20–21 (secrets): `docs/roadmap/active/security-by-construction.md`.
  - #2699 (kv), #2705 (tracking).

## Context

ADR-0020 §4 gives a served handler one place for state that outlives a request: a named map from String keys to String values, with `update` as its atomic read-modify-write. As first written, five things were left to the program's care:

1. **A store had no bound.** A handler that stores under a key taken from a request (`kv.set(sessions, req.cookie, …)`) lets any client grow the process until it dies. Nothing expired.
2. **A store was reached by its name.** `kv.store("sessions")` in any module, a dependency's included, was the same store. The effect category `KV` says a package uses stores, not which ones.
3. **Read-then-write compiled.** `kv.set(s, k, f(kv.get(s, k)!))` loses an update under concurrency. `update` existed, and nothing steered a program to it.
4. **An update held its key for as long as its function ran.** The function is pure, but a pure function can run for a long time, and every other writer of that key waited for it without limit.
5. **A secret was a String.** A token kept in a store came back as a String that prints and logs like any other, although `Secret[A]` exists for exactly that (C-438).

A reader of generated code cannot be asked to notice any of the five. Each is closed here by the first means that applies, in this order: make it unwritable, bound it by default, refuse it at run time.

## Decision

### D1 — every store is bounded

A handle carries limits, and every write through it is held to them:

```almide
type KvLimits = {
  max_keys: Int,         // how many keys the store may hold
  max_key_bytes: Int,    // the longest key, in UTF-8 bytes
  max_value_bytes: Int,  // the longest value, in UTF-8 bytes
  max_bytes: Int,        // the bytes of all keys and values together
  ttl_ms: Int,           // how long an entry lives after it is written; 0 = until removed
  max_update_ms: Int,    // how long one update may hold its key (D4)
}
```

- `kv.limits()` is the default: 65536 keys, 1024-byte keys, 1 MiB values, 64 MiB in all, no expiry, 30 s an update. `kv.store(name)` uses it; `kv.store_with_limits(name, limits)` takes another, usually `{ ...kv.limits(), ttl_ms: 1800000 }`.
- A write that would pass a limit is an `err` and **changes nothing**: the key keeps the value it had. `set`, `update`, `incr` and the secret forms are all held the same way. Replacing a key the store already holds is not a new key.
- The texts of the errs are fixed and name no store, key or value: `kv: the key is longer than the store's max_key_bytes`, `kv: the value is longer than the store's max_value_bytes`, `kv: the store is full (max_keys)`, `kv: the store is full (max_bytes)`. An err that reaches a log or a response carries nothing a request chose.
- An entry past its `ttl_ms` is absent to every read, and a store drops what has expired before it calls itself full. The time is that of the handle the entry was written through; a write restarts it.
- The limits belong to the handle, not to the store. Only the owning package makes handles (D2), so it decides them, and there is no "first registration wins" for two modules to race on.
- A negative bound is 0 (nothing fits). It never wraps into a large one.
- An update of an absent key holds that key, with no value, until it commits; one whose function aborted under a contained handler never does. A held key with no value is no stored key, so `max_keys` and `max_bytes` do not count it, and a request that names a new key and aborts its update would leave one behind each time. So a store holds at most `max_keys` of them: at that number the ones past their `max_update_ms` (D4) are dropped, their late commit refused, and if none is past it an `update`, `incr` or `take` of one more absent key is `kv: the store is full (max_keys)` before it reads. What a store keeps is therefore bounded by its limits whatever its updates do.
- `kv.incr` refuses a sum that does not fit in an Int (`kv.incr: the sum does not fit in an Int`) and leaves the value as it was. A counter does not wrap.

There is no eviction. A full store refuses; it does not drop a live entry to make room, because which entry a program can afford to lose is not something the store can know. A cache sets `ttl_ms`.

### D2 — a store belongs to the package whose source names it

- The name passed to `kv.store` (and its three siblings) is a **string literal** of 1 to 64 characters from `a-z A-Z 0-9 _ - .` (E123). A program's stores are therefore the ones its source names: no request, and no computed text, can make one.
- The compiler writes the calling package into the call. `kv.store("sessions")` is lowered to an internal function with the package's name first, and the store's id is `<kind>/<package>/<name>`. The same literal in two packages names two stores.
- The package is visibility's project identity (#870): a dependency's root name for any of its modules, and the empty text for the application's own modules. No bundled stdlib module names a store (gated), so the empty owner is the application's alone.
- `@caller_package` is the stdlib's declaration: outside the stdlib it is E085, so a package cannot have the compiler tell it who calls it.
- A handle (`KvStore`, `KvSecrets`) is opaque: its field is neither readable nor assignable and it cannot be built outside `kv` (E033). The assignment matters as much as the rest: a handle whose text a program could replace would be a handle to any store, under any limits, and a secret store read as a plain one. The internal functions are `local`. So the only way a package reaches another's store is to be handed the handle, which is the capability.
- Naming `kv.store` as a value, or piping into it, is E123 too: the call would not be the one the lowering rewrites.

What this does not do: it does not let a manifest grant a dependency a store. Passing the handle is the grant, and it is visible in the call that makes it.

### D3 — a write that does not read is refused after a read of the same key

`kv.set`, `kv.delete` and their secret forms write a key without reading it. In one function body, after a `kv.get` (or `kv.get_secret`) whose store and key are written the same way, on a path that runs both, the write is **E124** when the program kept what it read:

- the read is an argument of the write (`kv.set(s, k, f(kv.get(s, k)!))`), or
- its value is bound to a name (`let n = kv.get(s, k)!`, a `var`, an assignment), or
- it is in a condition (`if`, `match`, `guard`, `while`).

A read whose value only goes out — printed, asserted, passed to a call — is not kept, so a test that writes, asserts on a read, and writes again checks. Two arms of one `if` / `match` are not one path, so a handler that reads under `GET` and writes under `PUT` checks. A method-style call (`s.get(k)`) and a piped one are read the same as `kv.get(s, k)`.

Every program the rule refuses has a form that is correct under concurrency, and the diagnostic names it:

| Intent | Form |
|---|---|
| decide the new value from the current one | `kv.update(s, k, (cur) => …)` |
| count | `kv.incr(s, k, n)` |
| read and remove (a one-time token) | `kv.take(s, k)` |
| store only if absent (cache-aside after an effectful fetch) | `kv.update(s, k, (cur) => some(cur ?? fetched))` |
| store whatever is there | `kv.update(s, k, (_) => some(v))` |

`kv.take(s, k)` is new with this ADR: it removes the key and returns the value it held, atomically, so of two callers one gets the value. Without it the rule would have left read-and-remove with no correct spelling, and that is the shape of every one-time token.

The rule reads one function body at a time and compares the arguments as written (a name, a literal, a field, an interpolation or a call over those). A read and a write split across two functions, or a key named two ways, is not seen. It refuses the form a program reaches for first; it is not a proof that no lost update exists.

### D4 — an update holds its key for a bounded time

An update takes its key, runs its function, and commits. It holds the key for at most `max_update_ms` (default 30 s, at least 1 ms). Past that, the next writer of the key takes it over, and the late commit is refused with `kv: the update ran past the store's max_update_ms and was abandoned`, changing nothing.

So an update whose function runs away costs its own request an err, and every other writer of that key waits at most the hold. A late commit that no writer overtook still lands: nobody was kept waiting, and the update is as atomic as an on-time one.

A reader never waits: `get` answers the value stored, and an update shows with its commit.

### D5 — a store of secrets is a different type and a different store

```almide
let tokens = kv.secrets("tokens")              // KvSecrets
kv.set_secret(tokens, id, env.secret("API")!)   // takes Secret[String]
kv.get_secret(tokens, id)!                      // Secret[String]?
```

- `KvSecrets` is not `KvStore`: `kv.get(tokens, id)` does not type-check.
- The id's kind differs (`x/…` against `s/…`), so `kv.store("tokens")` is another store, empty of the secrets.
- What comes out is a `Secret[String]`: it prints as `Secret(***)`, compares in constant time, and is read only by `secret.reveal`.

The family is a matrix, gated: `store`, `store_with_limits`, `get`, `set`, `delete`, `take`, `update` each have a secret form (`secrets`, `secrets_with_limits`, `get_secret`, `set_secret`, `delete_secret`, `take_secret`, `update_secret`). `incr` has none, on purpose: a counter is not a secret.

### D6 — one store, one entry, three legs

Native and the embedded wasm host call the same store through one entry with the same two texts (the handle and key; the value), so the limits, the expiry and the err texts are the same code on both. The reference interpreter restates all of it independently, so the three-way oracle compares two implementations.

## Consequences

- `kv.set` and `kv.delete` are fallible in a way a program meets: a full store is an `err`. They were already `effect fn`, so the call sites (`kv.set(…)!`) do not change.
- A store name cannot be computed. A program that wants one store per tenant keys by tenant inside one store (`"${tenant}:${key}"`), which is also what keeps the number of stores fixed.
- Two handles of one store may carry different limits; the owning package wrote both.
- Memory is bounded per store by `max_bytes` plus a fixed overhead per key, and the number of stores by the program's source. A key being updated when its update aborts is released at once inside `http.serve` (#4203) and after `max_update_ms` anywhere else.
- A stock host mapping (#2702) inherits the shape: a store id is a label per package, limits are checked before the host is called, and a secret store is a separate bucket.

## Alternatives

- **Limits as a global process setting.** Rejected: the bound a session store wants and the bound a rate-limit table wants differ, and a global one is set by whoever writes it last.
- **Evict the oldest entry when full.** Rejected as the default: silently dropping a live session or a rate-limit counter is a security failure of its own. Expiry is opt-in and explicit.
- **Declare stores in the manifest and grant them to dependencies there** (the shape of `[permissions] fs`). Not taken now: a handle passed as an argument already says which code may use which store, at the place it happens. A manifest grant can be added later without changing a program.
- **Make read-then-write a warning.** Rejected: the reader of generated code does not see warnings, and every refused program has a correct form.
- **Compare-and-swap with versions instead of `update`.** ADR-0020 §10 already chose `update`; nothing here needs to reopen it.
- **Kill an update that overruns.** A native thread cannot be killed safely. Taking the key over bounds what others wait for, which is the part that can be guaranteed.
- **A `Secret` flag on values of one store type.** Rejected: one `get` that sometimes returns a secret as a String is the hole.

## Open

- A per-package quota across all of a package's stores (today the bound is per store, and a package's stores are fixed by its source).
- A manifest view of which packages name stores, beside the `KV` category.
