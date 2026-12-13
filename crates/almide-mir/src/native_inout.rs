use almide_ir::visit::{walk_expr, walk_stmt, IrVisitor};
use almide_ir::visit_mut::{walk_expr_mut, walk_stmt_mut, IrMutVisitor};
use almide_ir::{CallTarget, IrExpr, IrExprKind, IrFunction, IrProgram, IrStmt, IrStmtKind, Mutability, VarId};
use almide_lang::types::constructor::TypeConstructorId;
use almide_lang::types::Ty;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

thread_local! {
    static ACTIVE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static INOUT: RefCell<BTreeMap<String, Vec<usize>>> = const { RefCell::new(BTreeMap::new()) };
    static LOWERING: RefCell<HashSet<VarId>> = RefCell::new(HashSet::new());
    static RECORDS: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
    static FN_TYPES: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
    static FN_GLOBAL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

type Cands = BTreeMap<String, Vec<usize>>;

pub(crate) struct ProgramScope(bool);

impl ProgramScope {
    pub(crate) fn enter() -> Self {
        INOUT.with(|m| m.borrow_mut().clear());
        ProgramScope(ACTIVE.with(|a| a.replace(true)))
    }
}

impl Drop for ProgramScope {
    fn drop(&mut self) {
        INOUT.with(|m| m.borrow_mut().clear());
        ACTIVE.with(|a| a.set(self.0));
    }
}

pub(crate) fn positions(name: &str) -> Option<Vec<usize>> {
    if !ACTIVE.with(|a| a.get()) {
        return None;
    }
    INOUT.with(|m| m.borrow().get(name).cloned())
}

pub(crate) fn register_lowered(functions: &[crate::MirFunction]) {
    let lowered = functions
        .iter()
        .filter(|f| !f.inout_params.is_empty())
        .map(|f| {
            let ks = f.params.iter().enumerate().filter(|(_, p)| f.inout_params.contains(&p.value)).map(|(k, _)| k).collect();
            (f.name.to_string(), ks)
        })
        .collect();
    INOUT.with(|m| *m.borrow_mut() = lowered);
}

pub(crate) fn is_inout_position(name: &str, k: usize) -> bool {
    positions(name).is_some_and(|ks| ks.contains(&k))
}

pub(crate) fn is_lowering_inout_var(v: VarId) -> bool {
    LOWERING.with(|s| s.borrow().contains(&v))
}

pub(crate) struct LoweringScope;

impl LoweringScope {
    pub(crate) fn enter(vars: HashSet<VarId>) -> Self {
        LOWERING.with(|s| *s.borrow_mut() = vars);
        LoweringScope
    }
}

impl Drop for LoweringScope {
    fn drop(&mut self) {
        LOWERING.with(|s| s.borrow_mut().clear());
    }
}

fn lendable(ty: &Ty) -> bool {
    matches!(ty, Ty::String)
        || matches!(ty, Ty::Applied(TypeConstructorId::List | TypeConstructorId::Map | TypeConstructorId::Set, _))
        || is_record(ty)
}

fn is_record(ty: &Ty) -> bool {
    let name = match ty {
        Ty::Named(n, args) if args.is_empty() => n.to_string(),
        Ty::Applied(TypeConstructorId::UserDefined(n), args) if args.is_empty() => n.to_string(),
        _ => return false,
    };
    RECORDS.with(|r| r.borrow().contains(&name))
}

fn field_write_ok(_value: &IrExpr) -> bool {
    true
}

fn rebinds(e: &IrExpr, p: VarId) -> bool {
    crate::lower::inplace_rebind_target(e) == Some(p)
}

fn simple_operand(e: &IrExpr) -> bool {
    struct S(bool);
    impl IrVisitor for S {
        fn visit_expr(&mut self, e: &IrExpr) {
            match &e.kind {
                IrExprKind::Lambda { .. } => {}
                IrExprKind::Unwrap { .. } | IrExprKind::Try { .. } | IrExprKind::If { .. } | IrExprKind::Match { .. }
                | IrExprKind::Block { .. } | IrExprKind::ForIn { .. } | IrExprKind::While { .. } | IrExprKind::Fan { .. }
                | IrExprKind::UnwrapOr { .. } => self.0 = false,
                _ if self.0 => walk_expr(self, e),
                _ => {}
            }
        }
    }
    let mut s = S(true);
    s.visit_expr(e);
    s.0
}

fn place_root(e: &IrExpr) -> Option<VarId> {
    match &e.kind {
        IrExprKind::Var { id } => Some(*id),
        IrExprKind::Member { object, .. } if is_record(&object.ty) => place_root(object),
        _ => None,
    }
}

fn is_var(e: &IrExpr, p: VarId) -> bool {
    matches!(e.kind, IrExprKind::Var { id } if id == p)
}

fn mentions(e: &IrExpr, p: VarId) -> bool {
    struct M(VarId, bool);
    impl IrVisitor for M {
        fn visit_expr(&mut self, e: &IrExpr) {
            if is_var(e, self.0) {
                self.1 = true;
            }
            walk_expr(self, e);
        }
    }
    let mut m = M(p, false);
    m.visit_expr(e);
    m.1
}

include!("native_inout_uses.rs");

fn refused_sites(e: &IrExpr, cands: &Cands, ok_vars: &HashSet<VarId>, refused: &mut BTreeSet<String>) {
    struct S<'a> {
        cands: &'a Cands,
        ok_vars: &'a HashSet<VarId>,
        refused: &'a mut BTreeSet<String>,
        in_lambda: usize,
    }
    impl S<'_> {
        fn sibling_lends(&mut self, e: &IrExpr) {
            let siblings: Vec<&IrExpr> = match &e.kind {
                IrExprKind::StringInterp { parts } => parts
                    .iter()
                    .filter_map(|p| match p {
                        almide_ir::IrStringPart::Expr { expr } => Some(expr),
                        _ => None,
                    })
                    .collect(),
                IrExprKind::BinOp { left, right, .. } => vec![&**left, &**right],
                IrExprKind::Call { args, .. } => args.iter().collect(),
                _ => Vec::new(),
            };
            for (j, sib) in siblings.iter().enumerate() {
                for (name, r) in nested_lends(sib, self.cands) {
                    if siblings.iter().enumerate().any(|(i, o)| i != j && crate::lower::is_heap_ty(&o.ty) && reads_besides_lends(o, r, self.cands)) {
                        self.refused.insert(name);
                    }
                }
            }
        }
        fn call_site(&mut self, target: &CallTarget, args: &[IrExpr]) {
            let name = match target {
                CallTarget::Named { name } => name.to_string(),
                CallTarget::Module { module, func, .. } => format!("{module}.{func}"),
                _ => return,
            };
            let Some(ks) = self.cands.get(&name) else { return };
            let module = matches!(target, CallTarget::Module { .. });
            let good = !module && self.in_lambda == 0 && ks.iter().all(|&k| self.lends_place(args, k));
            if !good {
                crate::trace::trace("ALMIDE_DBG_INOUT", || format!("[inout] site of {name}: {}", self.refusal(module, ks, args)));
                self.refused.insert(name);
            }
        }
        fn lends_place(&self, args: &[IrExpr], k: usize) -> bool {
            match args.get(k).and_then(place_root) {
                Some(id) => {
                    self.ok_vars.contains(&id)
                        && !args.iter().enumerate().any(|(j, b)| j != k && (mentions(b, id) || !simple_operand(b)))
                }
                None => false,
            }
        }
        fn refusal(&self, module: bool, ks: &[usize], args: &[IrExpr]) -> String {
            if module {
                return "a module path".to_string();
            }
            if self.in_lambda > 0 {
                return "inside a closure".to_string();
            }
            ks.iter()
                .map(|&k| match args.get(k).and_then(place_root) {
                    None => format!("arg {k} is no place"),
                    Some(id) if !self.ok_vars.contains(&id) => format!("arg {k} root {id:?} not lendable"),
                    Some(_) => format!("arg {k} beside an operand that reads it or branches"),
                })
                .collect::<Vec<_>>()
                .join("; ")
        }
    }
    impl IrVisitor for S<'_> {
        fn visit_expr(&mut self, e: &IrExpr) {
            self.sibling_lends(e);
            match &e.kind {
                IrExprKind::Lambda { .. } => {
                    self.in_lambda += 1;
                    walk_expr(self, e);
                    self.in_lambda -= 1;
                    return;
                }
                IrExprKind::FnRef { name } if self.cands.contains_key(name.as_str()) => {
                    self.refused.insert(name.to_string());
                }
                IrExprKind::TailCall { target: CallTarget::Named { name }, .. } if self.cands.contains_key(name.as_str()) => {
                    self.refused.insert(name.to_string());
                }
                IrExprKind::Call { target, args, .. } => self.call_site(target, args),
                _ => {}
            }
            walk_expr(self, e);
        }
    }
    let mut s = S { cands, ok_vars, refused, in_lambda: 0 };
    s.visit_expr(e);
}

