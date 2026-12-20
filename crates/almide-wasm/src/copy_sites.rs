use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};

use almide_base::span::Span;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Reason {
    WriteShared,
    WriteSharedOncePerLoop,
    WriteSharedHoisted,
    MutArgShared,
    MutArgReachable,
    FieldPathShared,
    BlockCopy,
    ThawShared,
    Concat,
    Slice,
}

impl Reason {
    fn only_if_shared(self) -> bool {
        matches!(
            self,
            Reason::WriteShared | Reason::WriteSharedOncePerLoop | Reason::WriteSharedHoisted | Reason::MutArgShared | Reason::FieldPathShared
                | Reason::ThawShared
        )
    }

    fn text(self) -> &'static str {
        match self {
            Reason::WriteShared => "a write copies the whole block first if it is shared",
            Reason::WriteSharedOncePerLoop => "a write copies the whole block if it is shared, checked once each time the loop is entered",
            Reason::WriteSharedHoisted => "copied once here if shared, so the writes after it do not copy",
            Reason::MutArgShared => "a `mut` argument is copied before the call if it is shared",
            Reason::MutArgReachable => "a `mut` argument is always copied before the call: the callee can also reach it through a global",
            Reason::FieldPathShared => "a write through a field copies each shared record or buffer on the path",
            Reason::BlockCopy => "copies a whole block into a new one",
            Reason::ThawShared => "takes the block when nothing else holds it, copies it when it is shared",
            Reason::Concat => "builds a new block from both sides",
            Reason::Slice => "copies the range into a new block",
        }
    }
}

/// One listed site.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CopySite {
    /// The module the site is in (`""` for the entry file).
    pub module: String,
    pub line: u32,
    pub col: u32,
    /// The function being emitted (`main` for top-level initialisers).
    pub func: String,
    pub why: &'static str,
    /// The copy happens only when the block is shared.
    pub only_if_shared: bool,
}

#[derive(Clone, Debug)]
struct Raw {
    space: u32,
    line: u32,
    col: u32,
    func: String,
    reason: Reason,
}

thread_local! {
    static ON: Cell<bool> = const { Cell::new(false) };
    static SPANS: RefCell<Vec<Option<(u32, u32)>>> = const { RefCell::new(Vec::new()) };
    static FUNC: RefCell<Option<(String, Vec<Raw>)>> = const { RefCell::new(None) };
    static PASS: Cell<usize> = const { Cell::new(0) };
    static PASSES: RefCell<BTreeMap<usize, Vec<Raw>>> = const { RefCell::new(BTreeMap::new()) };
    static SHIPPED: RefCell<Option<Vec<Raw>>> = const { RefCell::new(None) };
    static UNITS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static AS: Cell<Option<Reason>> = const { Cell::new(None) };
    static FILES: RefCell<BTreeMap<String, String>> = const { RefCell::new(BTreeMap::new()) };
    static CALLS: RefCell<Vec<Vec<(usize, usize)>>> = const { RefCell::new(Vec::new()) };
}

pub(crate) fn note_unit_file(module: &str, path: &str) {
    if on() {
        FILES.with(|f| f.borrow_mut().insert(module.to_string(), path.to_string()));
    }
}

/// The source path the route noted for `module`; `None` for the entry file
/// and for a bundled stdlib module.
pub fn file_of(module: &str) -> Option<String> {
    FILES.with(|f| f.borrow().get(module).cloned())
}

pub(crate) fn as_reason<T>(reason: Reason, f: impl FnOnce() -> T) -> T {
    let prev = AS.with(|a| a.replace(Some(reason)));
    let out = f();
    AS.with(|a| a.set(prev));
    out
}

/// Whether this thread's emission lists its copy sites.
pub fn on() -> bool {
    ON.with(Cell::get)
}

/// List copy sites for a scope; the previous state comes back on drop.
#[must_use = "the guard restores the previous state when dropped; binding it to `_` restores immediately"]
pub struct ExplainCopiesGuard(bool);

impl ExplainCopiesGuard {
    pub fn set() -> Self {
        let prev = on();
        ON.with(|c| c.set(true));
        SPANS.with(|s| s.borrow_mut().clear());
        FUNC.with(|f| f.borrow_mut().take());
        PASSES.with(|p| p.borrow_mut().clear());
        SHIPPED.with(|s| s.borrow_mut().take());
        UNITS.with(|u| u.borrow_mut().clear());
        FILES.with(|f| f.borrow_mut().clear());
        Self(prev)
    }
}

impl Drop for ExplainCopiesGuard {
    fn drop(&mut self) {
        ON.with(|c| c.set(self.0));
    }
}

pub(crate) fn enter(span: Option<Span>) {
    if on() {
        SPANS.with(|s| s.borrow_mut().push(span.filter(|s| s.line > 0).map(|s| (s.line as u32, s.col as u32))));
    }
}

pub(crate) fn leave() {
    if on() {
        SPANS.with(|s| {
            s.borrow_mut().pop();
        });
    }
}

