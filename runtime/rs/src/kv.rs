// kv — the key-value store's native intrinsics (ADR-0020 §4, ADR-0040, #2699).
//
// ONE table for the whole process: every worker thread of `http.serve` reads
// and writes the same stores, which is what lets a counter kept in `kv` count
// across requests. The table, its limits and its update protocol are the
// shared core's (crates/almide-rt-core/src/kv_core.rs), which the embedded
// wasm host links too. Every intrinsic hands its two text operands to the
// core's one entry (`AlmideKvTables::call`), as that host's ops do, so both
// answer by the same code from the same bytes.
//
// A `test` block has a table of its own (ADR-0020 §4.4). `almide test` marks
// the thread a block runs on (`almide_test_scope`), and a marked thread keeps
// its own table, replaced when the mark changes: every block starts with
// every store empty, and blocks that libtest runs at once never see each
// other's writes.
//
// NOTE: no top-level `use` — every runtime module is spliced flat into the
// generated crate.
include!("../../../crates/almide-rt-core/src/kv_core.rs");

static ALMIDE_KV: AlmideKvTables = AlmideKvTables::new();

thread_local! {
    static ALMIDE_KV_TEST: std::cell::RefCell<(u64, std::rc::Rc<AlmideKvTables>)> =
        std::cell::RefCell::new((0, std::rc::Rc::new(AlmideKvTables::new())));
    // The operands of the keys this thread took with `begin` and has not
    // committed yet.
    static ALMIDE_KV_HELD: std::cell::RefCell<std::vec::Vec<String>> =
        const { std::cell::RefCell::new(std::vec::Vec::new()) };
}

fn almide_kv<R>(f: impl FnOnce(&AlmideKvTables) -> R) -> R {
    let scope = almide_test_scope();
    if scope == 0 {
        return f(&ALMIDE_KV);
    }
    let table = ALMIDE_KV_TEST.with(|t| {
        let mut t = t.borrow_mut();
        if t.0 != scope {
            *t = (scope, std::rc::Rc::new(AlmideKvTables::new()));
        }
        std::rc::Rc::clone(&t.1)
    });
    f(&table)
}

fn almide_kv_call(op: AlmideKvOp, a: &str, b: &str) -> Result<AlmideString, AlmideString> {
    let __almide_v: Result<String, AlmideString> = almide_kv(|t| t.call(op, a, b)).map_err(Into::into);
    __almide_v.into_almide()
}

// #4203: a handler that aborts between an update's `begin` and its commit
// gives the key back at once, so the next writer of that key does not wait
// out the hold of a worker that has moved on. The hook is registered once per
// process, the first time any thread begins an update; the serve loop then
// calls it around each handler on the handler's own thread (0 before, 1 after
// it returned, 2 after it aborted).
static ALMIDE_KV_HOOK: std::sync::Once = std::sync::Once::new();

fn almide_kv_request(stage: u8) {
    let held = ALMIDE_KV_HELD.with(|h| std::mem::take(&mut *h.borrow_mut()));
    if stage == 2 {
        for at in held {
            if let Some((_, id, key)) = almide_kv_operand(&at) {
                almide_kv(|t| t.abandon(id, key));
            }
        }
    }
}

pub fn almide_rt_kv___get(at: &str, _unused: &str) -> Result<AlmideString, AlmideString> {
    almide_kv_call(AlmideKvOp::Get, at, "")
}

pub fn almide_rt_kv___put(at: &str, value: &str) -> Result<AlmideString, AlmideString> {
    almide_kv_call(AlmideKvOp::Put, at, value)
}

pub fn almide_rt_kv___delete(at: &str, _unused: &str) -> Result<AlmideString, AlmideString> {
    almide_kv_call(AlmideKvOp::Delete, at, "")
}

// An update's first half: the key is this thread's until its `__commit`.
pub fn almide_rt_kv___begin(at: &str, _unused: &str) -> Result<AlmideString, AlmideString> {
    ALMIDE_KV_HOOK.call_once(|| almide_request_hook(almide_kv_request));
    let taken = almide_kv_call(AlmideKvOp::Begin, at, "");
    if taken.is_ok() {
        ALMIDE_KV_HELD.with(|h| {
            let mut h = h.borrow_mut();
            if !h.iter().any(|held| held == at) {
                h.push(at.to_string());
            }
        });
    }
    taken
}

// An update's second half; whatever it answers, the key is no longer this
// thread's.
pub fn almide_rt_kv___commit(at: &str, value: &str) -> Result<AlmideString, AlmideString> {
    ALMIDE_KV_HELD.with(|h| h.borrow_mut().retain(|held| held != at));
    almide_kv_call(AlmideKvOp::Commit, at, value)
}

// `kv.__almd_test_enter`'s leaf: the running `test` block's stores, emptied.
// Outside a block there is no table of its own to empty, and the process's
// stores are never cleared by a program.
pub fn almide_rt_kv___scope(_unused: &str, _unused2: &str) -> Result<AlmideString, AlmideString> {
    let scope = almide_test_scope();
    if scope != 0 {
        ALMIDE_KV_TEST.with(|t| *t.borrow_mut() = (scope, std::rc::Rc::new(AlmideKvTables::new())));
    }
    let __almide_v: Result<String, AlmideString> = Ok(String::new());
    __almide_v.into_almide()
}