fn statement_mutators(f: &mut IrFunction, p: VarId) {
    struct W(VarId);
    impl IrMutVisitor for W {
        fn visit_stmt_mut(&mut self, s: &mut IrStmt) {
            if let IrStmtKind::Expr { expr } = &mut s.kind {
                if rebinds(expr, self.0) {
                    if let IrExprKind::Call { args, .. } = &mut expr.kind {
                        for a in args.iter_mut() {
                            self.visit_expr_mut(a);
                        }
                    }
                    return;
                }
            }
            walk_stmt_mut(self, s);
        }
        fn visit_expr_mut(&mut self, e: &mut IrExpr) {
            walk_expr_mut(self, e);
            if rebinds(e, self.0) {
                let span = e.span;
                let call = std::mem::replace(e, IrExpr { kind: IrExprKind::Unit, ty: Ty::Unit, span, def_id: None });
                *e = IrExpr {
                    kind: IrExprKind::Block {
                        stmts: vec![IrStmt { kind: IrStmtKind::Expr { expr: call }, span }],
                        expr: Some(Box::new(IrExpr { kind: IrExprKind::Unit, ty: Ty::Unit, span, def_id: None })),
                    },
                    ty: Ty::Unit,
                    span,
                    def_id: None,
                };
            }
        }
    }
    W(p).visit_expr_mut(&mut f.body);
}

