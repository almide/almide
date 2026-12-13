pub(crate) struct Round<'a> {
    /// The signatures known when the round began. A callee's slot mode is
    /// read from here; the round's own results land in the live table the
    /// driver owns.
    pub snapshot: &'a HashMap<String, Vec<ParamBorrow>>,
    /// Every fn this pass WILL analyse (bare name for program fns,
    /// `mod::name` for module fns). A call to one of these whose signature
    /// is not in the snapshot yet is a forward or MUTUALLY RECURSIVE
    /// reference inside the same round — treated optimistically like a
    /// self-call (#2040): the first round seeds it as borrowed, and a callee
    /// that turns out to consume the slot promotes the caller to Own in the
    /// next round. Seeding it Own on the first miss locked every
    /// `parse_rule ↔ parse_seq ↔ …` group to by-value + clone per call.
    pub pending: &'a HashSet<String>,
    /// Names of user-declared RECORD types (`type Tok = { … }`). A param of
    /// such a type is `Ty::Named("Tok")` (not a structural `Ty::Record`), so
    /// without this set `is_borrow_eligible` / `intrinsic_borrow_mode` treat
    /// it as Own and every reader deep-clones the whole record. Records get
    /// borrow inference like structural records. #647
    pub records: &'a HashSet<String>,
    /// Names of user-declared VARIANT types. A variant param is
    /// borrow-eligible too; its `match` subject position reads it by
    /// reference when every binder the arms introduce is itself only read
    /// ([`scrutinee_binders_borrow_only`]) — the match then lowers as the
    /// borrowed-subject match the clone pass already emits for a live
    /// subject, and every caller keeps its value without a clone.
    pub variants: &'a HashSet<String>,
}

pub(crate) struct Scope<'a> {
    pub round: &'a Round<'a>,
    pub module: Option<&'a str>,
    pub current_fn: &'a str,
}

enum Callee<'a> {
    Known(&'a [ParamBorrow]),
    Pending,
    Unknown,
}

impl Scope<'_> {
    fn resolve(&self, callee: &str) -> Callee<'_> {
        let scoped = self.module.map(|m| format!("{}::{}", m, callee));
        for key in scoped.iter().map(String::as_str).chain(std::iter::once(callee)) {
            if let Some(b) = self.round.snapshot.get(key) {
                return Callee::Known(b);
            }
            if self.round.pending.contains(key) {
                return Callee::Pending;
            }
        }
        Callee::Unknown
    }

    fn is_borrow_eligible(&self, ty: &Ty) -> bool {
        is_borrow_eligible(ty, self.round.records) || is_named_in(ty, self.round.variants)
    }

    fn known_slot(&self, borrows: &[ParamBorrow], index: usize, arg: &IrExpr) -> SlotMode {
        let mode = slot_of(borrows.get(index), SlotMode::Consume);
        if mode != SlotMode::Consume && (self.is_borrow_eligible(&arg.ty) || matches!(arg.ty, Ty::Fn { .. })) { mode } else { SlotMode::Consume }
    }
}

fn slot_of(entry: Option<&ParamBorrow>, absent: SlotMode) -> SlotMode {
    match entry {
        None => absent,
        Some(ParamBorrow::Own) => SlotMode::Consume,
        Some(ParamBorrow::RefMut) => SlotMode::Mut,
        Some(ParamBorrow::Ref | ParamBorrow::RefSlice | ParamBorrow::RefStr) => SlotMode::Borrow,
    }
}

impl SlotOracle for Scope<'_> {
    fn call_slot(&self, target: &CallTarget, index: usize, arg: &IrExpr) -> SlotMode {
        let name = match target {
            CallTarget::Named { name } if name.as_str() == self.current_fn => {
                return match self.resolve(name.as_str()) {
                    Callee::Known(borrows) => self.known_slot(borrows, index, arg),
                    Callee::Pending | Callee::Unknown => SlotMode::Borrow,
                };
            }
            CallTarget::Named { name } => name.to_string(),
            CallTarget::Module { module, func, .. } => format!("{}::{}", module, func),
            CallTarget::Method { .. } | CallTarget::Computed { .. } => return SlotMode::Consume,
        };
        match self.resolve(&name) {
            Callee::Known(borrows) => self.known_slot(borrows, index, arg),
            Callee::Pending => SlotMode::Borrow,
            Callee::Unknown => SlotMode::Consume,
        }
    }

    fn runtime_slot(&self, symbol: Sym, index: usize, _arg: &IrExpr) -> SlotMode {
        match self.round.snapshot.get(symbol.as_str()) {
            Some(borrows) => slot_of(borrows.get(index), SlotMode::Borrow),
            None => SlotMode::Consume,
        }
    }
}

