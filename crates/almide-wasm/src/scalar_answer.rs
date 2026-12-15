use std::collections::{HashMap, HashSet};

use almide_base::intern::{sym, Sym};
use almide_ir::top_let_storage::{copy_class, CopyClass};
use almide_ir::visit::{walk_expr, walk_stmt, IrVisitor};
use almide_ir::visit_mut::{walk_expr_mut, walk_stmt_mut, IrMutVisitor};
use almide_ir::{
    CallTarget, IrExpr, IrExprKind, IrFunction, IrPattern, IrProgram, IrStmt, IrStmtKind, IrTopLet, IrVisibility,
    Mutability, TopLetKind, VarId, VarTable,
};
use almide_types::types::Ty;

pub(crate) const REGISTER_OPS: &str = "__mp";
pub(crate) const HAND: &str = "hand#";
pub(crate) const TAKE: &str = "take#";

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Slot {
    Scalar(ScalarClass, usize),
    Handle(usize),
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum ScalarClass {
    Int,
    Float,
    Bool,
}

#[derive(Clone)]
struct Shape {
    ret: Ty,
    parts: Vec<Ty>,
    slots: Vec<Slot>,
    answers: usize,
}

impl Shape {
    fn result(&self) -> &Ty {
        &self.parts[self.parts.len() - 1]
    }
}

fn node(kind: IrExprKind, ty: Ty) -> IrExpr {
    IrExpr { kind, ty, span: None, def_id: None }
}

fn is_var(e: &IrExpr, v: VarId) -> bool {
    matches!(&e.kind, IrExprKind::Var { id } if *id == v)
}

fn rides_as_handle(ty: &Ty) -> bool {
    use almide_types::types::constructor::TypeConstructorId as TC;
    matches!(ty, Ty::Bytes | Ty::String | Ty::Applied(TC::List | TC::Map | TC::Set, _))
}

fn slots_of(parts: &[Ty]) -> Option<Vec<Slot>> {
    let (mut scalars, mut handles): (HashMap<ScalarClass, usize>, usize) = (HashMap::new(), 0);
    let mut out = Vec::with_capacity(parts.len() - 1);
    for ty in &parts[..parts.len() - 1] {
        if copy_class(ty) == CopyClass::Scalar {
            let class = match ty {
                Ty::Float => ScalarClass::Float,
                Ty::Bool => ScalarClass::Bool,
                Ty::Int => ScalarClass::Int,
                _ => return None,
            };
            let k = scalars.entry(class).or_default();
            out.push(Slot::Scalar(class, *k));
            *k += 1;
        } else if rides_as_handle(ty) {
            out.push(Slot::Handle(handles));
            handles += 1;
        } else {
            return None;
        }
    }
    Some(out)
}

fn shape_of(f: &IrFunction) -> Option<(Shape, Vec<Leaf>)> {
    let name = f.name.as_str();
    if f.is_effect
        || f.is_test
        || f.generics.as_ref().is_some_and(|g| !g.is_empty())
        || !f.extern_attrs.is_empty()
        || !f.export_attrs.is_empty()
        || !f.attrs.is_empty()
        || name == "main"
        || name.contains('.')
    {
        return None;
    }
    let Ty::Tuple(parts) = &f.ret_ty else { return None };
    let parts = parts.as_slice().to_vec();
    let muts: Vec<&Ty> = f.params.iter().filter(|p| p.is_mut).map(|p| &p.ty).collect();
    let answers = parts.len().checked_sub(muts.len())?;
    if muts.is_empty() || parts.len() < 2 || answers > 1 || !parts[answers..].iter().eq(muts) {
        return None;
    }
    let shape = Shape { ret: f.ret_ty.clone(), slots: slots_of(&parts)?, parts, answers };
    let mut leaves = Leaves { shape: &shape, ok: true, calls: Vec::new() };
    leaves.leaf(&f.body);
    let (ok, calls) = (leaves.ok, leaves.calls);
    ok.then_some((shape, calls))
}

struct Leaf {
    at: usize,
    callee: String,
}

struct Leaves<'a> {
    shape: &'a Shape,
    ok: bool,
    calls: Vec<Leaf>,
}