fn tail_calls_named(e: &IrExpr, name: &str) -> bool {
    match &e.kind {
        IrExprKind::Call { target: CallTarget::Named { name: n }, .. }
        | IrExprKind::TailCall { target: CallTarget::Named { name: n }, .. } => n.as_str() == name,
        IrExprKind::Block { stmts, expr: Some(tail) } => {
            tail_calls_named(tail, name)
                || matches!((&tail.kind, stmts.last().map(|s| &s.kind)),
                    (IrExprKind::Var { id }, Some(IrStmtKind::Bind { var, value, .. })) if id == var && tail_calls_named(value, name))
        }
        IrExprKind::If { then, else_, .. } => tail_calls_named(then, name) || tail_calls_named(else_, name),
        IrExprKind::Match { arms, .. } => arms.iter().any(|a| tail_calls_named(&a.body, name)),
        _ => false,
    }
}

fn self_calls_pass_places(e: &IrExpr, name: &str, ps: &[(usize, VarId)]) -> bool {
    struct S<'a>(&'a str, &'a [(usize, VarId)], bool);
    impl IrVisitor for S<'_> {
        fn visit_expr(&mut self, e: &IrExpr) {
            if let IrExprKind::Call { target: CallTarget::Named { name }, args, .. }
            | IrExprKind::TailCall { target: CallTarget::Named { name }, args, .. } = &e.kind
            {
                if name.as_str() == self.0 && !self.1.iter().all(|&(k, p)| args.get(k).is_some_and(|a| is_var(a, p))) {
                    self.2 = false;
                }
            }
            walk_expr(self, e);
        }
    }
    let mut s = S(name, ps, true);
    s.visit_expr(e);
    s.2
}