fn consumes(u: &Use) -> bool {
    if u.depth > 0 {
        return true;
    }
    match u.site {
        Site::Result | Site::Scrutinee | Site::Concat | Site::Construct(_) | Site::Receiver
        | Site::Callback | Site::FoldInit | Site::Arg(SlotMode::Consume)
        | Site::Iterable { consumed: true } => true,
        Site::Member => matches!(
            u.chain,
            Some(Chain { top: Site::Construct(Ctor::Record), len: 1, heap: true })
        ),
        Site::Arg(SlotMode::Borrow | SlotMode::Mut) | Site::Callee
        | Site::Iterable { consumed: false } | Site::Borrow { .. } | Site::Clone
        | Site::TupleIndex | Site::Index | Site::MapKeyed | Site::Deref | Site::Operand | Site::Compare
        | Site::StrView | Site::Assigned | Site::Reassign | Site::InPlace => false,
    }
}

fn infer_function_borrows(func: &IrFunction, scope: &Scope) -> Vec<ParamBorrow> {
    let has_inline_template = func.attrs.iter().any(|a|
        matches!(a.name.as_str(), "inline_rust" | "wasm_intrinsic"));
    if has_inline_template {
        return func.params.iter().map(|_| ParamBorrow::Own).collect();
    }
    if let Some((kind, _)) = native_extern(func) {
        return func.params.iter().map(|p| match kind {
            NativeExtern::Rust => extern_rust_borrow_mode(p, scope.round.records),
            NativeExtern::C => extern_c_borrow_mode(p),
        }).collect();
    }
    let has_intrinsic = func.attrs.iter().any(|a| a.name.as_str() == "intrinsic");
    if has_intrinsic {
        return func.params.iter().map(|p| intrinsic_borrow_mode(&p.ty, scope.round.records)).collect();
    }
    let (_, uses) = scoped_uses(func, scope);
    func.params.iter().enumerate().map(|(slot, param)| param_borrow(slot, param, &uses, scope, &func.body)).collect()
}

fn scrutinee_only_compares(body: &IrExpr, var: VarId) -> bool {
    use almide_ir::visit::{IrVisitor, walk_expr, walk_stmt};
    use crate::use_kind::pattern_binds_nothing as binds_nothing;
    struct Scan { var: VarId, ok: bool }
    impl IrVisitor for Scan {
        fn visit_expr(&mut self, e: &IrExpr) {
            if let IrExprKind::Match { subject, arms } = &e.kind
                && matches!(subject.kind, IrExprKind::Var { id } if id == self.var)
                && !arms.iter().all(|a| binds_nothing(&a.pattern))
            {
                self.ok = false;
            }
            walk_expr(self, e);
        }
        fn visit_stmt(&mut self, s: &IrStmt) { walk_stmt(self, s); }
    }
    let mut scan = Scan { var, ok: true };
    scan.visit_expr(body);
    scan.ok
}

pub(crate) fn is_named_in(ty: &Ty, names: &HashSet<String>) -> bool {
    matches!(ty, Ty::Named(n, _) if names.contains(n.as_str()))
}

pub(crate) fn scrutinee_binders_borrow_only(body: &IrExpr, var: VarId, uses: &UseSites, captures: &HashSet<VarId>) -> bool {
    let cloned_anyway = |u: &Use| part_clone_site(u)
        && uses.of(u.var).any(|w| !std::ptr::eq(w, u) && after(u, w) && uses.keeps_live(u, w));
    subject_binders(body, var, uses, captures, &cloned_anyway).is_some()
}