impl Leaves<'_> {
    fn leaf(&mut self, e: &IrExpr) {
        match &e.kind {
            IrExprKind::Block { stmts, expr: Some(tail) } => {
                stmts.iter().for_each(|s| self.visit_stmt(s));
                self.leaf(tail);
            }
            IrExprKind::If { cond, then, else_ } => {
                self.visit_expr(cond);
                self.leaf(then);
                self.leaf(else_);
            }
            IrExprKind::Match { subject, arms } => {
                self.visit_expr(subject);
                for a in arms {
                    a.guard.iter().for_each(|g| self.visit_expr(g));
                    self.leaf(&a.body);
                }
            }
            IrExprKind::Tuple { elements } if e.ty == self.shape.ret && self.pairs(elements) => self.visit_expr(&elements[0]),
            IrExprKind::Call { target: CallTarget::Named { name }, args, .. } if e.ty == self.shape.ret => {
                args.iter().for_each(|a| self.visit_expr(a));
                self.calls.push(Leaf { at: std::ptr::from_ref(e) as usize, callee: name.as_str().to_string() });
            }
            _ if e.ty == Ty::Never => walk_expr(self, e),
            _ => self.ok = false,
        }
    }

    fn pairs(&self, elements: &[IrExpr]) -> bool {
        elements.len() == self.shape.parts.len()
            && elements.iter().zip(&self.shape.parts).all(|(e, t)| e.ty == *t)
            && elements[1..].iter().all(|e| matches!(e.kind, IrExprKind::Var { .. }))
    }
}

impl IrVisitor for Leaves<'_> {
    fn visit_expr(&mut self, e: &IrExpr) {
        if matches!(e.kind, IrExprKind::Lambda { .. }) {
            return;
        }
        if e.ty == self.shape.ret || e.ty.result_ok_ty().is_some_and(|ok| ok == self.shape.ret) {
            self.ok = false;
            return;
        }
        walk_expr(self, e);
    }

    fn visit_stmt(&mut self, s: &IrStmt) {
        match &s.kind {
            IrStmtKind::Guard { cond, else_ } => {
                self.visit_expr(cond);
                self.leaf(else_);
            }
            IrStmtKind::BindDestructure { value, .. } if matches!(value.kind, IrExprKind::Call { .. }) => {
                walk_expr(self, value);
            }
            _ => walk_stmt(self, s),
        }
    }
}

struct Site<'s> {
    name: &'s str,
    binds: Vec<VarId>,
    call: &'s IrExpr,
}

fn site_of<'s, T>(s: &'s IrStmt, shapes: &HashMap<String, (Shape, T)>) -> Option<Site<'s>> {
    let IrStmtKind::BindDestructure { pattern: IrPattern::Tuple { elements }, value } = &s.kind else { return None };
    let IrExprKind::Call { target: CallTarget::Named { name }, .. } = &value.kind else { return None };
    let (shape, _) = shapes.get(name.as_str())?;
    if elements.len() != shape.parts.len() {
        return None;
    }
    let binds = elements
        .iter()
        .zip(&shape.parts)
        .map(|(p, part)| match p {
            IrPattern::Bind { var, ty } if ty == part => Some(*var),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Site { name: name.as_str(), binds, call: value })
}

struct Mentions<'a> {
    shapes: &'a HashMap<String, (Shape, Vec<Leaf>)>,
    entry: bool,
    sites: HashSet<usize>,
    called: HashSet<String>,
    refused: HashSet<String>,
}

impl Mentions<'_> {
    fn refuse(&mut self, name: &str) {
        if self.shapes.contains_key(name) {
            self.refused.insert(name.to_string());
        }
    }
}

