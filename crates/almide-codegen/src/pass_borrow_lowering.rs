use std::collections::{HashMap, HashSet};
use almide_base::intern::{sym, Sym};
use almide_ir::*;
use almide_ir::annotations::CodegenAnnotations;
use almide_ir::top_let_storage::TopLetStorage;
use almide_ir::visit_mut::{walk_expr_mut, walk_stmt_mut, IrMutVisitor};
use almide_lang::types::{Ty, TypeConstructorId};
use super::pass::{NanoPass, PassResult, Target};

#[path = "pass_borrow_lowering_take.rs"]
mod take;
#[path = "pass_borrow_lowering_match.rs"]
mod ref_mut_match;
#[path = "pass_borrow_lowering_capture.rs"]
mod capture;

#[derive(Debug)]
pub struct BorrowLoweringPass;

impl NanoPass for BorrowLoweringPass {
    fn name(&self) -> &str { "BorrowLowering" }

    fn targets(&self) -> Option<Vec<Target>> {
        Some(vec![Target::Rust])
    }

    fn depends_on(&self) -> Vec<&'static str> {
        vec!["CloneInsertion", "TailCallOpt", "SharedCellBorrow", "VarStorage", "IrLinkFlatten", "TopLetStorage"]
    }

    fn run(&self, mut program: IrProgram, _target: Target) -> PassResult {
        let mut param_borrows: HashMap<VarId, ParamBorrow> = HashMap::new();
        let mut ref_binders: HashSet<VarId> = HashSet::new();
        let ir_fns: HashSet<Sym> = program.functions.iter()
            .chain(program.modules.iter().flat_map(|m| m.functions.iter()))
            .filter(|f| !f.attrs.iter().any(|a| matches!(a.name.as_str(), "inline_rust" | "wasm_intrinsic" | "intrinsic")))
            .map(|f| match &f.module_origin {
                Some(origin) => sym(&super::walker::module_fn_symbol(f.name.as_str(), origin)),
                None => f.name,
            })
            .collect();
        let IrProgram { functions, modules, codegen_annotations, var_table, .. } = &mut program;
        let module_fns = modules.iter_mut().flat_map(|m| m.functions.iter_mut());
        for func in functions.iter_mut().chain(module_fns) {
            for p in &func.params {
                param_borrows.insert(p.var, p.borrow);
            }
            let matched_by_reference = ref_mut_match::params_matched_by_reference(func, codegen_annotations);
            let mut lower = Lower { params: &func.params, ann: codegen_annotations, vt: var_table, ir_fns: &ir_fns, counting_binders: HashSet::new(), ref_binders: HashSet::new(), places_by_ref: HashSet::new(), matched_by_reference };
            lower.visit_expr_mut(&mut func.body);
            lower.own_consumed_ref_mut(body_tail(&mut func.body));
            ref_binders.extend(lower.ref_binders);
        }
        let top_lets = program.top_lets.iter_mut()
            .chain(program.modules.iter_mut().flat_map(|m| m.top_lets.iter_mut()));
        for tl in top_lets {
            let mut lower = Lower { params: &[], ann: &program.codegen_annotations, vt: &mut program.var_table, ir_fns: &ir_fns, counting_binders: HashSet::new(), ref_binders: HashSet::new(), places_by_ref: HashSet::new(), matched_by_reference: HashSet::new() };
            lower.visit_expr_mut(&mut tl.value);
            ref_binders.extend(lower.ref_binders);
        }
        let mut guard_reads = GuardReads::default();
        let bodies = program.functions.iter().map(|f| &f.body)
            .chain(program.top_lets.iter().map(|tl| &tl.value))
            .chain(program.modules.iter().flat_map(|m| m.functions.iter().map(|f| &f.body)
                .chain(m.top_lets.iter().map(|tl| &tl.value))));
        for body in bodies {
            almide_ir::visit::IrVisitor::visit_expr(&mut guard_reads, body);
        }
        let codegen_annotations = &mut program.codegen_annotations;
        codegen_annotations.param_borrows = param_borrows;
        codegen_annotations.ref_binders = ref_binders;
        codegen_annotations.guard_read_vars = guard_reads.0;
        PassResult { program, changed: true }
    }
}