fn subject_binders(body: &IrExpr, var: VarId, uses: &UseSites, captures: &HashSet<VarId>, clonable: &dyn Fn(&Use) -> bool) -> Option<HashSet<VarId>> {
    use almide_ir::visit::{IrVisitor, walk_expr, walk_stmt};
    use std::collections::HashMap;
    struct Scan<'c> { matches: HashMap<VarId, Vec<(VarId, Ty)>>, captures: &'c HashSet<VarId>, captured: HashSet<VarId> }
    fn binders(p: &IrPattern, out: &mut Vec<(VarId, Ty)>) {
        match p {
            IrPattern::Wildcard | IrPattern::Literal { .. } | IrPattern::None => {}
            IrPattern::Bind { var, ty } => out.push((*var, ty.clone())),
            IrPattern::As { var, ty, inner } => { out.push((*var, ty.clone())); binders(inner, out); }
            IrPattern::Some { inner } | IrPattern::Ok { inner } | IrPattern::Err { inner } => binders(inner, out),
            IrPattern::Constructor { args, .. } => args.iter().for_each(|a| binders(a, out)),
            IrPattern::Tuple { elements } => elements.iter().for_each(|e| binders(e, out)),
            IrPattern::List { elements, rest } => {
                elements.iter().for_each(|e| binders(e, out));
                if let Some(r) = rest { binders(r, out); }
            }
            IrPattern::RecordPattern { fields, .. } => {
                for f in fields { if let Some(p) = &f.pattern { binders(p, out); } }
            }
        }
    }
    impl IrVisitor for Scan<'_> {
        fn visit_expr(&mut self, e: &IrExpr) {
            if let IrExprKind::Match { subject, arms } = &e.kind
                && let Some(id) = subject_root(subject)
            {
                let entry = self.matches.entry(id).or_default();
                for arm in arms { binders(&arm.pattern, entry); }
            }
            walk_expr(self, e);
        }
        fn visit_stmt(&mut self, s: &IrStmt) {
            if let IrStmtKind::Bind { var, value, .. } = &s.kind
                && self.captures.contains(var)
                && let Some(root) = subject_root(value)
            {
                self.captured.insert(root);
            }
            walk_stmt(self, s);
        }
    }
    let mut scan = Scan { matches: HashMap::new(), captures, captured: HashSet::new() };
    scan.visit_expr(body);
    if !scan.matches.contains_key(&var) {
        return None;
    }
    let consumed = |u: &Use| consumes(u)
        || matches!(u.chain, Some(c) if c.heap && c.top != Site::Scrutinee && consumes(&Use { site: c.top, chain: None, ..*u }));
    let nested_subject = |u: &Use| u.site == Site::Scrutinee
        || matches!((u.site, u.chain), (Site::Deref, Some(c)) if c.top == Site::Scrutinee && c.len == 1);
    let mut todo = vec![var];
    let mut seen: std::collections::HashSet<VarId> = std::collections::HashSet::new();
    let mut parts = HashSet::new();
    while let Some(root) = todo.pop() {
        if !seen.insert(root) { continue; }
        let Some(bound) = scan.matches.get(&root) else { continue };
        for (b, ty) in bound {
            parts.insert(*b);
            if almide_ir::top_let_storage::clone_free(ty) { continue; }
            for u in uses.of(*b) {
                if nested_subject(u) {
                    if !scan.matches.contains_key(b) { return None; }
                    todo.push(*b);
                } else if (consumed(u) && !u.in_guard && !clonable(u)) || scan.captured.contains(b) {
                    return None;
                }
            }
        }
    }
    Some(parts)
}

fn part_clone_site(u: &Use) -> bool {
    let top = match u.chain { Some(c) if c.heap => c.top, _ => u.site };
    let site_ok = match top {
        Site::Construct(c) => !matches!(c, Ctor::Interp | Ctor::Fan),
        Site::Arg(SlotMode::Consume) | Site::Result | Site::Concat => true,
        _ => false,
    };
    site_ok && u.depth == 0 && !u.in_loop && !u.in_chain
}

