use super::render_native::NTy;

pub(crate) const PRINT_SHIMS: &str = "fn almide_v1_line(line: &[u8]) {\n    if std::io::Write::write_all(&mut std::io::stdout().lock(), line).is_err() { print!(\"{}\", String::from_utf8_lossy(line)) }\n}\nfn rt_println_fmt(args: std::fmt::Arguments<'_>) {\n    // One line under the stream's lock (ADR-0038): the pieces gather in a\n    // stack buffer that goes to the locked stream whenever it fills, and the\n    // line ends with its newline. No line allocates, whatever its length; a\n    // line shorter than the buffer is still one write.\n    almide_v1_fmt_line(&mut std::io::stdout().lock(), args, |a| print!(\"{}\\n\", a))\n}\nfn rt_eprintln_fmt(args: std::fmt::Arguments<'_>) {\n    almide_v1_fmt_line(&mut std::io::stderr().lock(), args, |a| eprint!(\"{}\\n\", a))\n}\nfn almide_v1_fmt_line<W: std::io::Write>(out: &mut W, args: std::fmt::Arguments<'_>, again: fn(std::fmt::Arguments<'_>)) {\n    struct Line<'w, W: std::io::Write> { buf: [u8; 256], n: usize, out: &'w mut W, failed: bool }\n    impl<W: std::io::Write> Line<'_, W> {\n        fn put(&mut self, b: &[u8]) { if !self.failed && self.out.write_all(b).is_err() { self.failed = true } }\n        fn drain(&mut self) { let n = std::mem::take(&mut self.n); let buf = self.buf; self.put(&buf[..n]) }\n    }\n    impl<W: std::io::Write> std::fmt::Write for Line<'_, W> {\n        fn write_str(&mut self, s: &str) -> std::fmt::Result {\n            if self.n + s.len() >= self.buf.len() { self.drain() }\n            if s.len() >= self.buf.len() { self.put(s.as_bytes()) } else {\n                self.buf[self.n..self.n + s.len()].copy_from_slice(s.as_bytes());\n                self.n += s.len();\n            }\n            Ok(())\n        }\n    }\n    let mut l = Line { buf: [0; 256], n: 0, out, failed: false };\n    let _ = std::fmt::Write::write_fmt(&mut l, args);\n    l.buf[l.n] = b'\\n';\n    l.n += 1;\n    l.drain();\n    // A failed write prints the line again through `print!` / `eprint!`,\n    // which fails the same way and panics with std's own message.\n    if l.failed { again(args) }\n}\nfn rt_print_str(s: &str) {\n    // The line as is: no formatter pass over one string.\n    if s.len() < 256 {\n        let mut buf = [0u8; 256];\n        buf[..s.len()].copy_from_slice(s.as_bytes());\n        buf[s.len()] = b'\\n';\n        almide_v1_line(&buf[..=s.len()])\n    } else {\n        let mut line = AlmideList::with_capacity(s.len() + 1);\n        line.extend_from_slice(s.as_bytes());\n        line.push(b'\\n');\n        almide_v1_line(&line)\n    }\n}";

