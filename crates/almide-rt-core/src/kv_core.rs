// kv_core (ADR-0020 §4, ADR-0040, #2699): the key-value store behind `kv`,
// ONE source for two consumers —
//
// - runtime/rs/src/kv.rs `include!`s this file verbatim and keeps one
//   `AlmideKvTables` for the whole process, so every worker thread of
//   `http.serve` reads and writes the same stores;
// - almide-wasm-run links this crate and keeps one table per run for the
//   embedded host's kv ops (dropped with the run, as a native process's is at
//   exit).
//
// Both reach it through ONE entry, `AlmideKvTables::call`, with the operands
// stdlib/kv.almd builds: the handle's limits, the store's id and the key in
// one text, the value in the other. So the two hosts answer by the same code
// from the same bytes.
//
// EVERY STORE IS BOUNDED (ADR-0040 D1). A write is held to the limits of the
// handle it came through (`AlmideKvLimits`: how many keys, how long a key and
// a value, how many bytes in all, how long an entry lives), and a write that
// would pass one is refused with an err and changes nothing. So a store that
// takes its keys from requests cannot grow without end, whatever the
// requests are. An entry past its time is absent to every read and is
// dropped before a store is called full.
//
// A key is updated in two steps, so that the function an update applies runs
// in the program and never under a lock of this file: `begin` takes the key
// and answers its value, and the taker's `commit` stores the result and gives
// the key back. While a key is taken, a `get` still answers the value stored
// (the update shows with its write), and another thread's write or `begin`
// waits. That makes an update linearizable per key with its function called
// exactly once: N threads each adding 1 leave N.
//
// AN UPDATE THAT NEVER COMES BACK IS BOUNDED TOO. An update of an absent key
// holds a cell with no value until it commits, and one whose function aborted
// under a contained handler never does. Such a cell is no stored key, so
// `max_keys` and `max_bytes` do not see it; left alone, a request that names a
// new key and aborts its update would leave one behind each time. So a store
// holds at most `max_keys` of them: at that number the ones whose hold ran out
// are dropped (their update is over, as far as the store can tell), and an
// update of one more absent key is refused if none did.
//
// THE WAIT IS BOUNDED (ADR-0040 D4). A key is held for at most the taker's
// `max_update_ms`. Past that, the next writer takes it over, and the late
// `commit` of the thread that held it is refused: its update never happened,
// as far as the store can tell. So an update whose function runs away costs
// its own request, and every other writer of the key goes on within the
// hold.
//
// A thread never waits while it holds a key: the function between `begin`
// and `commit` is pure, so it cannot reach this store. A thread that takes a
// key it still holds is resuming after an update it gave up half way (its
// function aborted inside an `http.serve` handler, #4203).
//
// Every err text is fixed: none names a store, a key or a value, so an err
// that reaches a log or a response carries nothing a request chose.
//
// Splice discipline (lib.rs): no `crate::` paths, no `mod`, no `use` lines.

pub const ALMIDE_KV_ERR_KEY: &str = "kv: the key is longer than the store's max_key_bytes";
pub const ALMIDE_KV_ERR_VALUE: &str = "kv: the value is longer than the store's max_value_bytes";
pub const ALMIDE_KV_ERR_KEYS: &str = "kv: the store is full (max_keys)";
pub const ALMIDE_KV_ERR_BYTES: &str = "kv: the store is full (max_bytes)";
pub const ALMIDE_KV_ERR_HOLD: &str = "kv: the update ran past the store's max_update_ms and was abandoned";
pub const ALMIDE_KV_ERR_OPERAND: &str = "kv: malformed operand";

/// The bounds a write is held to: those of the handle it came through
/// (`KvLimits` in stdlib/kv.almd).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AlmideKvLimits {
    /// How many keys the store may hold.
    pub max_keys: usize,
    /// The longest key, in UTF-8 bytes.
    pub max_key_bytes: usize,
    /// The longest value, in UTF-8 bytes.
    pub max_value_bytes: usize,
    /// The bytes of every key and value the store may hold together.
    pub max_bytes: usize,
    /// How long an entry lives after the write that stored it; none = until
    /// it is removed.
    pub ttl: Option<std::time::Duration>,
    /// How long one update may hold its key before another writer takes it
    /// over.
    pub hold: std::time::Duration,
}