fn recursion_rereads_a_part(body: &IrExpr, slot: usize, var: VarId, uses: &UseSites, scope: &Scope) -> bool {
    use almide_ir::visit::{IrVisitor, walk_expr, walk_stmt};
    let Some(parts) = subject_binders(body, var, uses, &HashSet::new(), &part_clone_site) else { return false };
    struct Scan<'a> { fn_name: &'a str, slot: usize, args: Vec<VarId> }
    impl IrVisitor for Scan<'_> {
        fn visit_expr(&mut self, e: &IrExpr) {
            if let IrExprKind::Call { target: CallTarget::Named { name }, args, .. } = &e.kind
                && name.as_str() == self.fn_name
                && let Some(id) = args.get(self.slot).and_then(subject_root)
            {
                self.args.push(id);
            }
            walk_expr(self, e);
        }
        fn visit_stmt(&mut self, s: &IrStmt) { walk_stmt(self, s); }
    }
    let mut scan = Scan { fn_name: scope.current_fn, slot, args: Vec::new() };
    scan.visit_expr(body);
    scan.args.iter().filter(|id| parts.contains(id)).any(|id| {
        let all: Vec<&Use> = uses.of(*id).collect();
        all.iter().any(|u| matches!(u.chain.map_or(u.site, |c| c.top), Site::Arg(_)) && u.depth == 0
            && all.iter().any(|w| !std::ptr::eq(*w, *u) && after(u, w) && uses.keeps_live(u, w)))
    })
}

pub(crate) fn subject_root(s: &IrExpr) -> Option<VarId> {
    match &s.kind {
        IrExprKind::Var { id } => Some(*id),
        IrExprKind::Clone { expr } | IrExprKind::Borrow { expr, .. } | IrExprKind::Deref { expr } => subject_root(expr),
        IrExprKind::InlineRust { template, args } if template.starts_with("almide_box_take(") && args.len() == 1 => subject_root(&args[0].1),
        _ => None,
    }
}

fn after(earlier: &Use, later: &Use) -> bool {
    (later as *const Use) > (earlier as *const Use)
}

fn param_borrow(slot: usize, param: &IrParam, uses: &UseSites, scope: &Scope, body: &IrExpr) -> ParamBorrow {
    if param.is_mut {
        return ParamBorrow::RefMut;
    }
    if matches!(param.ty, Ty::Fn { .. }) {
        return fn_param_borrow(slot, param, uses, scope, body);
    }
    if !scope.is_borrow_eligible(&param.ty) || almide_base::env::flag("ALMIDE_BORROW_OWN_ALL") {
        return ParamBorrow::Own;
    }
    let is_string = matches!(param.ty, Ty::String);
    let literal_subject = is_string && scrutinee_only_compares(body, param.var);
    let variant_subject = is_named_in(&param.ty, scope.round.variants)
        && (scrutinee_binders_borrow_only(body, param.var, uses, &HashSet::new())
            || recursion_rereads_a_part(body, slot, param.var, uses, scope));
    let read_by_ref = |u: &Use| ((literal_subject || variant_subject) && u.site == Site::Scrutinee)
        || (is_string && u.site == Site::Construct(Ctor::Interp) && u.depth == 0);
    let all: Vec<&Use> = uses.of(param.var).collect();
    let cloned_anyway = |u: &Use| u.guard_forced || u.in_loop
        || all.iter().any(|w| !std::ptr::eq(*w, u) && after(u, w) && uses.keeps_live(u, w));
    if all.iter().any(|u| consumes(u) && !read_by_ref(u) && !cloned_anyway(u)) {
        return ParamBorrow::Own;
    }
    if uses.of(param.var).any(|u| u.site == Site::Arg(SlotMode::Mut)) {
        return ParamBorrow::RefMut;
    }
    match &param.ty {
        Ty::String => ParamBorrow::RefStr,
        Ty::Applied(TypeConstructorId::List, _) => ParamBorrow::RefSlice,
        _ => ParamBorrow::Ref,
    }
}

fn fn_param_borrow(slot: usize, param: &IrParam, uses: &UseSites, scope: &Scope, body: &IrExpr) -> ParamBorrow {
    if almide_base::env::flag("ALMIDE_FN_ESCAPE_OFF") {
        return ParamBorrow::Ref;
    }
    if uses.of(param.var).any(fn_param_escapes) || self_call_rebinds(body, scope.current_fn, slot, param.var) {
        ParamBorrow::Own
    } else {
        ParamBorrow::Ref
    }
}