#[derive(Default)]
struct GuardReads(HashSet<VarId>);

impl almide_ir::visit::IrVisitor for GuardReads {
    fn visit_expr(&mut self, expr: &IrExpr) {
        if let IrExprKind::Match { arms, .. } = &expr.kind {
            for guard in arms.iter().filter_map(|a| a.guard.as_ref()) {
                self.0.extend(almide_ir::free_vars::free_vars(guard, &HashSet::new()));
            }
        }
        almide_ir::visit::walk_expr(self, expr);
    }
}

struct Lower<'a> {
    params: &'a [IrParam],
    ann: &'a CodegenAnnotations,
    vt: &'a mut VarTable,
    ir_fns: &'a HashSet<Sym>,
    counting_binders: HashSet<VarId>,
    ref_binders: HashSet<VarId>,
    places_by_ref: HashSet<VarId>,
    matched_by_reference: HashSet<VarId>,
}

fn pattern_binders(p: &IrPattern, out: &mut Vec<VarId>) {
    match p {
        IrPattern::Wildcard | IrPattern::Literal { .. } | IrPattern::None => {}
        IrPattern::Bind { var, .. } => out.push(*var),
        IrPattern::As { var, inner, .. } => { out.push(*var); pattern_binders(inner, out); }
        IrPattern::Some { inner } | IrPattern::Ok { inner } | IrPattern::Err { inner } => pattern_binders(inner, out),
        IrPattern::Constructor { args, .. } => args.iter().for_each(|a| pattern_binders(a, out)),
        IrPattern::Tuple { elements } => elements.iter().for_each(|e| pattern_binders(e, out)),
        IrPattern::List { elements, rest } => {
            elements.iter().for_each(|e| pattern_binders(e, out));
            if let Some(r) = rest { pattern_binders(r, out); }
        }
        IrPattern::RecordPattern { fields, .. } => {
            for f in fields { if let Some(p) = &f.pattern { pattern_binders(p, out); } }
        }
    }
}

fn param_mode(params: &[IrParam], id: VarId) -> Option<ParamBorrow> {
    params.iter().find(|p| p.var == id).map(|p| p.borrow)
}

fn is_ref_param(params: &[IrParam], id: VarId) -> bool {
    matches!(param_mode(params, id), Some(ParamBorrow::Ref | ParamBorrow::RefSlice | ParamBorrow::RefStr))
}

fn is_ref_mut_param(params: &[IrParam], id: VarId) -> bool {
    matches!(param_mode(params, id), Some(ParamBorrow::RefMut))
}

fn is_copy_scalar(ty: &Ty) -> bool {
    matches!(ty,
        Ty::Int | Ty::Float | Ty::Bool
        | Ty::Int8 | Ty::Int16 | Ty::Int32 | Ty::Int64
        | Ty::UInt8 | Ty::UInt16 | Ty::UInt32 | Ty::UInt64
        | Ty::Float32 | Ty::Float64)
}

fn var_id(e: &IrExpr) -> Option<VarId> {
    match &e.kind {
        IrExprKind::Var { id } => Some(*id),
        _ => None,
    }
}

fn body_tail(e: &mut IrExpr) -> &mut IrExpr {
    if matches!(e.kind, IrExprKind::Block { expr: Some(_), .. }) {
        let IrExprKind::Block { expr: Some(tail), .. } = &mut e.kind else { unreachable!() };
        return body_tail(tail);
    }
    e
}

fn mk(kind: IrExprKind, ty: Ty, span: Option<almide_base::span::Span>) -> IrExpr {
    IrExpr { kind, ty, span, def_id: None }
}

fn method_call(receiver: IrExpr, method: &str, ty: Ty) -> IrExpr {
    let span = receiver.span;
    mk(IrExprKind::Call {
        target: CallTarget::Method { object: Box::new(receiver), method: sym(method) },
        args: vec![],
        type_args: vec![],
    }, ty, span)
}