const SHIMS: &[(&str, &[NTy], Option<NTy>, &str)] = &[
    ("int.to_string", &[NTy::I64],
            Some(NTy::Str),
            "fn rt_int_to_string(n: i64) -> AlmideString { AlmideString::from_i64(n) }"),
    ("print_str", &[NTy::Str],
            None,
            PRINT_SHIMS),
    ("eprintln", &[NTy::Str],
            None,
            "fn rt_eprintln(s: &str) { eprintln!(\"{}\", s); }"),
    ("__str_concat", &[NTy::Str, NTy::Str],
            Some(NTy::Str),
            "fn rt_str_concat(a: &str, b: &str) -> AlmideString { let mut s = AlmideString::with_capacity(a.len() + b.len()); s.push_str(a); s.push_str(b); s }"),
    ("string.eq", &[NTy::Str, NTy::Str],
            Some(NTy::I64),
            "fn rt_string_eq(a: &str, b: &str) -> i64 { (a == b) as i64 }"),
    ("string.to_upper", &[NTy::Str],
            Some(NTy::Str),
            "fn rt_string_to_upper(s: &str) -> AlmideString {\n    // ASCII maps byte by byte straight into the one block (the v0 runtime's fast path).\n    if s.is_ascii() { return AlmideString::from_ascii_uppercase(s); }\n    // C-412: a non-ASCII scalar whose mapping holds ASCII stays unchanged.\n    let mut out = String::with_capacity(s.len());\n    for c in s.chars() { let m = c.to_uppercase(); if !c.is_ascii() && m.clone().any(|x| x.is_ascii()) { out.push(c) } else { out.extend(m) } }\n    AlmideString::from(out)\n}"),
    ("string.to_lower", &[NTy::Str],
            Some(NTy::Str),
            "fn rt_string_to_lower(s: &str) -> AlmideString {\n    // ASCII maps byte by byte straight into the one block (the v0 runtime's fast path).\n    if s.is_ascii() { return AlmideString::from_ascii_lowercase(s); }\n    // C-412: walk str::to_lowercase (Final_Sigma context) in step with each scalar's span.\n    let full = s.to_lowercase();\n    let mut lowered = full.chars();\n    let mut out = String::with_capacity(full.len());\n    for c in s.chars() { let span: String = lowered.by_ref().take(c.to_lowercase().count()).collect(); if !c.is_ascii() && span.chars().any(|x| x.is_ascii()) { out.push(c) } else { out.push_str(&span) } }\n    AlmideString::from(out)\n}"),
    ("bool.to_string", &[NTy::I64],
            Some(NTy::Str),
            "fn rt_bool_to_string(b: i64) -> AlmideString { AlmideString::from(if b != 0 { \"true\" } else { \"false\" }) }"),
    ("int.pow", &[NTy::I64, NTy::I64],
            Some(NTy::I64),
            "fn rt_int_pow(base: i64, exp: i64) -> i64 {\n    if exp < 0 { almide_abort(\"negative exponent\"); }\n    let mut result: i64 = 1;\n    let mut b = base;\n    let mut e = exp as u64;\n    while e > 0 {\n        if e & 1 == 1 { result = result.wrapping_mul(b); }\n        e >>= 1;\n        if e > 0 { b = b.wrapping_mul(b); }\n    }\n    result\n}"),
    ("string.cmp",
            &[NTy::Str, NTy::Str],
            Some(NTy::I64),
            "fn rt_string_cmp(a: &str, b: &str) -> i64 {\n    match a.cmp(b) { std::cmp::Ordering::Less => -1, std::cmp::Ordering::Equal => 0, std::cmp::Ordering::Greater => 1 }\n}"),
    ("__chk_div", &[NTy::I64, NTy::I64],
            Some(NTy::I64),
            "#[inline(always)]\nfn rt_chk_div(a: i64, b: i64) -> i64 {\n    if b == 0 { almide_abort(\"division by zero\"); }\n    if a == i64::MIN && b == -1 { almide_abort(\"integer overflow\"); }\n    a / b\n}"),
    ("__chk_mod", &[NTy::I64, NTy::I64],
            Some(NTy::I64),
            "#[inline(always)]\nfn rt_chk_mod(a: i64, b: i64) -> i64 {\n    if b == 0 { almide_abort(\"division by zero\"); }\n    if a == i64::MIN && b == -1 { almide_abort(\"integer overflow\"); }\n    a % b\n}"),
    ("__chk_div_u", &[NTy::I64, NTy::I64],
            Some(NTy::I64),
            "#[inline(always)]\nfn rt_chk_div_u(a: i64, b: i64) -> i64 {\n    if b == 0 { almide_abort(\"division by zero\"); }\n    ((a as u64) / (b as u64)) as i64\n}"),
    ("__chk_mod_u", &[NTy::I64, NTy::I64],
            Some(NTy::I64),
            "#[inline(always)]\nfn rt_chk_mod_u(a: i64, b: i64) -> i64 {\n    if b == 0 { almide_abort(\"division by zero\"); }\n    ((a as u64) % (b as u64)) as i64\n}"),
];