fn self_call_rebinds(body: &IrExpr, fn_name: &str, slot: usize, var: VarId) -> bool {
    use almide_ir::visit::{IrVisitor, walk_expr, walk_stmt};
    struct Scan<'a> { fn_name: &'a str, var: VarId, slot: usize, hit: bool }
    impl IrVisitor for Scan<'_> {
        fn visit_expr(&mut self, e: &IrExpr) {
            if let IrExprKind::Call { target: CallTarget::Named { name }, args, .. } = &e.kind
                && name.as_str() == self.fn_name
                && let Some(arg) = args.get(self.slot)
                && !matches!(arg.kind, IrExprKind::Var { id } if id == self.var)
            {
                self.hit = true;
            }
            walk_expr(self, e);
        }
        fn visit_stmt(&mut self, s: &IrStmt) { walk_stmt(self, s); }
    }
    let mut scan = Scan { fn_name, var, slot, hit: false };
    scan.visit_expr(body);
    scan.hit
}

pub(crate) fn fn_param_escapes(u: &Use) -> bool {
    if u.depth > 0 || u.fan_arm.is_some() {
        return true;
    }
    !matches!(u.site, Site::Callee | Site::Arg(SlotMode::Borrow) | Site::Borrow { mutable: false } | Site::Clone)
}

fn intrinsic_borrow_mode(ty: &Ty, records: &HashSet<String>) -> ParamBorrow {
    match ty {
        Ty::Int | Ty::Int8 | Ty::Int16 | Ty::Int32
        | Ty::UInt8 | Ty::UInt16 | Ty::UInt32 | Ty::UInt64
        | Ty::Float | Ty::Float32 | Ty::Bool | Ty::Unit
            => ParamBorrow::Own,

        Ty::String => ParamBorrow::RefStr,

        Ty::Applied(TypeConstructorId::List, _) => ParamBorrow::RefSlice,

        Ty::Bytes
        | Ty::Record { .. } | Ty::Variant { .. }
        | Ty::Applied(TypeConstructorId::Map, _)
        | Ty::Applied(TypeConstructorId::Set, _)
            => ParamBorrow::Ref,

        Ty::Named(n, _) if records.contains(n.as_str()) => ParamBorrow::Ref,

        Ty::Applied(TypeConstructorId::Option, _)
        | Ty::Applied(TypeConstructorId::Result, _)
            => ParamBorrow::Own,

        _ => ParamBorrow::Own,
    }
}

pub(crate) fn native_extern(func: &IrFunction) -> Option<(NativeExtern, &almide_lang::ast::ExternAttr)> {
    func.extern_attrs.iter().find_map(|a| native_extern_kind(a.target.as_str()).map(|k| (k, a)))
}

fn extern_c_borrow_mode(param: &IrParam) -> ParamBorrow {
    match param.ty {
        Ty::String => ParamBorrow::RefStr,
        _ => ParamBorrow::Own,
    }
}

pub(crate) fn extern_rust_borrow_mode(param: &IrParam, records: &HashSet<String>) -> ParamBorrow {
    if param.is_mut {
        return ParamBorrow::RefMut;
    }
    match &param.ty {
        Ty::Matrix | Ty::Applied(TypeConstructorId::Matrix, _) | Ty::Fn { .. } => ParamBorrow::Ref,
        ty => intrinsic_borrow_mode(ty, records),
    }
}

pub(crate) fn is_borrow_eligible(ty: &Ty, records: &HashSet<String>) -> bool {
    matches!(ty,
        Ty::String
        | Ty::Bytes
        | Ty::Applied(TypeConstructorId::List, _)
        | Ty::Applied(TypeConstructorId::Map, _)
        | Ty::Applied(TypeConstructorId::Set, _)
        | Ty::Record { .. }
        | Ty::OpenRecord { .. }
    ) || matches!(ty, Ty::Named(n, _) if records.contains(n.as_str()))
    || is_value_ty(ty)
}

fn is_value_ty(ty: &Ty) -> bool {
    matches!(ty, Ty::Named(n, _) if n.as_str() == "Value")
}

fn derived_value_borrows(func: &IrFunction, scope: &Scope) -> Vec<ParamBorrow> {
    let inferred = infer_function_borrows(func, scope);
    func.params.iter().zip(inferred)
        .map(|(p, b)| if is_value_ty(&p.ty) { b } else { ParamBorrow::Own })
        .collect()
}