fn owned_read(p: IrExpr) -> IrExpr {
    let ty = p.ty.clone();
    match &ty {
        Ty::String => method_call(p, "to_string", ty),
        Ty::Applied(TypeConstructorId::List, _) => {
            let span = p.span;
            mk(IrExprKind::ToVec { expr: Box::new(p) }, ty, span)
        }
        _ => {
            let span = p.span;
            mk(IrExprKind::Clone { expr: Box::new(p) }, ty, span)
        }
    }
}

fn place_root(e: &IrExpr) -> Option<VarId> {
    match &e.kind {
        IrExprKind::Var { id } => Some(*id),
        IrExprKind::Member { object, .. } | IrExprKind::TupleIndex { object, .. }
        | IrExprKind::Borrow { expr: object, mutable: false, .. } => place_root(object),
        _ => None,
    }
}

fn propagating_rc_cow_value(e: &IrExpr) -> bool {
    let rc_cow = matches!(e.ty, Ty::Bytes | Ty::Matrix | Ty::Applied(TypeConstructorId::Matrix, _));
    rc_cow && match &e.kind {
        IrExprKind::If { .. } | IrExprKind::Match { .. } | IrExprKind::Block { .. } | IrExprKind::UnwrapOr { .. } => true,
        IrExprKind::Try { expr } | IrExprKind::Unwrap { expr } => {
            matches!(expr.kind, IrExprKind::If { .. } | IrExprKind::Match { .. } | IrExprKind::Block { .. })
        }
        IrExprKind::InlineRust { template, .. } => template_renders_as_block(template.as_str()),
        _ => false,
    }
}

fn template_renders_as_block(template: &str) -> bool {
    let t = template.trim();
    let mut chars = t.chars();
    if chars.next() != Some('{') || !chars.next().is_some_and(char::is_whitespace) {
        return false;
    }
    let mut depth = 0usize;
    for (i, c) in t.char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return i + 1 == t.len();
                }
            }
            _ => {}
        }
    }
    false
}

fn is_temporary(e: &IrExpr) -> bool {
    match &e.kind {
        IrExprKind::RuntimeCall { symbol, .. } => !symbol.as_str().ends_with('!'),
        IrExprKind::Call { .. } | IrExprKind::List { .. } => true,
        IrExprKind::IterChain { collector, .. } => matches!(collector, IterCollector::Collect),
        _ => false,
    }
}

fn ends_in_bare_lambda(e: &IrExpr) -> bool {
    match &e.kind {
        IrExprKind::Block { expr: Some(tail), .. } => matches!(tail.kind, IrExprKind::Lambda { .. }) || ends_in_bare_lambda(tail),
        _ => false,
    }
}

fn borrows_a_place(e: &IrExpr) -> bool {
    matches!(&e.kind, IrExprKind::Borrow { expr, as_str: false, mutable: false }
        if matches!(expr.kind, IrExprKind::IndexAccess { .. } | IrExprKind::Member { .. } | IrExprKind::TupleIndex { .. }))
}

fn field_ref_twin(symbol: Sym) -> Option<&'static str> {
    match symbol.as_str() {
        "almide_rt_value_field" => Some("almide_rt_value_field_ref"),
        "almide_rt_value_field_at" => Some("almide_rt_value_field_ref_at"),
        _ => None,
    }
}