const ERR_TEXT_SHIM: (&str, &[NTy], Option<NTy>, &str) =
    ("string.__err_text", &[NTy::Str], Some(NTy::Str), almide_base::ERR_TEXT_NATIVE_SHIM);

pub(crate) fn shim(name: &str) -> Option<(&'static [NTy], Option<NTy>, &'static str)> {
    SHIMS
        .iter()
        .chain(std::iter::once(&ERR_TEXT_SHIM))
        .find(|(n, ..)| *n == name)
        .map(|(_, p, r, src)| (*p, *r, *src))
}

pub(crate) fn shim_rust_name(name: &str) -> String {
    format!("rt_{}", name.trim_start_matches("__").replace('.', "_"))
}

pub(crate) const CUT_SHIM: &str = "struct __AlmdCut { wall: bool }
#[cold]
#[inline(never)]
fn __almd_cut_leave() -> ! {
    std::panic::resume_unwind(std::boxed::Box::new(__AlmdCut { wall: false }))
}
fn __almd_cut_landed<T>(ran: std::thread::Result<T>) -> Option<T> {
    match ran {
        Ok(v) => Some(v),
        Err(p) if p.is::<__AlmdCut>() => None,
        Err(p) => std::panic::resume_unwind(p),
    }
}";
pub(crate) const ON_LEAVE_SHIM: &str = "struct __AlmdOnLeave<F: FnMut()>(F);
impl<F: FnMut()> Drop for __AlmdOnLeave<F> {
    fn drop(&mut self) {
        (self.0)()
    }
}";

pub(crate) static REGION_ARENA_SHIM: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    almide_codegen::region_arena_prelude_source(almide_base::env::flag("ALMIDE_REGION_TRAP_STALE"))
});

pub(crate) const FUEL_LT0_SHIM: &str =
    "fn __almd_fuel_lt0() -> bool { __ALMD_FUEL.with(|f| f.get()) < 0 }";

pub(crate) const CHARGE_DYN_SHIM: &str = "fn __almd_charge_dyn(site: i64, len: i64, trace: bool) {
    __ALMD_FUEL.with(|f| f.set(f.get().wrapping_sub(1 + (len >> 4))));
    if trace {
        __ALMD_TRACE.with(|t| t.set(t.get().wrapping_mul(1000003).wrapping_add(site)));
    }
}";

pub(crate) static TIMEOUT_SHIM: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    TIMEOUT_SHIM_TEMPLATE
        .replace(
            "__ALMD_OMEGA_V__",
            &crate::charge_probe::omega_replay().to_string(),
        )
        .replace(
            "__ALMD_OMEGA_REC__",
            if crate::charge_probe::omega_record() {
                "true"
            } else {
                "false"
            },
        )
});