fn calls_named(e: &IrExpr, name: &str) -> bool {
    struct N<'a>(&'a str, bool);
    impl IrVisitor for N<'_> {
        fn visit_expr(&mut self, e: &IrExpr) {
            if let IrExprKind::Call { target: CallTarget::Named { name }, .. }
            | IrExprKind::TailCall { target: CallTarget::Named { name }, .. } = &e.kind
            {
                if name.as_str() == self.0 {
                    self.1 = true;
                }
            }
            walk_expr(self, e);
        }
    }
    let mut n = N(name, false);
    n.visit_expr(e);
    n.1
}

fn tuple_written_vars(e: &IrExpr, writes: &HashMap<String, Vec<usize>>, cands: &Cands) -> HashSet<VarId> {
    struct T<'a>(&'a HashMap<String, Vec<usize>>, &'a Cands, HashSet<VarId>);
    impl IrVisitor for T<'_> {
        fn visit_expr(&mut self, e: &IrExpr) {
            if let IrExprKind::Call { target: CallTarget::Named { name }, args, .. } = &e.kind {
                if !self.1.contains_key(name.as_str()) {
                    for &k in self.0.get(name.as_str()).into_iter().flatten() {
                        if let Some(v) = args.get(k).and_then(almide_ir::mut_args::place_root) {
                            self.2.insert(v);
                        }
                    }
                }
            }
            walk_expr(self, e);
        }
    }
    let mut t = T(writes, cands, HashSet::new());
    t.visit_expr(e);
    t.2
}

pub(crate) fn select(ir: &mut IrProgram) {
    INOUT.with(|m| m.borrow_mut().clear());
    if !ACTIVE.with(|a| a.get()) || !ir.modules.is_empty() {
        return;
    }
    RECORDS.with(|r| {
        *r.borrow_mut() = ir
            .type_decls
            .iter()
            .filter(|d| matches!(d.kind, almide_ir::IrTypeDeclKind::Record { .. }) && d.generics.as_ref().is_none_or(|g| g.is_empty()))
            .map(|d| d.name.to_string())
            .collect()
    });
    note_fn_holders(ir);
    let mut names: HashMap<String, usize> = HashMap::new();
    for f in &ir.functions {
        *names.entry(f.name.to_string()).or_insert(0) += 1;
    }
    let mut cands: Cands =
        ir.functions.iter().filter_map(|f| Some((f.name.to_string(), candidate_positions(f, &names)?))).collect();
    cands.retain(|n, _| ir.functions.iter().any(|f| calls_named(&f.body, n)));
    bind_operands_before_lends(ir, &cands);
    prune(ir, &mut cands);
    for f in ir.functions.iter_mut() {
        if let Some(ks) = cands.get(f.name.as_str()) {
            f.mutated_params.clear();
            for &k in ks {
                let p = f.params[k].var;
                statement_mutators(f, p);
            }
        }
    }
    INOUT.with(|m| *m.borrow_mut() = cands);
}

fn note_fn_holders(ir: &IrProgram) {
    use almide_ir::{IrTypeDeclKind, IrVariantKind};
    FN_TYPES.with(|s| s.borrow_mut().clear());
    loop {
        let mut found = Vec::new();
        for d in &ir.type_decls {
            let holds = match &d.kind {
                IrTypeDeclKind::Record { fields } => fields.iter().any(|f| has_fn(&f.ty)),
                IrTypeDeclKind::Variant { cases, .. } => cases.iter().any(|c| match &c.kind {
                    IrVariantKind::Unit => false,
                    IrVariantKind::Tuple { fields } => fields.iter().any(has_fn),
                    IrVariantKind::Record { fields } => fields.iter().any(|f| has_fn(&f.ty)),
                }),
                IrTypeDeclKind::Alias { target } => has_fn(target),
            };
            if holds && !FN_TYPES.with(|s| s.borrow().contains(d.name.as_str())) {
                found.push(d.name.to_string());
            }
        }
        if found.is_empty() {
            break;
        }
        FN_TYPES.with(|s| s.borrow_mut().extend(found));
    }
    FN_GLOBAL.with(|g| g.set(ir.top_lets.iter().any(|t| t.mutable && has_fn(&t.ty))));
}