impl Lower<'_> {
    fn lower_borrow(&self, expr: &mut IrExpr) {
        let IrExprKind::Borrow { expr: inner, as_str, mutable } = &mut expr.kind else { return };
        let (as_str, mutable) = (*as_str, *mutable);
        if let Some(id) = var_id(inner)
            && ((!as_str && !mutable && is_ref_param(self.params, id))
                || (mutable && is_ref_mut_param(self.params, id)))
        {
            expr.kind = std::mem::replace(&mut inner.kind, IrExprKind::Unit);
            return;
        }
        if !as_str && !mutable
            && matches!(inner.ty, Ty::Fn { .. })
            && !matches!(inner.kind, IrExprKind::Lambda { .. } | IrExprKind::FnRef { .. } | IrExprKind::Deref { .. })
            && !ends_in_bare_lambda(inner)
        {
            let value = std::mem::replace(inner.as_mut(), mk(IrExprKind::Unit, Ty::Unit, None));
            let ty = value.ty.clone();
            let span = value.span;
            let through_ref = var_id(&value).is_some_and(|id| self.binds_fn_handle_by_ref(id));
            let mut callable = mk(IrExprKind::Deref { expr: Box::new(value) }, ty.clone(), span);
            if through_ref {
                callable = mk(IrExprKind::Deref { expr: Box::new(callable) }, ty, span);
            }
            *inner.as_mut() = callable;
            return;
        }
        if !as_str && !mutable
            && let Some(id) = var_id(inner)
            && ((self.ann.borrowed_loop_vars.contains(&id) && param_mode(self.params, id).is_none() && !self.counting_binders.contains(&id))
                || self.ref_binders.contains(&id)
                || self.places_by_ref.contains(&id))
        {
            expr.kind = std::mem::replace(&mut inner.kind, IrExprKind::Unit);
            return;
        }
        if as_str && !mutable
            && let Some(id) = var_id(inner)
            && (self.ann.borrowed_loop_vars.contains(&id) || self.ref_binders.contains(&id))
        {
            let receiver = std::mem::replace(inner.as_mut(), mk(IrExprKind::Unit, Ty::Unit, None));
            *expr = method_call(receiver, "as_str", expr.ty.clone());
            return;
        }
        if !mutable
            && let IrExprKind::IndexAccess { object, index } = &inner.kind
            && let Some(root) = place_root(object)
            && self.ann.global(root).is_none()
            && !self.ann.is_shared_mut(&root)
            && super::pass_clone_projection::borrowable_index(index)
        {
            let IrExprKind::IndexAccess { object, index } = std::mem::replace(&mut inner.kind, IrExprKind::Unit) else { unreachable!() };
            expr.kind = IrExprKind::RuntimeCall { symbol: sym("almide_index_ref!"), args: vec![*object, *index] };
            return;
        }
        if mutable || as_str {
            return;
        }
        if let IrExprKind::Try { expr: tried } = &mut inner.kind
            && let IrExprKind::RuntimeCall { symbol, .. } = &mut tried.kind
            && let Some(twin) = field_ref_twin(*symbol)
        {
            *symbol = sym(twin);
            expr.kind = std::mem::replace(&mut inner.kind, IrExprKind::Unit);
            return;
        }
        if propagating_rc_cow_value(inner) {
            let value = std::mem::replace(inner.as_mut(), mk(IrExprKind::Unit, Ty::Unit, None));
            let ty = value.ty.clone();
            let span = value.span;
            *inner.as_mut() = mk(IrExprKind::Deref { expr: Box::new(value) }, ty, span);
        }
    }

    fn keep_rc_cow_args(&self, expr: &mut IrExpr) {
        let args = match &mut expr.kind {
            IrExprKind::Call { target: CallTarget::Named { name }, args, .. }
            | IrExprKind::TailCall { target: CallTarget::Named { name }, args } if self.ir_fns.contains(name) => args,
            IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. }
            | IrExprKind::TailCall { target: CallTarget::Module { module, func, .. }, args }
                if self.ir_fns.contains(&sym(&super::walker::module_fn_symbol(func.as_str(), &almide_base::names::module_ident(module.as_str())))) => args,
            IrExprKind::RuntimeCall { symbol, args } if self.ir_fns.contains(symbol) => args,
            _ => return,
        };
        for arg in args {
            if let IrExprKind::Borrow { expr: inner, as_str: false, mutable: false } = &mut arg.kind
                && let IrExprKind::Deref { expr: value } = &mut inner.kind
                && propagating_rc_cow_value(value)
            {
                let value = std::mem::replace(value.as_mut(), mk(IrExprKind::Unit, Ty::Unit, None));
                **inner = value;
            }
        }
    }

    fn lower_scalar_ref_read(&self, expr: &mut IrExpr) {
        let IrExprKind::Var { id } = &expr.kind else { return };
        if !(is_ref_mut_param(self.params, *id) || self.ref_binders.contains(id)) || !is_copy_scalar(&expr.ty) {
            return;
        }
        let var = std::mem::replace(expr, mk(IrExprKind::Unit, Ty::Unit, None));
        let ty = var.ty.clone();
        let span = var.span;
        *expr = mk(IrExprKind::Deref { expr: Box::new(var) }, ty, span);
    }

    fn lower_ref_box_clone(&self, expr: &mut IrExpr) {
        let IrExprKind::Deref { expr: inner } = &expr.kind else { return };
        let IrExprKind::Clone { expr: var } = &inner.kind else { return };
        let Some(id) = var_id(var) else { return };
        if !self.ref_binders.contains(&id) || !self.ann.box_binders.contains(&id) || is_copy_scalar(&expr.ty) {
            return;
        }
        let ty = expr.ty.clone();
        let span = expr.span;
        let IrExprKind::Deref { expr: inner } = std::mem::replace(&mut expr.kind, IrExprKind::Unit) else { unreachable!() };
        let IrExprKind::Clone { expr: var } = inner.kind else { unreachable!() };
        let place = mk(IrExprKind::Deref { expr: var }, ty.clone(), span);
        *expr = owned_read(mk(IrExprKind::Deref { expr: Box::new(place) }, ty, span));
    }

    fn lower_clone(&self, expr: &mut IrExpr) {
        let IrExprKind::Clone { expr: inner } = &mut expr.kind else { return };
        if let Some(id) = var_id(inner)
            && is_ref_param(self.params, id)
            && matches!(inner.ty, Ty::String | Ty::Applied(TypeConstructorId::List, _))
        {
            let receiver = std::mem::replace(inner.as_mut(), mk(IrExprKind::Unit, Ty::Unit, None));
            *expr = owned_read(receiver);
            return;
        }
        if let Some(id) = var_id(inner)
            && (is_ref_param(self.params, id) || self.ann.scope_closure_binders.contains(&id))
            && matches!(inner.ty, Ty::Fn { .. })
        {
            let value = std::mem::replace(inner.as_mut(), mk(IrExprKind::Unit, Ty::Unit, None));
            *expr = value;
        }
    }

    fn lower_spread(&self, expr: &mut IrExpr) {
        let IrExprKind::SpreadRecord { base, .. } = &mut expr.kind else { return };
        let Some(id) = var_id(base) else { return };
        let needs_clone = is_ref_param(self.params, id)
            || is_ref_mut_param(self.params, id)
            || self.ann.global_alias.contains_key(&id)
            || matches!(self.ann.global(id).map(|g| g.storage), Some(TopLetStorage::Lazy { .. }));
        if needs_clone {
            let value = std::mem::replace(base.as_mut(), mk(IrExprKind::Unit, Ty::Unit, None));
            let ty = value.ty.clone();
            let span = value.span;
            *base.as_mut() = mk(IrExprKind::Clone { expr: Box::new(value) }, ty, span);
        }
    }

    fn lower_compare(&self, expr: &mut IrExpr) {
        let IrExprKind::BinOp { op: BinOp::Eq | BinOp::Neq, left, right } = &mut expr.kind else { return };
        for side in [&mut *left, &mut *right] {
            if let IrExprKind::Deref { expr: inner } = &side.kind
                && let Some(id) = var_id(inner)
                && self.ref_binders.contains(&id)
                && self.ann.box_binders.contains(&id)
                && !is_copy_scalar(&side.ty)
            {
                let value = std::mem::replace(side.as_mut(), mk(IrExprKind::Unit, Ty::Unit, None));
                let ty = value.ty.clone();
                let span = value.span;
                *side.as_mut() = mk(IrExprKind::Deref { expr: Box::new(value) }, ty, span);
            }
        }
        let is_ref = |e: &IrExpr| var_id(e).is_some_and(|id| {
            matches!(param_mode(self.params, id), Some(ParamBorrow::Ref | ParamBorrow::RefSlice))
                || ((self.ref_binders.contains(&id) || is_ref_mut_param(self.params, id)) && !is_copy_scalar(&e.ty))
        });
        let (l, r) = (is_ref(left), is_ref(right));
        let deref = |side: &mut IrExpr| {
            let value = std::mem::replace(side, mk(IrExprKind::Unit, Ty::Unit, None));
            let (ty, span) = (value.ty.clone(), value.span);
            *side = mk(IrExprKind::Deref { expr: Box::new(value) }, ty, span);
        };
        if l == r {
            let mode = |e: &IrExpr| var_id(e).and_then(|id| param_mode(self.params, id));
            let (list, slice) = match (mode(left), mode(right)) {
                (Some(ParamBorrow::RefMut), Some(ParamBorrow::RefSlice)) => (left, right),
                (Some(ParamBorrow::RefSlice), Some(ParamBorrow::RefMut)) => (right, left),
                _ => return,
            };
            deref(list);
            deref(list);
            deref(slice);
            return;
        }
        deref(if l { left } else { right });
    }

    fn lower_map_access(&self, expr: &mut IrExpr) {
        let IrExprKind::MapAccess { key, .. } = &mut expr.kind else { return };
        if let Some(id) = var_id(key)
            && is_ref_param(self.params, id)
            && matches!(key.ty, Ty::String)
        {
            let receiver = std::mem::replace(key.as_mut(), mk(IrExprKind::Unit, Ty::Unit, None));
            *key.as_mut() = method_call(receiver, "to_string", Ty::String);
        }
    }

    fn lower_stored_value(&self, value: &mut IrExpr) {
        let id = match &value.kind {
            IrExprKind::Var { id } => *id,
            IrExprKind::Clone { expr } => match var_id(expr) { Some(id) => id, None => return },
            _ => return,
        };
        let owns_first = is_ref_param(self.params, id)
            || ((is_ref_mut_param(self.params, id) || self.ref_binders.contains(&id)) && !is_copy_scalar(&value.ty));
        if !owns_first {
            return;
        }
        let ty = value.ty.clone();
        let span = value.span;
        *value = owned_read(mk(IrExprKind::Var { id }, ty, span));
    }

    fn own_consumed_ref_mut(&self, e: &mut IrExpr) {
        let branches: Vec<&mut IrExpr> = match &mut e.kind {
            IrExprKind::If { then, else_, .. } => vec![then.as_mut(), else_.as_mut()],
            IrExprKind::Match { arms, .. } => arms.iter_mut().map(|a| &mut a.body).collect(),
            IrExprKind::Block { expr: Some(tail), .. } => vec![tail.as_mut()],
            _ => Vec::new(),
        };
        if !branches.is_empty() {
            return branches.into_iter().for_each(|b| self.own_consumed_ref_mut(b));
        }
        if let IrExprKind::Deref { expr: inner } = &e.kind
            && var_id(inner).is_some_and(|id| self.ref_binders.contains(&id))
            && !is_copy_scalar(&e.ty)
        {
            let ty = e.ty.clone();
            let span = e.span;
            let place = std::mem::replace(e, mk(IrExprKind::Unit, Ty::Unit, None));
            *e = owned_read(mk(IrExprKind::Deref { expr: Box::new(place) }, ty, span));
            return;
        }
        let Some(id) = var_id(e) else { return };
        if !(is_ref_mut_param(self.params, id) || self.ref_binders.contains(&id)) || is_copy_scalar(&e.ty) {
            return;
        }
        let ty = e.ty.clone();
        let span = e.span;
        *e = owned_read(mk(IrExprKind::Var { id }, ty, span));
    }

    fn lower_either_way_source(&self, expr: &mut IrExpr) {
        let IrExprKind::RuntimeCall { symbol, args } = &mut expr.kind else { return };
        let Some(twin) = crate::owned_source::owned_twin(symbol.as_str()) else { return };
        let Some(source) = args.first_mut() else { return };
        match &source.kind {
            IrExprKind::Var { id } if self.stays_borrowed(*id) => {
                let value = std::mem::replace(source, mk(IrExprKind::Unit, Ty::Unit, None));
                let (ty, span) = (value.ty.clone(), value.span);
                let as_str = ty == Ty::String;
                *source = mk(IrExprKind::Borrow { expr: Box::new(value), as_str, mutable: false }, ty, span);
            }
            IrExprKind::Var { .. } => *symbol = sym(twin),
            IrExprKind::Borrow { expr: inner, mutable: false, .. } if is_temporary(inner) => {
                let IrExprKind::Borrow { expr: inner, .. } = std::mem::replace(&mut source.kind, IrExprKind::Unit) else { unreachable!() };
                *source = *inner;
                *symbol = sym(twin);
            }
            _ => {}
        }
    }

    fn binds_fn_handle_by_ref(&self, id: VarId) -> bool {
        is_ref_mut_param(self.params, id)
            || self.ref_binders.contains(&id)
            || (self.ann.borrowed_loop_vars.contains(&id) && param_mode(self.params, id).is_none())
    }

    fn stays_borrowed(&self, id: VarId) -> bool {
        is_ref_param(self.params, id)
            || is_ref_mut_param(self.params, id)
            || self.ref_binders.contains(&id)
            || self.ann.borrowed_loop_vars.contains(&id)
            || self.ann.global(id).is_some()
            || self.ann.is_shared_mut(&id)
            || self.ann.is_rc_cow(&id)
    }

    fn lower_consumers(&self, expr: &mut IrExpr) {
        let slots: Vec<&mut IrExpr> = match &mut expr.kind {
            IrExprKind::Call { args, .. } | IrExprKind::TailCall { args, .. }
            | IrExprKind::RuntimeCall { args, .. } => args.iter_mut().collect(),
            IrExprKind::IterChain { source, consume: true, .. } => vec![source.as_mut()],
            IrExprKind::OptionSome { expr: e } | IrExprKind::ResultOk { expr: e }
            | IrExprKind::ResultErr { expr: e } => vec![e.as_mut()],
            IrExprKind::UnwrapOr { expr: e, fallback } => vec![e.as_mut(), fallback.as_mut()],
            IrExprKind::Unwrap { expr: e } | IrExprKind::Try { expr: e } | IrExprKind::ToOption { expr: e } => vec![e.as_mut()],
            IrExprKind::ForIn { iterable, .. } if !matches!(iterable.ty, Ty::Applied(TypeConstructorId::List, _)) => vec![iterable.as_mut()],
            IrExprKind::MapLiteral { entries } => entries.iter_mut().flat_map(|(k, v)| [k, v]).collect(),
            IrExprKind::Record { fields, .. } => fields.iter_mut().map(|(_, f)| f).collect(),
            IrExprKind::Lambda { body, .. } => vec![body.as_mut()],
            IrExprKind::List { elements } | IrExprKind::Tuple { elements } => elements.iter_mut().collect(),
            IrExprKind::BinOp { op: BinOp::ConcatStr | BinOp::ConcatList, left, right } => {
                vec![left.as_mut(), right.as_mut()]
            }
            _ => Vec::new(),
        };
        for slot in slots { self.own_consumed_ref_mut(slot); }
    }
}