impl IrVisitor for Mentions<'_> {
    fn visit_expr(&mut self, e: &IrExpr) {
        match &e.kind {
            IrExprKind::Block { stmts, .. } | IrExprKind::While { body: stmts, .. } | IrExprKind::ForIn { body: stmts, .. }
                if self.entry =>
            {
                for s in stmts {
                    if let Some(site) = site_of(s, self.shapes) {
                        self.sites.insert(std::ptr::from_ref(site.call) as usize);
                        self.called.insert(site.name.to_string());
                    }
                }
            }
            IrExprKind::Call { target: CallTarget::Named { name }, .. } => {
                if !self.sites.contains(&(std::ptr::from_ref(e) as usize)) {
                    self.refuse(name.as_str());
                }
            }
            IrExprKind::TailCall { target: CallTarget::Named { name }, .. } | IrExprKind::FnRef { name } => {
                self.refuse(name.as_str());
            }
            IrExprKind::Call { target: CallTarget::Method { method, .. }, .. }
            | IrExprKind::TailCall { target: CallTarget::Method { method, .. }, .. } => self.refuse(method.as_str()),
            IrExprKind::ClosureCreate { func_name, .. } => self.refuse(func_name.as_str()),
            _ => {}
        }
        walk_expr(self, e);
    }
}

fn inert(s: &IrStmt) -> bool {
    fn place(e: &IrExpr) -> bool {
        match &e.kind {
            IrExprKind::Var { .. } => true,
            IrExprKind::Member { object, .. } | IrExprKind::TupleIndex { object, .. } => place(object),
            IrExprKind::Tuple { elements } => elements.iter().all(place),
            _ => false,
        }
    }
    match &s.kind {
        IrStmtKind::Bind { value, .. } | IrStmtKind::Assign { value, .. } | IrStmtKind::FieldAssign { value, .. } => place(value),
        _ => false,
    }
}

fn reads(s: &IrStmt, var: VarId) -> bool {
    struct Finder(VarId, bool);
    impl IrVisitor for Finder {
        fn visit_expr(&mut self, e: &IrExpr) {
            self.1 |= is_var(e, self.0);
            if !self.1 {
                walk_expr(self, e);
            }
        }
    }
    let mut f = Finder(var, false);
    f.visit_stmt(s);
    f.1
}

#[derive(Clone)]
struct Answer {
    registers: Vec<VarId>,
    callee: Sym,
}

fn read(id: VarId, ty: &Ty) -> IrExpr {
    node(IrExprKind::Var { id }, ty.clone())
}

fn register_op(func: &str, arg: IrExpr, ty: Ty) -> IrExpr {
    let target = CallTarget::Module { module: sym(REGISTER_OPS), func: sym(func), def_id: None };
    node(IrExprKind::Call { target, args: vec![arg], type_args: Vec::new() }, ty)
}

fn let_(var: VarId, ty: &Ty, value: IrExpr) -> IrStmtKind {
    IrStmtKind::Bind { var, mutability: Mutability::Let, ty: ty.clone(), value }
}

fn loads(shape: &Shape, answer: &Answer, binds: &[VarId]) -> (Vec<IrStmtKind>, Vec<IrStmtKind>) {
    let (mut handles, mut scalars) = (Vec::new(), Vec::new());
    for (k, slot) in shape.slots.iter().enumerate() {
        let (ty, register) = (&shape.parts[k], answer.registers[k]);
        match slot {
            Slot::Handle(_) => handles.push(let_(binds[k], ty, register_op(TAKE, read(register, &Ty::Int), ty.clone()))),
            Slot::Scalar(..) => scalars.push(let_(binds[k], ty, read(register, ty))),
        }
    }
    (handles, scalars)
}

struct Sites<'a> {
    kept: &'a HashMap<String, (Shape, Answer)>,
}