pub(crate) const TIMEOUT_SHIM_TEMPLATE: &str = "const __ALMD_OMEGA: i64 = __ALMD_OMEGA_V__;
pub(crate) const __ALMD_OMEGA_RECORD: bool = __ALMD_OMEGA_REC__;
pub(crate) static __ALMD_T0: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new(); // sanctioned: the emitted program's, never the compiler's
fn __almd_now_ns() -> i64 {
    __ALMD_T0.get_or_init(std::time::Instant::now).elapsed().as_nanos() as i64 // sanctioned: the emitted program's, never the compiler's
}
thread_local! {
    static __ALMD_T_DEADLINE: std::cell::Cell<i64> = const { std::cell::Cell::new(i64::MAX) };
    static __ALMD_T_HIT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static __ALMD_T_VERDICT: std::cell::Cell<i64> = const { std::cell::Cell::new(0) };
    static __ALMD_T_ORD: std::cell::Cell<i64> = const { std::cell::Cell::new(0) };
}
fn __almd_timeout_enter(d_ns: i64) -> i64 {
    let saved = __ALMD_T_DEADLINE.with(|d| d.get());
    let now = if __ALMD_OMEGA >= 0 { 0 } else { __almd_now_ns() };
    let dl = now.saturating_add(d_ns);
    if dl < saved {
        __almd_deadline_set(dl, almide_wait_race());
    }
    saved
}
fn __almd_timeout_exit(saved: i64) -> i64 {
    let hit = __ALMD_T_HIT.with(|h| h.get());
    __ALMD_T_VERDICT.with(|v| v.set(hit as i64));
    if __ALMD_OMEGA_RECORD && hit {
        eprintln!(\"__ALMD_OMEGA {}\", __ALMD_T_ORD.with(|o| o.get()));
    }
    __ALMD_T_HIT.with(|h| h.set(false));
    __almd_deadline_set(saved, almide_wait_race());
    0
}
fn __almd_deadline_set(dl: i64, race: Option<&'static AlmideRace>) {
    __ALMD_T_DEADLINE.with(|d| d.set(dl));
    let until = if __ALMD_OMEGA >= 0 { None } else {
        __ALMD_T0.get().and_then(|t| t.checked_add(std::time::Duration::from_nanos(dl.max(0) as u64))) // sanctioned: the emitted program's, never the compiler's
    };
    let wait = AlmideWait { until, deadline: dl, begin: __almd_wait_check, cut: __almd_wall_leave, adopt: __almd_deadline_adopt, race };
    almide_wait_set(if dl == i64::MAX { None } else { Some(wait) });
}
fn __almd_deadline_adopt(dl: i64) {
    __ALMD_T_DEADLINE.with(|d| d.set(dl));
    __ALMD_T_HIT.with(|h| h.set(false));
}
fn __almd_wait_check() {
    if __almd_wall_hit() {
        __almd_wall_leave();
    }
}
pub(crate) fn __almd_wait_after() {
    let dl = __ALMD_T_DEADLINE.with(|d| d.get());
    if __ALMD_OMEGA < 0 && dl != i64::MAX && (__almd_now_ns() >= dl || almide_wait_lost()) {
        __almd_wall_leave();
    }
}
#[cold]
#[inline(never)]
fn __almd_wall_leave() -> ! {
    __ALMD_T_HIT.with(|h| h.set(true));
    std::panic::resume_unwind(std::boxed::Box::new(__AlmdCut { wall: true }))
}
fn __almd_wall_landed<T>(saved: i64, ran: std::thread::Result<T>) -> Option<T> {
    let p = match ran {
        Ok(v) => return Some(v),
        Err(p) => p,
    };
    if !p.downcast_ref::<__AlmdCut>().is_some_and(|c| c.wall) {
        __almd_timeout_exit(saved);
        std::panic::resume_unwind(p);
    }
    let dl = __ALMD_T_DEADLINE.with(|d| d.get());
    __ALMD_T_HIT.with(|h| h.set(true));
    __almd_timeout_exit(saved);
    if __almd_outer_over(dl, saved) {
        __almd_wall_leave();
    }
    None
}
fn __almd_outer_over(dl: i64, saved: i64) -> bool {
    let passed = if __ALMD_OMEGA >= 0 { dl == saved } else { __almd_now_ns() >= saved };
    saved != i64::MAX && passed || almide_wait_lost()
}
fn __almd_wall_passed<T>(ran: std::thread::Result<T>, close: fn() -> i64) -> Option<T> {
    match ran {
        Err(p) if p.downcast_ref::<__AlmdCut>().is_some_and(|c| c.wall) => {
            close();
            std::panic::resume_unwind(p)
        }
        ran => __almd_cut_landed(ran),
    }
}
fn __almd_timeout_hit() -> i64 {
    __ALMD_T_VERDICT.with(|v| v.get())
}
fn __almd_wall_hit() -> bool {
    if __ALMD_T_DEADLINE.with(|d| d.get()) == i64::MAX {
        return false;
    }
    if __ALMD_T_HIT.with(|h| h.get()) {
        return true;
    }
    let ord = __ALMD_T_ORD.with(|o| { o.set(o.get() + 1); o.get() });
    if __ALMD_OMEGA >= 0 {
        if ord >= __ALMD_OMEGA {
            __ALMD_T_HIT.with(|h| h.set(true));
        }
        return __ALMD_T_HIT.with(|h| h.get());
    }
    if __almd_now_ns() >= __ALMD_T_DEADLINE.with(|d| d.get()) || almide_wait_lost() {
        __ALMD_T_HIT.with(|h| h.set(true));
    }
    __ALMD_T_HIT.with(|h| h.get())
}";

pub(crate) const RACE_SHIM: &str = "fn __almd_race_open(d_ns: i64) -> i64 {
    super::almide_race_open(__almd_now_ns().saturating_add(d_ns).min(i64::MAX - 1))
}
fn __almd_race_go(race: i64, arm: i64) -> i64 {
    if __ALMD_OMEGA >= 0 {
        return (arm == __ALMD_OMEGA) as i64;
    }
    let r = super::almide_race_at(race);
    let limit = r.deadline.load(std::sync::atomic::Ordering::Acquire).min(__ALMD_T_DEADLINE.with(|d| d.get())); // sanctioned: the emitted program's, never the compiler's
    (!almide_race_over(Some(r)) && __almd_now_ns() < limit) as i64
}
fn __almd_race_enter(race: i64) -> i64 {
    let saved = __ALMD_T_DEADLINE.with(|d| d.get());
    let r = super::almide_race_at(race);
    super::almide_race_hold(r);
    if __ALMD_OMEGA < 0 {
        __almd_deadline_set(saved.min(r.deadline.load(std::sync::atomic::Ordering::Acquire)), Some(r)); // sanctioned: the emitted program's, never the compiler's
    }
    saved
}
fn __almd_race_exit(saved: i64) -> i64 {
    __ALMD_T_VERDICT.with(|v| v.set(__ALMD_T_HIT.with(|h| h.replace(false)) as i64));
    __almd_deadline_set(saved, almide_wait_race().and_then(almide_race_outer));
    0
}
fn __almd_race_claim(race: i64, arm: i64, ok: i64) -> i64 {
    let won = ok == 1 && super::almide_race_claim(super::almide_race_at(race), arm);
    super::almide_race_release(won);
    won as i64
}
fn __almd_race_close(race: i64) -> i64 {
    let winner = super::almide_race_close(race);
    if __ALMD_OMEGA_RECORD {
        eprintln!(\"__ALMD_OMEGA {}\", if winner < 0 { i64::MAX } else { winner });
    }
    if __ALMD_OMEGA < 0 {
        __almd_wait_check();
    }
    winner
}
pub(super) fn __almd_race_region<T>(body: impl FnOnce() -> T) -> Option<T> {
    let saved = __ALMD_T_DEADLINE.with(|d| d.get());
    let p = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(body)) {
        Ok(v) => return Some(v),
        Err(p) => p,
    };
    if !p.downcast_ref::<__AlmdCut>().is_some_and(|c| c.wall) {
        super::almide_race_abandon();
        __almd_race_exit(saved);
        std::panic::resume_unwind(p);
    }
    super::almide_race_release(false);
    let dl = __ALMD_T_DEADLINE.with(|d| d.get());
    __ALMD_T_HIT.with(|h| h.set(true));
    __almd_race_exit(saved);
    if __ALMD_OMEGA >= 0 && __almd_outer_over(dl, saved) {
        __almd_wall_leave();
    }
    None
}";

