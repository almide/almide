//! `kv`'s leaves for the interpreter (ADR-0020 §4, ADR-0040, #2699): the
//! third vote on what a store answers. It is restated here over a map of the
//! interp's own, on purpose independent of the store the two targets share
//! (crates/almide-rt-core/src/kv_core.rs): the limits, the expiry, the texts
//! of the errs and the operand's shape are all written a second time, so an
//! agreement of the three legs is an agreement of two implementations.
//!
//! The interp runs one program on one thread, so a key taken for an update
//! is never waited on and never taken over: `__begin` notes the key and
//! `__commit` requires the note.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

const ERR_KEY: &str = "kv: the key is longer than the store's max_key_bytes";
const ERR_VALUE: &str = "kv: the value is longer than the store's max_value_bytes";
const ERR_KEYS: &str = "kv: the store is full (max_keys)";
const ERR_BYTES: &str = "kv: the store is full (max_bytes)";
const ERR_HOLD: &str = "kv: the update ran past the store's max_update_ms and was abandoned";
const ERR_OPERAND: &str = "kv: malformed operand";

struct Entry {
    value: String,
    expires: Option<Instant>,
}

/// (store id, key).
type At = (String, String);

#[derive(Default)]
struct Stores {
    entries: BTreeMap<At, Entry>,
    /// The keys an update has begun and not committed.
    begun: BTreeSet<At>,
}

struct Limits {
    max_keys: usize,
    max_key_bytes: usize,
    max_value_bytes: usize,
    max_bytes: usize,
    ttl: Option<Duration>,
}

thread_local! {
    static STORES: RefCell<Stores> = RefCell::new(Stores::default());
}

/// Forget every store of the previous program; a new interpreter starts with
/// every store empty, as a new process does.
pub(crate) fn reset() {
    STORES.with(|s| *s.borrow_mut() = Stores::default());
}

/// `<max_keys>,<max_key_bytes>,<max_value_bytes>,<max_bytes>,<ttl_ms>,<max_update_ms>`.
fn limits(spec: &str) -> Option<Limits> {
    let fields: Vec<i64> = spec.split(',').map(|f| f.parse().ok()).collect::<Option<_>>()?;
    let [keys, key_bytes, value_bytes, bytes, ttl_ms, _update_ms] = fields.as_slice() else { return None };
    let bound = |n: &i64| usize::try_from((*n).max(0)).unwrap_or(usize::MAX);
    Some(Limits {
        max_keys: bound(keys),
        max_key_bytes: bound(key_bytes),
        max_value_bytes: bound(value_bytes),
        max_bytes: bound(bytes),
        ttl: (*ttl_ms > 0).then(|| Duration::from_millis(*ttl_ms as u64)),
    })
}

/// `<limits>;<chars in the id>\n<id><key>` as (limits, (id, key)).
fn operand(a: &str) -> Option<(Limits, At)> {
    let (head, rest) = a.split_once('\n')?;
    let (spec, count) = head.split_once(';')?;
    let count: usize = count.parse().ok()?;
    let mut chars = rest.chars();
    let id: String = chars.by_ref().take(count).collect();
    if id.chars().count() != count {
        return None;
    }
    Some((limits(spec)?, (id, chars.collect())))
}

impl Stores {
    fn live(&self, at: &At, now: Instant) -> Option<&String> {
        self.entries.get(at).filter(|e| e.expires.is_none_or(|t| t > now)).map(|e| &e.value)
    }

    /// Why `value` cannot be stored at `at`, or none. What has expired in the
    /// store is dropped first, so it never counts against a bound.
    fn refusal(&mut self, at: &At, value: &str, l: &Limits, now: Instant) -> Option<&'static str> {
        if at.1.len() > l.max_key_bytes {
            return Some(ERR_KEY);
        }
        if value.len() > l.max_value_bytes {
            return Some(ERR_VALUE);
        }
        self.entries.retain(|k, e| k.0 != at.0 || e.expires.is_none_or(|t| t > now));
        let others = self.entries.iter().filter(|(k, _)| k.0 == at.0 && *k != at);
        let (keys, bytes) = others.fold((1, at.1.len() + value.len()), |(n, b), (k, e)| (n + 1, b + k.1.len() + e.value.len()));
        if keys > l.max_keys {
            Some(ERR_KEYS)
        } else if bytes > l.max_bytes {
            Some(ERR_BYTES)
        } else {
            None
        }
    }

    fn store(&mut self, at: At, value: &str, l: &Limits, now: Instant) {
        let expires = l.ttl.and_then(|ttl| now.checked_add(ttl));
        self.entries.insert(at, Entry { value: value.to_string(), expires });
    }
}

fn read(value: Option<&String>) -> String {
    match value {
        Some(v) => format!("1{v}"),
        None => "0".to_string(),
    }
}

/// The leaves of stdlib/kv.almd that work on one key.
enum Leaf {
    Get,
    Put,
    Delete,
    Begin,
    Commit,
}