pub(crate) fn framed<T>(name: &str, ok: impl FnOnce(&T) -> bool, lower: impl FnOnce() -> T) -> T {
    if !on() {
        return lower();
    }
    let prev = FUNC.with(|f| f.replace(Some((name.to_string(), Vec::new()))));
    let spans = SPANS.with(|s| std::mem::take(&mut *s.borrow_mut()));
    let calls = CALLS.with(|c| std::mem::take(&mut *c.borrow_mut()));
    let out = lower();
    SPANS.with(|s| *s.borrow_mut() = spans);
    CALLS.with(|c| *c.borrow_mut() = calls);
    let done = FUNC.with(|f| f.replace(prev));
    if let Some((_, sites)) = done {
        if ok(&out) {
            let pass = PASS.with(Cell::get);
            PASSES.with(|p| p.borrow_mut().entry(pass).or_default().extend(sites));
        }
    }
    out
}

pub(crate) fn note(space: u32, reason: Reason) {
    if on() {
        push(space, AS.with(Cell::get).unwrap_or(reason));
    }
}

fn push(space: u32, reason: Reason) {
    let at = SPANS.with(|s| s.borrow().iter().rev().find_map(|x| *x));
    let Some((line, col)) = at else { return };
    FUNC.with(|f| {
        if let Some((func, sites)) = f.borrow_mut().as_mut() {
            sites.push(Raw { space, line, col, func: func.clone(), reason });
        }
    });
}

pub(crate) fn open_call() {
    if on() {
        CALLS.with(|c| c.borrow_mut().push(Vec::new()));
    }
}

/// Leave the code at `from..to` out of the enclosing call's reading: a copy
/// there is listed by the arm that emitted it, with its own reason.
pub(crate) fn unlisted(from: usize, to: usize) {
    if on() {
        CALLS.with(|c| {
            if let Some(outer) = c.borrow_mut().last_mut() {
                outer.push((from, to));
            }
        });
    }
}

impl crate::emitter::Emitter<'_> {
    pub(crate) fn close_copy_call(&mut self, from: usize, ty: Option<crate::SliceTy>) {
        if !on() {
            return;
        }
        let to = self.f.byte_len();
        let inner = CALLS.with(|c| {
            let mut c = c.borrow_mut();
            let inner = c.pop().unwrap_or_default();
            if let Some(outer) = c.last_mut() {
                outer.push((from, to));
            }
            inner
        });
        let bytes = match ty {
            Some(crate::SliceTy::Scalar(crate::Scalar::Bytes)) => true,
            Some(crate::SliceTy::List(_)) => false,
            _ => return,
        };
        if let Some(reason) = self.copy_between(from, to, &inner, bytes) {
            push(self.var_space, reason);
        }
    }

    fn copy_between(&self, from: usize, to: usize, inner: &[(usize, usize)], bytes: bool) -> Option<Reason> {
        let raw = self.f.clone().into_raw_body();
        let mut ops = wasmparser::FunctionBody::new(wasmparser::BinaryReader::new(&raw, 0)).get_operators_reader().ok()?;
        let helpers = self.work.helpers.borrow();
        let base = self.work.helper_base.get();
        let (mut edit, mut concat, mut alloc, mut moved) = (false, false, false, false);
        while !ops.eof() {
            let at = ops.original_position() as usize;
            let op = ops.read().ok()?;
            if at < from || inner.iter().any(|&(a, b)| (a..b).contains(&at)) {
                continue;
            }
            if at >= to {
                break;
            }
            match op {
                wasmparser::Operator::Call { function_index: crate::F_CONCAT } => concat = true,
                wasmparser::Operator::Call { function_index: crate::F_BLOCK_COPY } => edit = true,
                wasmparser::Operator::Call { function_index: crate::F_ALLOC } => alloc = true,
                wasmparser::Operator::Call { function_index } => {
                    let h = function_index.checked_sub(base).and_then(|i| helpers.get(i as usize));
                    edit |= matches!(h, Some(crate::work::Helper::CopyElems { .. } | crate::work::Helper::CopyEntries { .. }));
                }
                wasmparser::Operator::MemoryCopy { .. } => moved = bytes,
                _ => {}
            }
        }
        if concat {
            Some(Reason::Concat)
        } else if edit {
            Some(Reason::BlockCopy)
        } else {
            (alloc && moved).then_some(Reason::Slice)
        }
    }
}

pub(crate) fn begin_pass(pass: usize) {
    if on() {
        PASS.with(|p| p.set(pass));
        PASSES.with(|p| {
            p.borrow_mut().remove(&pass);
        });
    }
}

pub(crate) fn shipped(pass: usize) {
    if on() {
        let sites = PASSES.with(|p| p.borrow_mut().remove(&pass)).unwrap_or_default();
        SHIPPED.with(|s| *s.borrow_mut() = Some(sites));
    }
}

pub(crate) fn publish(ir: &almide_ir::IrProgram) {
    if on() {
        let mut units = vec![String::new()];
        units.extend(ir.modules.iter().map(|m| m.name.as_str().to_string()));
        UNITS.with(|u| *u.borrow_mut() = units);
    }
}

/// The sites of the last emission shipped under the guard, once each, in
/// module, line and column order.
pub fn take() -> Vec<CopySite> {
    let raw = SHIPPED.with(|s| s.borrow_mut().take()).unwrap_or_default();
    let units = UNITS.with(|u| u.borrow().clone());
    let set: BTreeSet<CopySite> = raw
        .into_iter()
        .map(|r| CopySite {
            module: units.get(r.space as usize).cloned().unwrap_or_default(),
            line: r.line,
            col: r.col,
            func: r.func,
            why: r.reason.text(),
            only_if_shared: r.reason.only_if_shared(),
        })
        .collect();
    set.into_iter().collect()
}
