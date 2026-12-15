include!("../../../crates/almide-rt-core/src/kv_core.rs");

static ALMIDE_KV: AlmideKvTables = AlmideKvTables::new();

thread_local! {
    static ALMIDE_KV_TEST: std::cell::RefCell<(u64, std::rc::Rc<AlmideKvTables>)> =
        std::cell::RefCell::new((0, std::rc::Rc::new(AlmideKvTables::new())));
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

pub fn almide_rt_kv___commit(at: &str, value: &str) -> Result<AlmideString, AlmideString> {
    ALMIDE_KV_HELD.with(|h| h.borrow_mut().retain(|held| held != at));
    almide_kv_call(AlmideKvOp::Commit, at, value)
}

pub fn almide_rt_kv___scope(_unused: &str, _unused2: &str) -> Result<AlmideString, AlmideString> {
    let scope = almide_test_scope();
    if scope != 0 {
        ALMIDE_KV_TEST.with(|t| *t.borrow_mut() = (scope, std::rc::Rc::new(AlmideKvTables::new())));
    }
    let __almide_v: Result<String, AlmideString> = Ok(String::new());
    __almide_v.into_almide()
}