pub(crate) const COUNTER_SHIM: &str = "thread_local! {
    static __ALMD_FUEL: std::cell::Cell<i64> = const { std::cell::Cell::new(i64::MAX) };
    static __ALMD_FUEL_ENTRY: std::cell::Cell<i64> = const { std::cell::Cell::new(-1) };
    static __ALMD_B_VERDICT: std::cell::Cell<i64> = const { std::cell::Cell::new(0) };
    static __ALMD_B_SPEND: std::cell::Cell<i64> = const { std::cell::Cell::new(0) };
    static __ALMD_B_SAVED: std::cell::Cell<i64> = const { std::cell::Cell::new(0) };
    static __ALMD_TRACE: std::cell::Cell<i64> = const { std::cell::Cell::new(0) };
}";

pub(crate) const CHARGE_SHIM: &str = "fn __almd_charge(site: i64, cost: i64, trace: bool) {
    __ALMD_FUEL.with(|f| f.set(f.get().wrapping_sub(cost)));
    if trace {
        __ALMD_TRACE.with(|t| t.set(t.get().wrapping_mul(1000003).wrapping_add(site)));
    }
}
struct __AlmdProbeGuard;
impl Drop for __AlmdProbeGuard {
    fn drop(&mut self) {
        let line = format!(\"__ALMD_PROBE {} {}\\n\",
            (i64::MAX.wrapping_sub(__ALMD_FUEL.with(|f| f.get()))) as u64,
            __ALMD_TRACE.with(|t| t.get()) as u64);
        match std::env::var_os(\"ALMIDE_PROBE_OUT\") {
            Some(path) => { let _ = std::fs::write(path, line); }
            None => eprint!(\"{line}\"),
        }
    }
}";

pub(crate) static BUDGET_SHIM: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    BUDGET_SHIM_TEMPLATE.replace(
        "__ALMD_CM1_NS__",
        &crate::charge_probe::CM1_NS_PER_CHARGE.to_string(),
    )
});