impl Sites<'_> {
    fn list(&self, stmts: &mut Vec<IrStmt>) {
        let mut k = 0;
        while k < stmts.len() {
            let Some((binds, name)) = site_of(&stmts[k], self.kept).map(|s| (s.binds, s.name.to_string())) else {
                k += 1;
                continue;
            };
            let (shape, answer) = &self.kept[&name];
            let span = stmts[k].span;
            let taken = std::mem::replace(&mut stmts[k].kind, IrStmtKind::Expr { expr: IrExpr::default() });
            let IrStmtKind::BindDestructure { value: mut call, .. } = taken else {
                stmts[k].kind = taken;
                k += 1;
                continue;
            };
            call.ty = shape.result().clone();
            if let IrExprKind::Call { target: CallTarget::Named { name }, .. } = &mut call.kind {
                *name = answer.callee;
            }
            stmts[k].kind = let_(binds[binds.len() - 1], shape.result(), call);
            let at = |kind| IrStmt { kind, span };
            let (handles, scalars) = loads(shape, answer, &binds);
            let first = k + 1 + handles.len();
            stmts.splice(k + 1..k + 1, handles.into_iter().map(at));
            let scalar_binds = || shape.slots.iter().zip(&binds).filter(|(s, _)| matches!(s, Slot::Scalar(..))).map(|(_, b)| *b);
            let run = stmts[first..].iter().take_while(|s| inert(s) && !scalar_binds().any(|b| reads(s, b))).count();
            stmts.splice(first + run..first + run, scalars.into_iter().map(at));
            k += 1;
        }
    }
}

impl IrMutVisitor for Sites<'_> {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        walk_expr_mut(self, e);
        match &mut e.kind {
            IrExprKind::Block { stmts, .. } | IrExprKind::While { body: stmts, .. } | IrExprKind::ForIn { body: stmts, .. } => {
                self.list(stmts);
            }
            _ => {}
        }
    }
}

struct Exits<'a> {
    kept: &'a HashMap<String, (Shape, Answer)>,
    shape: &'a Shape,
    answer: &'a Answer,
}

impl Exits<'_> {
    fn leaf(&self, e: &mut IrExpr) {
        match &mut e.kind {
            IrExprKind::Block { stmts, expr: Some(tail) } => {
                self.leaf(tail);
                if matches!(&tail.kind, IrExprKind::Block { expr: Some(_), .. }) {
                    let IrExprKind::Block { stmts: inner, expr: Some(last) } = std::mem::take(&mut **tail).kind else { return };
                    stmts.extend(inner);
                    *tail = last;
                }
            }
            IrExprKind::If { then, else_, .. } => {
                self.leaf(then);
                self.leaf(else_);
            }
            IrExprKind::Match { arms, .. } => arms.iter_mut().for_each(|a| self.leaf(&mut a.body)),
            IrExprKind::Call { target: CallTarget::Named { name }, .. } if e.ty == self.shape.ret => {
                *name = self.kept[name.as_str()].1.callee;
            }
            IrExprKind::Tuple { elements } if e.ty == self.shape.ret => {
                let mut halves = std::mem::take(elements);
                let last = halves.pop();
                let stores = halves.into_iter().zip(&self.shape.slots).zip(&self.answer.registers).map(|((half, slot), &var)| {
                    let value = match slot {
                        Slot::Handle(_) => register_op(HAND, half, Ty::Int),
                        Slot::Scalar(..) => half,
                    };
                    IrStmt { kind: IrStmtKind::Assign { var, value }, span: e.span }
                });
                e.kind = IrExprKind::Block { stmts: stores.collect(), expr: last.map(Box::new) };
            }
            _ => return,
        }
        if e.ty == self.shape.ret {
            e.ty = self.shape.result().clone();
        }
    }
}

impl IrMutVisitor for Exits<'_> {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        if !matches!(e.kind, IrExprKind::Lambda { .. }) {
            walk_expr_mut(self, e);
        }
    }

    fn visit_stmt_mut(&mut self, s: &mut IrStmt) {
        walk_stmt_mut(self, s);
        if let IrStmtKind::Guard { else_, .. } = &mut s.kind {
            self.leaf(else_);
        }
    }
}

fn convert_callee(f: &mut IrFunction, shape: &Shape, answer: &Answer, kept: &HashMap<String, (Shape, Answer)>) {
    let mut exits = Exits { kept, shape, answer };
    exits.visit_expr_mut(&mut f.body);
    exits.leaf(&mut f.body);
    f.ret_ty = shape.result().clone();
}