impl AlmideKvLimits {
    /// The limits a handle carries, as stdlib/kv.almd writes them:
    /// `<max_keys>,<max_key_bytes>,<max_value_bytes>,<max_bytes>,<ttl_ms>,<max_update_ms>`,
    /// each a decimal Int. A negative bound is 0 (nothing fits), a `ttl_ms`
    /// of 0 or less means entries do not expire, and an update holds its key
    /// for at least 1 ms.
    pub fn parse(spec: &str) -> Result<AlmideKvLimits, String> {
        let mut fields = spec.split(',').map(|f| f.parse::<i64>());
        let mut next = || fields.next().and_then(Result::ok).ok_or_else(|| ALMIDE_KV_ERR_OPERAND.to_string());
        let bound = |n: i64| usize::try_from(n.max(0)).unwrap_or(usize::MAX);
        let limits = AlmideKvLimits {
            max_keys: bound(next()?),
            max_key_bytes: bound(next()?),
            max_value_bytes: bound(next()?),
            max_bytes: bound(next()?),
            ttl: Some(next()?).filter(|ms| *ms > 0).map(|ms| std::time::Duration::from_millis(ms as u64)),
            hold: std::time::Duration::from_millis(next()?.max(1) as u64),
        };
        if fields.next().is_some() {
            return Err(ALMIDE_KV_ERR_OPERAND.to_string());
        }
        Ok(limits)
    }
}

/// One operation of the store, as a host op or a native intrinsic names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlmideKvOp {
    /// The value at a key: `1` then the value, or `0`.
    Get,
    /// Stores `b` at a key.
    Put,
    /// Removes a key.
    Delete,
    /// Takes a key for an update and answers as `Get` does.
    Begin,
    /// Ends the caller's update: `b` is `1` then the value to store, `0` to
    /// remove the key, or empty to give the key back unchanged.
    Commit,
}

/// One key: the value stored (none = absent), when it stops being there, and
/// the thread updating it with the time its hold runs out.
struct AlmideKvCell {
    value: Option<String>,
    expires: Option<std::time::Instant>,
    updating: Option<(std::thread::ThreadId, std::time::Instant)>,
}

impl AlmideKvCell {
    /// The value a reader gets at `now`: none once the entry's time is over.
    fn live(&self, now: std::time::Instant) -> Option<&String> {
        match self.expires {
            Some(at) if at <= now => None,
            _ => self.value.as_ref(),
        }
    }
}

/// One store's keys, and what its stored entries add up to.
#[derive(Default)]
struct AlmideKvKeys {
    cells: std::collections::BTreeMap<String, AlmideKvCell>,
    /// How many cells hold a value (expired ones included until dropped).
    stored: usize,
    /// The bytes of those cells' keys and values.
    bytes: usize,
}

impl AlmideKvKeys {
    /// Drops the value of `key`, keeping the cell while a thread holds it.
    fn clear(&mut self, key: &str) {
        let Some(cell) = self.cells.get_mut(key) else { return };
        if let Some(old) = cell.value.take() {
            self.stored -= 1;
            self.bytes -= key.len() + old.len();
        }
        cell.expires = None;
        if cell.updating.is_none() {
            self.cells.remove(key);
        }
    }

    /// Drops every entry whose time is over at `now`.
    fn sweep(&mut self, now: std::time::Instant) {
        let over: std::vec::Vec<String> =
            self.cells.iter().filter(|(_, c)| c.value.is_some() && c.live(now).is_none()).map(|(k, _)| k.clone()).collect();
        for key in over {
            self.clear(&key);
        }
    }