/// One leaf of stdlib/kv.almd by its name, or none for a name that is not
/// one.
pub(crate) fn call(func: &str, a: &str, b: &str) -> Option<Result<String, String>> {
    let leaf = match func {
        "__scope" => {
            reset();
            return Some(Ok(String::new()));
        }
        "__get" => Leaf::Get,
        "__put" => Leaf::Put,
        "__delete" => Leaf::Delete,
        "__begin" => Leaf::Begin,
        "__commit" => Leaf::Commit,
        _ => return None,
    };
    let Some((l, at)) = operand(a) else { return Some(Err(ERR_OPERAND.to_string())) };
    let now = Instant::now();
    Some(STORES.with(|s| {
        let s = &mut *s.borrow_mut();
        let refused = |why: &str| Err(why.to_string());
        match leaf {
            Leaf::Get => Ok(read(s.live(&at, now))),
            Leaf::Begin => {
                if at.1.len() > l.max_key_bytes {
                    return refused(ERR_KEY);
                }
                let answer = read(s.live(&at, now));
                s.begun.insert(at);
                Ok(answer)
            }
            Leaf::Put => {
                if let Some(why) = s.refusal(&at, b, &l, now) {
                    return refused(why);
                }
                s.begun.remove(&at);
                s.store(at, b, &l, now);
                Ok(String::new())
            }
            Leaf::Delete => {
                s.begun.remove(&at);
                s.entries.remove(&at);
                Ok(String::new())
            }
            Leaf::Commit => {
                // `1` then the value, `0` to remove, empty to give the key
                // back unchanged.
                if b.is_empty() {
                    s.begun.remove(&at);
                    return Ok(String::new());
                }
                if !matches!(b.as_bytes()[0], b'0' | b'1') || (b.starts_with('0') && b.len() > 1) {
                    return refused(ERR_OPERAND);
                }
                if !s.begun.remove(&at) {
                    return refused(ERR_HOLD);
                }
                match b.strip_prefix('1') {
                    Some(value) => {
                        if let Some(why) = s.refusal(&at, value, &l, now) {
                            return refused(why);
                        }
                        s.store(at, value, &l, now);
                    }
                    None => {
                        s.entries.remove(&at);
                    }
                }
                Ok(String::new())
            }
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(limits: &str, key: &str) -> String {
        format!("{limits};3\ns//{key}")
    }

    const DEFAULT: &str = "65536,1024,1048576,67108864,0,30000";

    fn ok(func: &str, a: &str, b: &str) -> String {
        call(func, a, b).expect("a kv leaf").unwrap_or_else(|e| panic!("{func} {a:?}: {e}"))
    }

    fn err(func: &str, a: &str, b: &str) -> String {
        call(func, a, b).expect("a kv leaf").expect_err("refused")
    }

    #[test]
    fn the_leaves_read_write_and_update() {
        reset();
        let k = at(DEFAULT, "k");
        assert_eq!(ok("__get", &k, ""), "0");
        assert_eq!(ok("__put", &k, "v"), "");
        assert_eq!(ok("__get", &k, ""), "1v");
        assert_eq!(ok("__begin", &k, ""), "1v");
        assert_eq!(ok("__commit", &k, "10"), "");
        assert_eq!(ok("__get", &k, ""), "10");
        assert_eq!(ok("__begin", &k, ""), "10");
        assert_eq!(ok("__commit", &k, ""), "", "given back unchanged");
        assert_eq!(ok("__get", &k, ""), "10");
        assert_eq!(err("__commit", &k, "1x"), ERR_HOLD, "no update begun");
        assert_eq!(ok("__begin", &k, ""), "10");
        assert_eq!(ok("__commit", &k, "0"), "");
        assert_eq!(ok("__get", &k, ""), "0");
        assert_eq!(ok("__delete", &k, ""), "");
        assert_eq!(err("__commit", &k, "2"), ERR_OPERAND);
        assert_eq!(err("__get", "no separator", ""), ERR_OPERAND);
        assert_eq!(err("__put", "1,2;1\nsk", "v"), ERR_OPERAND);
        assert!(call("store", &k, "").is_none());
    }

    #[test]
    fn a_write_past_a_limit_is_refused_and_changes_nothing() {
        reset();
        // 2 keys, 4-byte keys, 8-byte values, 20 bytes in all.
        let l = "2,4,8,20,0,30000";
        assert_eq!(err("__put", &at(l, "12345"), "v"), ERR_KEY);
        assert_eq!(err("__put", &at(l, "k"), "123456789"), ERR_VALUE);
        assert_eq!(ok("__put", &at(l, "a"), "1"), "");
        assert_eq!(ok("__put", &at(l, "b"), "2"), "");
        assert_eq!(err("__put", &at(l, "c"), "3"), ERR_KEYS);
        assert_eq!(ok("__put", &at(l, "a"), "12345678"), "");
        assert_eq!(ok("__put", &at(l, "b"), "12345678"), "");
        assert_eq!(ok("__delete", &at(l, "b"), ""), "");
        assert_eq!(err("__put", &at(l, "long"), "12345678"), ERR_BYTES);
        assert_eq!(ok("__put", &at(l, "long"), "1234567"), "");
        assert_eq!(err("__begin", &at(l, "12345"), ""), ERR_KEY);
        assert_eq!(ok("__begin", &at(l, "a"), ""), "112345678");
        assert_eq!(err("__commit", &at(l, "a"), "1123456789"), ERR_VALUE);
        assert_eq!(ok("__get", &at(l, "a"), ""), "112345678");
    }

    #[test]
    fn an_entry_past_its_time_is_absent_and_gives_its_room_back() {
        reset();
        let (brief, kept) = ("1,8,8,64,40,30000", "1,8,8,64,0,30000");
        assert_eq!(ok("__put", &at(brief, "a"), "1"), "");
        assert_eq!(err("__put", &at(kept, "b"), "2"), ERR_KEYS);
        std::thread::sleep(Duration::from_millis(80));
        assert_eq!(ok("__get", &at(brief, "a"), ""), "0");
        assert_eq!(ok("__put", &at(kept, "b"), "2"), "");
        assert_eq!(ok("__get", &at(kept, "b"), ""), "12");
    }
}