fn host_callable(f: &IrFunction) -> bool {
    matches!(f.visibility, IrVisibility::Public) && !almide_ir::is_synthesized_entry_fn(f.name.as_str())
}

fn adapter_of(f: &IrFunction, shape: &Shape, answer: &Answer, vars: &mut VarTable) -> IrFunction {
    let mut adapter = f.clone();
    let mut args = Vec::with_capacity(adapter.params.len());
    let mut outs = Vec::new();
    for p in &mut adapter.params {
        let mutability = vars.get(p.var).mutability;
        p.var = vars.alloc_like(p.var, p.ty.clone(), mutability);
        args.push(read(p.var, &p.ty));
        if p.is_mut {
            outs.push(p.var);
        }
    }
    let name = |k: usize| if k < shape.answers { "__mp_res" } else { "__mp_buf" };
    let binds: Vec<VarId> =
        shape.parts.iter().enumerate().map(|(k, t)| vars.alloc(sym(name(k)), t.clone(), Mutability::Let, None)).collect();
    let call = IrExprKind::Call { target: CallTarget::Named { name: answer.callee }, args, type_args: Vec::new() };
    let last = shape.parts.len() - 1;
    let mut stmts = vec![let_(binds[last], shape.result(), node(call, shape.result().clone()))];
    let (handles, scalars) = loads(shape, answer, &binds);
    stmts.extend(handles);
    let back = |k: usize| IrStmtKind::Assign { var: outs[k - shape.answers], value: read(binds[k], &shape.parts[k]) };
    let is_scalar = |k: usize| matches!(shape.slots.get(k), Some(Slot::Scalar(..)));
    stmts.extend((shape.answers..=last).filter(|&k| !is_scalar(k)).map(back));
    stmts.extend(scalars);
    stmts.extend((shape.answers..=last).filter(|&k| is_scalar(k)).map(back));
    let halves = (0..=last).map(|k| read(if k < shape.answers { binds[k] } else { outs[k - shape.answers] }, &shape.parts[k]));
    let pair = node(IrExprKind::Tuple { elements: halves.collect() }, f.ret_ty.clone());
    let stmts = stmts.into_iter().map(|kind| IrStmt { kind, span: None }).collect();
    adapter.body = node(IrExprKind::Block { stmts, expr: Some(Box::new(pair)) }, f.ret_ty.clone());
    adapter
}

fn register_of(slot: Slot) -> (Ty, String, IrExprKind) {
    let (ty, base, zero, k) = match slot {
        Slot::Scalar(ScalarClass::Int, k) => (Ty::Int, "__mp_answer_int", IrExprKind::LitInt { value: 0 }, k),
        Slot::Scalar(ScalarClass::Float, k) => (Ty::Float, "__mp_answer_float", IrExprKind::LitFloat { value: 0.0 }, k),
        Slot::Scalar(ScalarClass::Bool, k) => (Ty::Bool, "__mp_answer_bool", IrExprKind::LitBool { value: false }, k),
        Slot::Handle(k) => (Ty::Int, "__mp_answer_buf", IrExprKind::LitInt { value: 0 }, k),
    };
    (ty, if k == 0 { base.to_string() } else { format!("{base}_{k}") }, zero)
}

fn declare_register(program: &mut IrProgram, slot: Slot) -> VarId {
    let (ty, name, zero) = register_of(slot);
    let var = program.var_table.alloc(sym(&name), ty.clone(), Mutability::Var, None);
    program.top_lets.push(IrTopLet {
        var,
        ty: ty.clone(),
        value: node(zero, ty),
        kind: TopLetKind::Const,
        mutable: true,
        doc: None,
        blank_lines_before: 0,
        def_id: None,
    });
    var
}