    /// Why `value` cannot be stored at `key` under `limits`, or none. A full
    /// store first drops what has expired.
    fn refusal(&mut self, key: &str, value: &str, limits: &AlmideKvLimits, now: std::time::Instant) -> Option<&'static str> {
        if key.len() > limits.max_key_bytes {
            return Some(ALMIDE_KV_ERR_KEY);
        }
        if value.len() > limits.max_value_bytes {
            return Some(ALMIDE_KV_ERR_VALUE);
        }
        let full = |keys: &AlmideKvKeys| {
            let old = keys.cells.get(key).and_then(|c| c.value.as_ref()).map(|v| key.len() + v.len());
            let stored = keys.stored + usize::from(old.is_none());
            let bytes = keys.bytes - old.unwrap_or(0) + key.len() + value.len();
            if stored > limits.max_keys {
                Some(ALMIDE_KV_ERR_KEYS)
            } else if bytes > limits.max_bytes {
                Some(ALMIDE_KV_ERR_BYTES)
            } else {
                None
            }
        };
        full(self)?;
        self.sweep(now);
        full(self)
    }

    /// Stores `value` at `key`, already admitted by [`Self::refusal`], and
    /// gives the key back.
    fn store(&mut self, key: &str, value: &str, limits: &AlmideKvLimits, now: std::time::Instant) {
        let expires = limits.ttl.and_then(|ttl| now.checked_add(ttl));
        match self.cells.get_mut(key) {
            Some(cell) => {
                match cell.value.replace(value.to_string()) {
                    Some(old) => self.bytes -= old.len(),
                    None => {
                        self.stored += 1;
                        self.bytes += key.len();
                    }
                }
                self.bytes += value.len();
                cell.expires = expires;
                cell.updating = None;
            }
            None => {
                self.cells.insert(key.to_string(), AlmideKvCell { value: Some(value.to_string()), expires, updating: None });
                self.stored += 1;
                self.bytes += key.len() + value.len();
            }
        }
    }

    /// Gives `key` back; with `remove`, its value goes too.
    fn release(&mut self, key: &str, remove: bool) {
        let Some(cell) = self.cells.get_mut(key) else { return };
        cell.updating = None;
        if remove || cell.value.is_none() {
            self.clear(key);
        }
    }

    /// How many cells hold no value: absent keys an update took and has not
    /// given back.
    fn held(&self) -> usize {
        self.cells.len() - self.stored
    }

    /// Drops every cell with no value whose hold ran out at `now`: updates
    /// of absent keys that never came back. A commit that arrives after this
    /// finds the key no longer held and is refused.
    fn sweep_holds(&mut self, now: std::time::Instant) {
        self.cells.retain(|_, c| c.value.is_some() || c.updating.is_some_and(|(_, until)| until > now));
    }

    /// Whether `me` still holds `key`: false once another writer took it
    /// over.
    fn holds(&self, key: &str, me: std::thread::ThreadId) -> bool {
        self.cells.get(key).and_then(|c| c.updating).is_some_and(|(by, _)| by == me)
    }
}

/// One store: its keys behind one lock, and the signal that a key of it was
/// given back.
#[derive(Default)]
struct AlmideKvStore {
    keys: std::sync::Mutex<AlmideKvKeys>,
    freed: std::sync::Condvar,
}

impl AlmideKvStore {
    fn lock(&self) -> std::sync::MutexGuard<'_, AlmideKvKeys> {
        self.keys.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The store's keys once no other thread holds `key`. The wait ends when
    /// the holder gives the key back or its hold runs out.
    fn wait_free(&self, key: &str, me: std::thread::ThreadId) -> std::sync::MutexGuard<'_, AlmideKvKeys> {
        let mut keys = self.lock();
        loop {
            let left = match keys.cells.get(key).and_then(|c| c.updating) {
                Some((by, until)) if by != me => until.saturating_duration_since(std::time::Instant::now()),
                _ => return keys,
            };
            if left.is_zero() {
                return keys;
            }
            keys = self.freed.wait_timeout(keys, left).unwrap_or_else(std::sync::PoisonError::into_inner).0;
        }
    }
}

/// Every store of one process (native) or of one run (the embedded host), by
/// its id. A store exists from its first write or update on; a program names
/// its stores by literals (E123), so their number is fixed by its source.
#[derive(Default)]
pub struct AlmideKvTables {
    stores: std::sync::Mutex<std::collections::BTreeMap<String, std::sync::Arc<AlmideKvStore>>>,
}