impl IrMutVisitor for Lower<'_> {
    fn visit_expr_mut(&mut self, expr: &mut IrExpr) {
        if let IrExprKind::ForIn { var, iterable, .. } = &expr.kind
            && let Some(head) = var_id(iterable)
            && self.ann.range_counting_vars.contains(&head)
        {
            self.counting_binders.insert(*var);
        }
        self.lower_either_way_source(expr);
        self.lower_consumers(expr);
        self.lower_ref_mut_subject(expr);
        if let IrExprKind::Match { subject, arms } = &mut expr.kind {
            let root = match &subject.kind {
                IrExprKind::Var { id } => Some(*id),
                IrExprKind::Borrow { expr: inner, .. } | IrExprKind::Deref { expr: inner } => var_id(inner),
                _ => None,
            };
            if let Some(id) = root
                && (matches!(param_mode(self.params, id), Some(ParamBorrow::Ref)) || self.ref_binders.contains(&id))
            {
                if matches!(subject.kind, IrExprKind::Deref { .. }) && self.ref_binders.contains(&id) {
                    let ty = subject.ty.clone();
                    let span = subject.span;
                    let inner = std::mem::replace(subject.as_mut(), mk(IrExprKind::Unit, Ty::Unit, None));
                    let deref2 = mk(IrExprKind::Deref { expr: Box::new(inner) }, ty.clone(), span);
                    **subject = mk(IrExprKind::Borrow { expr: Box::new(deref2), as_str: false, mutable: false }, ty, span);
                }
                self.ref_binders.insert(id);
                if !crate::pass_match_subject::matches_through_str_view(&subject.ty, arms) {
                    let mut bound = Vec::new();
                    for arm in arms.iter() { pattern_binders(&arm.pattern, &mut bound); }
                    self.ref_binders.extend(bound);
                }
            }
            if crate::pass_clone_projection::is_borrowed_head(subject) {
                let mut bound = Vec::new();
                for arm in arms.iter() { pattern_binders(&arm.pattern, &mut bound); }
                self.ref_binders.extend(bound);
            }
        }
        self.copy_out_ref_captures(expr);
        walk_expr_mut(self, expr);
        match &expr.kind {
            IrExprKind::Var { .. } => self.lower_scalar_ref_read(expr),
            IrExprKind::Borrow { .. } => self.lower_borrow(expr),
            IrExprKind::Clone { .. } => self.lower_clone(expr),
            IrExprKind::Deref { .. } => self.lower_ref_box_clone(expr),
            IrExprKind::SpreadRecord { .. } => self.lower_spread(expr),
            IrExprKind::BinOp { .. } => self.lower_compare(expr),
            IrExprKind::MapAccess { .. } => self.lower_map_access(expr),
            _ => {}
        }
        self.keep_rc_cow_args(expr);
    }

    fn visit_stmt_mut(&mut self, stmt: &mut IrStmt) {
        self.take_overwritten_ref_mut(stmt);
        self.own_destructured_ref_mut(stmt);
        if let IrStmtKind::BindDestructure { pattern, value } = &stmt.kind
            && let Some(id) = (match &value.kind {
                IrExprKind::Borrow { expr: inner, .. } => var_id(inner),
                _ => var_id(value),
            })
            && (matches!(param_mode(self.params, id), Some(ParamBorrow::Ref)) || self.ref_binders.contains(&id))
        {
            let mut bound = Vec::new();
            pattern_binders(pattern, &mut bound);
            self.ref_binders.insert(id);
            self.ref_binders.extend(bound);
        }
        if let IrStmtKind::Bind { var, value, .. } = &stmt.kind
            && borrows_a_place(value)
        {
            self.places_by_ref.insert(*var);
        }
        match &mut stmt.kind {
            IrStmtKind::Bind { value, .. } | IrStmtKind::Assign { value, .. }
            | IrStmtKind::FieldAssign { value, .. } | IrStmtKind::IndexAssign { value, .. } => {
                self.lower_stored_value(value);
                self.own_consumed_ref_mut(value);
            }
            IrStmtKind::MapInsert { key, value, .. } => {
                self.lower_stored_value(key);
                self.own_consumed_ref_mut(key);
                self.lower_stored_value(value);
                self.own_consumed_ref_mut(value);
            }
            _ => {}
        }
        walk_stmt_mut(self, stmt);
    }
}