fn settled(shapes: &HashMap<String, (Shape, Vec<Leaf>)>, refused: &HashSet<String>, called: &HashSet<String>) -> HashSet<String> {
    let mut keep: HashSet<String> = shapes.keys().filter(|n| !refused.contains(*n)).cloned().collect();
    loop {
        let mut live: Vec<&str> = keep.iter().filter(|n| called.contains(*n)).map(String::as_str).collect();
        let mut reached: HashSet<&str> = live.iter().copied().collect();
        while let Some(n) = live.pop() {
            for leaf in &shapes[n].1 {
                if keep.contains(&leaf.callee) && reached.insert(&leaf.callee) {
                    live.push(&leaf.callee);
                }
            }
        }
        let tied = |n: &String| {
            let calls_kept = shapes[n].1.iter().all(|l| keep.contains(&l.callee) && shapes[&l.callee].0.ret == shapes[n].0.ret);
            let by_kept = shapes.iter().all(|(m, (_, leaves))| keep.contains(m) || leaves.iter().all(|l| l.callee != *n));
            calls_kept && by_kept
        };
        let next: HashSet<String> = keep.iter().filter(|n| reached.contains(n.as_str()) && tied(n)).cloned().collect();
        if next.len() == keep.len() {
            return next;
        }
        keep = next;
    }
}

pub(crate) fn answer_scalars_by_register(ir: &IrProgram) -> Option<IrProgram> {
    let mut copies: HashMap<&str, usize> = HashMap::new();
    for f in &ir.functions {
        *copies.entry(f.name.as_str()).or_default() += 1;
    }
    let worker_of = |name: &str| format!("__mp_answer_{name}");
    let shapes: HashMap<String, (Shape, Vec<Leaf>)> = ir
        .functions
        .iter()
        .filter(|f| copies[f.name.as_str()] == 1 && !copies.contains_key(worker_of(f.name.as_str()).as_str()))
        .filter_map(|f| Some((f.name.as_str().to_string(), shape_of(f)?)))
        .collect();
    if shapes.is_empty() || crate::fuel::program_has_regions(ir) {
        return None;
    }
    let sites = shapes.values().flat_map(|(_, leaves)| leaves.iter().map(|l| l.at)).collect();
    let mut seen = Mentions { shapes: &shapes, entry: true, sites, called: HashSet::new(), refused: HashSet::new() };
    for f in &ir.functions {
        seen.visit_expr(&f.body);
    }
    seen.entry = false;
    let elsewhere = ir.top_lets.iter().map(|t| &t.value).chain(
        ir.modules.iter().flat_map(|m| m.functions.iter().map(|f| &f.body).chain(m.top_lets.iter().map(|t| &t.value))),
    );
    for e in elsewhere {
        seen.visit_expr(e);
    }
    let keep = settled(&shapes, &seen.refused, &seen.called);
    if keep.is_empty() {
        return None;
    }
    let mut program = ir.clone();
    let mut registers: HashMap<Slot, VarId> = HashMap::new();
    let mut kept: HashMap<String, (Shape, Answer)> = HashMap::new();
    for f in ir.functions.iter().filter(|f| keep.contains(f.name.as_str())) {
        let name = f.name.as_str();
        let shape = shapes[name].0.clone();
        let registers =
            shape.slots.iter().map(|&s| *registers.entry(s).or_insert_with(|| declare_register(&mut program, s))).collect();
        let callee = if host_callable(f) { sym(&worker_of(name)) } else { f.name };
        kept.insert(name.to_string(), (shape, Answer { registers, callee }));
    }
    let sites = &mut Sites { kept: &kept };
    let mut workers = Vec::new();
    for f in &mut program.functions {
        sites.visit_expr_mut(&mut f.body);
        let Some((shape, answer)) = kept.get(f.name.as_str()) else { continue };
        if answer.callee == f.name {
            convert_callee(f, shape, answer, &kept);
            continue;
        }
        let adapter = adapter_of(f, shape, answer, &mut program.var_table);
        let mut worker = std::mem::replace(f, adapter);
        worker.name = answer.callee;
        worker.visibility = IrVisibility::Private;
        worker.def_id = None;
        worker.doc = None;
        convert_callee(&mut worker, shape, answer, &kept);
        workers.push(worker);
    }
    program.functions.extend(workers);
    Some(program)
}