impl AlmideKvTables {
    /// A table with every store empty.
    pub const fn new() -> Self {
        AlmideKvTables { stores: std::sync::Mutex::new(std::collections::BTreeMap::new()) }
    }

    fn store(&self, id: &str) -> std::sync::Arc<AlmideKvStore> {
        let mut stores = self.stores.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match stores.get(id) {
            Some(s) => std::sync::Arc::clone(s),
            None => std::sync::Arc::clone(stores.entry(id.to_string()).or_default()),
        }
    }

    fn existing(&self, id: &str) -> Option<std::sync::Arc<AlmideKvStore>> {
        self.stores.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(id).cloned()
    }

    /// One operation in the text form both hosts carry it in: `a` is
    /// `<limits>;<chars in the id>\n<id><key>` ([`almide_kv_operand`]) and
    /// `b` the value, as [`AlmideKvOp`] says per operation. A read answers
    /// `1` then the value or `0`; a write answers the empty text.
    pub fn call(&self, op: AlmideKvOp, a: &str, b: &str) -> Result<String, String> {
        let (spec, id, key) = almide_kv_operand(a).ok_or_else(|| ALMIDE_KV_ERR_OPERAND.to_string())?;
        let limits = AlmideKvLimits::parse(spec)?;
        let read = |value: Option<String>| match value {
            Some(v) => format!("1{v}"),
            None => "0".to_string(),
        };
        match op {
            AlmideKvOp::Get => Ok(read(self.get(id, key))),
            AlmideKvOp::Begin => self.begin(id, key, &limits).map(read),
            AlmideKvOp::Put => self.put(id, key, b, &limits).map(|()| String::new()),
            AlmideKvOp::Delete => {
                self.delete(id, key);
                Ok(String::new())
            }
            AlmideKvOp::Commit => {
                match (b.strip_prefix('1'), b) {
                    (Some(value), _) => self.commit(id, key, Some(value), &limits)?,
                    (None, "0") => self.commit(id, key, None, &limits)?,
                    (None, "") => self.abandon(id, key),
                    _ => return Err(ALMIDE_KV_ERR_OPERAND.to_string()),
                }
                Ok(String::new())
            }
        }
    }

    /// The value stored at `key`, or none: absent, or past its time. A key
    /// another thread is updating still answers the value stored.
    pub fn get(&self, id: &str, key: &str) -> Option<String> {
        let store = self.existing(id)?;
        let keys = store.lock();
        keys.cells.get(key).and_then(|c| c.live(std::time::Instant::now())).cloned()
    }

    /// Stores `value` at `key` under `limits`, or refuses and changes
    /// nothing. Waits, within the holder's hold, while another thread
    /// updates the key.
    pub fn put(&self, id: &str, key: &str, value: &str, limits: &AlmideKvLimits) -> Result<(), String> {
        let store = self.store(id);
        let mut keys = store.wait_free(key, std::thread::current().id());
        let now = std::time::Instant::now();
        if let Some(why) = keys.refusal(key, value, limits, now) {
            return Err(why.to_string());
        }
        keys.store(key, value, limits, now);
        drop(keys);
        store.freed.notify_all();
        Ok(())
    }

    /// Removes `key`; nothing happens if it is absent. Waits, within the
    /// holder's hold, while another thread updates the key.
    pub fn delete(&self, id: &str, key: &str) {
        let Some(store) = self.existing(id) else { return };
        let mut keys = store.wait_free(key, std::thread::current().id());
        keys.release(key, true);
        drop(keys);
        store.freed.notify_all();
    }