fn candidate_positions(f: &IrFunction, names: &HashMap<String, usize>) -> Option<Vec<usize>> {
    let name = f.name.as_str();
    let mut ks = f.mutated_params.clone();
    ks.sort_unstable();
    ks.dedup();
    if ks.is_empty() || !ks.iter().all(|&k| f.params.get(k).is_some_and(|p| p.is_mut && lendable(&p.ty))) {
        return None;
    }
    let library = name.split_once('.').is_some_and(|(m, _)| almide_lang::stdlib_info::is_any_stdlib(m));
    let plain = !library && !name.starts_with("__") && name != "main" && names.get(name) == Some(&1);
    let generic = f.generics.as_ref().is_some_and(|g| !g.is_empty());
    let places: Vec<(usize, VarId)> = ks.iter().map(|&k| (k, f.params[k].var)).collect();
    let recursive = tail_calls_named(&f.body, name) && !self_calls_pass_places(&f.body, name, &places);
    let host_called = crate::native_callbacks::is_root(name);
    let attrs = f.extern_attrs.is_empty() && f.export_attrs.is_empty();
    (plain && !generic && !recursive && !host_called && !f.is_test && attrs).then_some(ks)
}

fn prune(ir: &IrProgram, cands: &mut Cands) {
    let writes: HashMap<String, Vec<usize>> = ir
        .functions
        .iter()
        .map(|f| (f.name.to_string(), f.params.iter().enumerate().filter(|(_, p)| p.is_mut).map(|(i, _)| i).collect()))
        .collect();
    let dbg = almide_base::env::flag("ALMIDE_DBG_INOUT");
    loop {
        let mut refused: BTreeSet<String> = BTreeSet::new();
        for f in &ir.functions {
            prune_fn(f, cands, &writes, dbg, &mut refused);
        }
        for t in &ir.top_lets {
            refused_sites(&t.value, &cands, &HashSet::new(), &mut refused);
        }
        if refused.is_empty() {
            break;
        }
        cands.retain(|n, _| !refused.contains(n));
    }
}

fn prune_fn(f: &IrFunction, cands: &Cands, writes: &HashMap<String, Vec<usize>>, dbg: bool, refused: &mut BTreeSet<String>) {
    if let Some(ks) = cands.get(f.name.as_str()) {
        let ok = ks.iter().all(|&k| {
            let p = f.params[k].var;
            body_uses_ok(&f.body, p, cands, writes)
        });
        if !ok {
            crate::trace::trace("ALMIDE_DBG_INOUT", || format!("[inout] {} refused: its body", f.name));
            refused.insert(f.name.to_string());
        }
    }
    let mut ok_vars = lendable_vars(f, writes);
    for &k in cands.get(f.name.as_str()).into_iter().flatten() {
        ok_vars.insert(f.params[k].var);
    }
    for v in tuple_written_vars(&f.body, writes, cands) {
        ok_vars.remove(&v);
    }
    let before = if dbg { refused.clone() } else { BTreeSet::new() };
    refused_sites(&f.body, cands, &ok_vars, refused);
    if dbg {
        for n in refused.difference(&before) {
            crate::trace::trace("ALMIDE_DBG_INOUT", || format!("[inout] {n} refused: a call site in {}", f.name));
        }
    }
}