pub(crate) const BUDGET_SHIM_TEMPLATE: &str = "fn __almd_budget_enter(budget_ns: i64) -> i64 {
    let units = (budget_ns / __ALMD_CM1_NS__).max(0);
    __ALMD_FUEL_ENTRY.with(|e| e.set(units));
    let saved = __ALMD_FUEL.with(|f| f.get());
    __ALMD_B_SAVED.with(|s| s.set(saved));
    if units < saved {
        __ALMD_FUEL.with(|f| f.set(units));
    }
    saved
}
fn __almd_budget_exhausted() -> i64 {
    if __ALMD_FUEL_ENTRY.with(|e| e.get()) >= 0 {
        __ALMD_B_VERDICT.with(|v| v.set(i64::from(__ALMD_FUEL.with(|f| f.get()) < 0)));
        let consumed = __ALMD_FUEL_ENTRY.with(|e| e.get()) - __ALMD_FUEL.with(|f| f.get());
        __ALMD_B_SPEND.with(|s| s.set(consumed));
        __ALMD_FUEL.with(|f| f.set(__ALMD_B_SAVED.with(|s| s.get()) - consumed));
        __ALMD_FUEL_ENTRY.with(|e| e.set(-1));
    }
    __ALMD_B_VERDICT.with(|v| v.get())
}
fn __almd_budget_exit(saved: i64) -> i64 {
    __ALMD_B_VERDICT.with(|v| v.set(i64::from(__ALMD_FUEL.with(|f| f.get()) < 0)));
    let consumed = __ALMD_FUEL_ENTRY.with(|e| e.get()) - __ALMD_FUEL.with(|f| f.get());
    __ALMD_B_SPEND.with(|s| s.set(consumed));
    __ALMD_FUEL.with(|f| f.set(saved - consumed));
    __ALMD_FUEL_ENTRY.with(|e| e.set(-1));
    0
}
fn __almd_budget_spend() -> i64 {
    __ALMD_B_SPEND.with(|s| s.get())
}";