    /// Takes `key` for an update and answers the value stored (none = absent
    /// or past its time). Waits, within the holder's hold, while another
    /// thread updates the key. Refused for a key longer than `limits` admit:
    /// the update could never store at it. Refused for an absent key when
    /// `max_keys` absent keys are already held by updates still within their
    /// hold: a held key with no value is a cell the limits do not count, and
    /// an update that never comes back keeps it.
    pub fn begin(&self, id: &str, key: &str, limits: &AlmideKvLimits) -> Result<Option<String>, String> {
        if key.len() > limits.max_key_bytes {
            return Err(ALMIDE_KV_ERR_KEY.to_string());
        }
        let me = std::thread::current().id();
        let store = self.store(id);
        let mut keys = store.wait_free(key, me);
        let now = std::time::Instant::now();
        if keys.cells.get(key).is_some_and(|c| c.value.is_some() && c.live(now).is_none()) {
            keys.clear(key);
        }
        // A hold too long for the clock to name is one that never runs out.
        let far = std::time::Duration::from_secs(60 * 60 * 24 * 365);
        let until = now.checked_add(limits.hold).or_else(|| now.checked_add(far)).unwrap_or(now);
        match keys.cells.get_mut(key) {
            Some(cell) => {
                cell.updating = Some((me, until));
                Ok(cell.value.clone())
            }
            None => {
                if keys.held() >= limits.max_keys {
                    keys.sweep_holds(now);
                }
                if keys.held() >= limits.max_keys {
                    return Err(ALMIDE_KV_ERR_KEYS.to_string());
                }
                keys.cells.insert(key.to_string(), AlmideKvCell { value: None, expires: None, updating: Some((me, until)) });
                Ok(None)
            }
        }
    }

    /// Ends this thread's update of `key`: stores `value` (none removes the
    /// key) and gives the key back. Refused, with the key given back and its
    /// value as it was, when `limits` do not admit the value; refused with
    /// nothing touched when this thread no longer holds the key (its hold ran
    /// out and another writer took over).
    pub fn commit(&self, id: &str, key: &str, value: Option<&str>, limits: &AlmideKvLimits) -> Result<(), String> {
        let store = self.store(id);
        let mut keys = store.lock();
        if !keys.holds(key, std::thread::current().id()) {
            return Err(ALMIDE_KV_ERR_HOLD.to_string());
        }
        let now = std::time::Instant::now();
        let done = match value {
            Some(v) => match keys.refusal(key, v, limits, now) {
                Some(why) => {
                    keys.release(key, false);
                    Err(why.to_string())
                }
                None => {
                    keys.store(key, v, limits, now);
                    Ok(())
                }
            },
            None => {
                keys.release(key, true);
                Ok(())
            }
        };
        drop(keys);
        store.freed.notify_all();
        done
    }

    /// Gives back a key this thread took with `begin` without writing it. A
    /// key this thread does not hold is left as it is.
    pub fn abandon(&self, id: &str, key: &str) {
        let Some(store) = self.existing(id) else { return };
        let mut keys = store.lock();
        if !keys.holds(key, std::thread::current().id()) {
            return;
        }
        keys.release(key, false);
        drop(keys);
        store.freed.notify_all();
    }

    /// How many absent keys of store `id` an update holds: cells with no
    /// value, which `max_keys` bounds on their own count.
    pub fn held(&self, id: &str) -> usize {
        self.existing(id).map_or(0, |store| store.lock().held())
    }

    /// How many keys of store `id` hold a value, and the bytes of those keys
    /// and values: what `max_keys` and `max_bytes` are held against.
    pub fn size(&self, id: &str) -> (usize, usize) {
        match self.existing(id) {
            Some(store) => {
                let keys = store.lock();
                (keys.stored, keys.bytes)
            }
            None => (0, 0),
        }
    }
}

/// `<limits>;<chars in the id>\n<id><key>` as (limits, id, key): the one
/// operand that carries a handle and a key (stdlib/kv.almd `__at`). The id's
/// length is given, so neither the id nor the key needs a separator it could
/// itself hold.
pub fn almide_kv_operand(a: &str) -> Option<(&str, &str, &str)> {
    let (head, rest) = a.split_once('\n')?;
    let (spec, count) = head.split_once(';')?;
    let count: usize = count.parse().ok()?;
    let cut = match rest.char_indices().nth(count) {
        Some((i, _)) => i,
        None if rest.chars().count() == count => rest.len(),
        None => return None,
    };
    let (id, key) = rest.split_at(cut);
    Some((spec, id, key))
}