pub(crate) fn hand_back(ops: Vec<crate::Op>, slots: &BTreeSet<crate::ValueId>) -> Vec<crate::Op> {
    if slots.is_empty() {
        return ops;
    }
    let mut out = Vec::with_capacity(ops.len() + slots.len() * 2);
    for op in ops {
        if matches!(op, crate::Op::Return { .. }) {
            out.extend(slots.iter().map(|&v| crate::Op::Consume { v }));
        }
        out.push(op);
    }
    out.extend(slots.iter().map(|&v| crate::Op::Consume { v }));
    out
}

thread_local! {
    static RENDERING: RefCell<BTreeSet<crate::ValueId>> = const { RefCell::new(BTreeSet::new()) };
}

pub(crate) fn is_rendering_inout(v: crate::ValueId) -> bool {
    RENDERING.with(|s| s.borrow().contains(&v))
}

pub(crate) struct RenderScope(BTreeSet<crate::ValueId>);

impl RenderScope {
    pub(crate) fn enter(func: &crate::MirFunction) -> Self {
        crate::native_inout_field::note_function(func);
        RenderScope(RENDERING.with(|s| std::mem::replace(&mut *s.borrow_mut(), func.inout_params.clone())))
    }
}

impl Drop for RenderScope {
    fn drop(&mut self) {
        let prev = std::mem::take(&mut self.0);
        RENDERING.with(|s| *s.borrow_mut() = prev);
    }
}

pub(crate) fn lent_values(func: &crate::MirFunction) -> Vec<crate::ValueId> {
    let mut out = Vec::new();
    for op in &func.ops {
        if let crate::Op::CallFn { name, args, .. } = op {
            for (k, a) in args.iter().enumerate() {
                if let crate::CallArg::Handle(v) = a {
                    if is_inout_position(name, k) {
                        out.push(*v);
                    }
                }
            }
        }
    }
    out
}

pub(crate) fn field_moves_out(func: &crate::MirFunction, at: usize, base: crate::ValueId, place: &str) -> bool {
    use crate::Op;
    if !func.inout_params.contains(&base) {
        return false;
    }
    let Some(k) = place.strip_prefix(&format!("{}.f", crate::render_native::var(base))).and_then(|k| k.parse::<i64>().ok()) else {
        return false;
    };
    let offset = i64::from(crate::lower::layout::BLOCK_HEADER) + k * i64::from(crate::lower::layout::SLOT_SIZE);
    let consts: HashMap<crate::ValueId, i64> =
        func.ops.iter().filter_map(|op| if let Op::ConstInt { dst, value } = op { Some((*dst, *value)) } else { None }).collect();
    let mut addrs: HashMap<crate::ValueId, Option<i64>> = HashMap::new();
    let mut reads = Vec::new();
    for op in &func.ops[at + 1..] {
        match op {
            Op::SetLocal { local, .. } if *local == base => return true,
            Op::IfThen { .. } | Op::Else { .. } | Op::EndIf { .. } | Op::LoopStart | Op::LoopEnd | Op::LoopBreakUnless { .. } | Op::Return { .. } => {
                return false
            }
            Op::Prim { kind: crate::PrimKind::Handle, dst: Some(d), args } if args.as_slice() == [base] => {
                addrs.insert(*d, Some(0));
                continue;
            }
            Op::IntBinOp { dst, op: crate::IntOp::Add, a, b } if addrs.contains_key(a) || addrs.contains_key(b) => {
                let (root, other) = if addrs.contains_key(a) { (a, b) } else { (b, a) };
                let at_off = addrs[root].zip(consts.get(other).copied()).map(|(x, y)| x + y);
                addrs.insert(*dst, at_off);
                continue;
            }
            Op::Consume { v } | Op::Borrow { v } if *v == base => return false,
            _ if crate::render_native_move::bookkeeping(op) => continue,
            _ => {}
        }
        reads.clear();
        crate::mir_ops::op_reads(op, &mut reads);
        if reads.contains(&base) {
            return false;
        }
        if reads.iter().any(|r| addrs.get(r).is_some_and(|o| o.is_none_or(|o| o == offset))) {
            return false;
        }
    }
    false
}
