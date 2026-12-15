use super::*;
use almide_ir::visit::{walk_expr, walk_stmt, IrVisitor};

impl Lower<'_> {
    pub(super) fn take_overwritten_ref_mut(&self, stmt: &mut IrStmt) {
        let (id, field, value) = match &mut stmt.kind {
            IrStmtKind::Assign { var, value } => (*var, None, value),
            IrStmtKind::FieldAssign { target, field, value } => (*target, Some(*field), value),
            _ => return,
        };
        let place_ok = match self.params.iter().find(|p| p.var == id) {
            Some(param) => param.borrow == ParamBorrow::RefMut,
            None => field.is_some() && self.is_plain_local(id),
        };
        if !place_ok || !takeable(&value.ty) || !take_is_sound(value, id) {
            return;
        }
        TakeAt { id, field, done: false }.visit_expr_mut(value);
    }

    fn is_plain_local(&self, id: VarId) -> bool {
        self.ann.global(id).is_none() && !self.ann.is_shared_mut(&id)
            && !matches!(self.ann.get_var_storage(&id), almide_ir::annotations::VarStorage::RcCow)
            && !self.ann.always_clone_vars.contains(&id)
    }
}

fn takeable(ty: &Ty) -> bool {
    matches!(
        ty,
        Ty::String | Ty::Bytes
            | Ty::Applied(TypeConstructorId::List | TypeConstructorId::Set | TypeConstructorId::Map, _)
    )
}

fn take_is_sound(value: &IrExpr, id: VarId) -> bool {
    let mut scan = Scan { id, reads: 0, depth: 0, bad: false };
    scan.visit_expr(value);
    scan.reads == 1 && !scan.bad
}

struct Scan {
    id: VarId,
    reads: usize,
    depth: usize,
    bad: bool,
}

impl IrVisitor for Scan {
    fn visit_expr(&mut self, e: &IrExpr) {
        let (exits, nests) = match &e.kind {
            IrExprKind::Var { id } if *id == self.id => {
                self.reads += 1;
                (self.depth > 0, false)
            }
            IrExprKind::Try { .. } | IrExprKind::Unwrap { .. } | IrExprKind::ResultErr { .. }
            | IrExprKind::Break | IrExprKind::Continue => (true, false),
            IrExprKind::InlineRust { template: code, .. } | IrExprKind::RenderedCall { code } =>
                (code.contains('?') || code.contains("return"), false),
            IrExprKind::Lambda { .. } | IrExprKind::ForIn { .. }
            | IrExprKind::While { .. } | IrExprKind::Fan { .. } => (false, true),
            _ => (false, false),
        };
        self.bad |= exits;
        self.depth += usize::from(nests);
        walk_expr(self, e);
        self.depth -= usize::from(nests);
    }

    fn visit_stmt(&mut self, s: &IrStmt) {
        let target = match &s.kind {
            IrStmtKind::Assign { var: t, .. } | IrStmtKind::IndexAssign { target: t, .. }
            | IrStmtKind::MapInsert { target: t, .. } | IrStmtKind::FieldAssign { target: t, .. }
            | IrStmtKind::ListSwap { target: t, .. } | IrStmtKind::ListReverse { target: t, .. }
            | IrStmtKind::ListRotateLeft { target: t, .. } => Some(*t),
            IrStmtKind::ListCopySlice { dst, .. } => Some(*dst),
            _ => None,
        };
        self.bad |= target == Some(self.id) || matches!(s.kind, IrStmtKind::Guard { .. });
        walk_stmt(self, s);
    }
}

struct TakeAt {
    id: VarId,
    field: Option<Sym>,
    done: bool,
}

impl TakeAt {
    fn slot(&mut self, e: &mut IrExpr) -> bool {
        if self.done {
            return false;
        }
        if let IrExprKind::Clone { expr: inner } = &e.kind
            && self.is_place(inner)
        {
            let IrExprKind::Clone { expr: inner } = std::mem::replace(&mut e.kind, IrExprKind::Unit) else { unreachable!() };
            *e = *inner;
        }
        if !self.is_place(e) {
            return false;
        }
        let place = std::mem::replace(e, mk(IrExprKind::Unit, Ty::Unit, None));
        let (ty, span) = (place.ty.clone(), place.span);
        let template = if self.field.is_some() { "std::mem::take(&mut {p})" } else { "std::mem::take({p})" };
        *e = mk(IrExprKind::InlineRust { template: template.to_string(), args: vec![(sym("p"), place)] }, ty, span);
        self.done = true;
        true
    }

    fn is_place(&self, e: &IrExpr) -> bool {
        match (&e.kind, self.field) {
            (IrExprKind::Var { id }, None) => *id == self.id,
            (IrExprKind::Member { object, field }, Some(f)) => *field == f
                && matches!(object.kind, IrExprKind::Var { id } if id == self.id),
            _ => false,
        }
    }
}

impl IrMutVisitor for TakeAt {
    fn visit_expr_mut(&mut self, expr: &mut IrExpr) {
        if !self.done
            && let IrExprKind::RuntimeCall { symbol, args } = &mut expr.kind
            && let Some(twin) = crate::owned_source::owned_twin(symbol.as_str())
            && let Some(source) = args.first_mut()
        {
            let borrowed = matches!(&source.kind, IrExprKind::Borrow { expr: inner, mutable: false, .. } if self.is_place(inner));
            if borrowed {
                let IrExprKind::Borrow { expr: inner, .. } = std::mem::replace(&mut source.kind, IrExprKind::Unit) else { unreachable!() };
                *source = *inner;
            }
            if self.slot(source) {
                *symbol = sym(twin);
            }
        }
        match &mut expr.kind {
            IrExprKind::Call { args: xs, .. } | IrExprKind::TailCall { args: xs, .. }
            | IrExprKind::RuntimeCall { args: xs, .. } | IrExprKind::List { elements: xs }
            | IrExprKind::Tuple { elements: xs } => xs.iter_mut().for_each(|a| { self.slot(a); }),
            IrExprKind::Record { fields, .. } => fields.iter_mut().for_each(|(_, f)| { self.slot(f); }),
            IrExprKind::OptionSome { expr: e } | IrExprKind::ResultOk { expr: e } => { self.slot(e); }
            IrExprKind::BinOp { op: BinOp::ConcatStr | BinOp::ConcatList, left, right } => {
                self.slot(left);
                self.slot(right);
            }
            IrExprKind::IterChain { source, consume, .. } => {
                if self.slot(source) { *consume = true; }
            }
            _ => {}
        }
        if !self.done {
            walk_expr_mut(self, expr);
        }
    }
}
