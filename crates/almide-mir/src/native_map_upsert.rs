use almide_ir::{visit_mut::{walk_stmt_mut, IrMutVisitor}, *};
use almide_lang::{intern::sym, types::{Ty, TypeConstructorId as C}};
use std::collections::HashSet;

pub(crate) fn expand(ir: &mut IrProgram) {
    if almide_ir::meter_plan::program_has_regions(ir) { return; }
    let globals = ir.top_lets.iter().map(|t| t.var).collect();
    let mut pass = Upsert { fixed: globals, vars: &mut ir.var_table };
    for f in &mut ir.functions {
        let params: Vec<VarId> = f.params.iter().map(|p| p.var).collect();
        pass.fixed.extend(params.iter().copied());
        pass.visit_expr_mut(&mut f.body);
        for p in &params { pass.fixed.remove(p); }
    }
}

struct Upsert<'a> { fixed: HashSet<VarId>, vars: &'a mut VarTable }

impl IrMutVisitor for Upsert<'_> {
    fn visit_stmt_mut(&mut self, s: &mut IrStmt) {
        walk_stmt_mut(self, s);
        let IrStmtKind::MapInsert { target, key, value } = &s.kind else { return; };
        if let Some(call) = self.rewrite(*target, key, value) {
            s.kind = IrStmtKind::Assign { var: *target, value: call };
        }
    }
}

struct Site<'a> { map: VarId, key: VarId, fixed: &'a HashSet<VarId>, vars: &'a VarTable }

impl Upsert<'_> {
    fn rewrite(&mut self, map: VarId, key: &IrExpr, value: &IrExpr) -> Option<IrExpr> {
        let IrExprKind::Var { id: key_id } = key.kind else { return None; };
        let map_ty = self.vars.get(map).ty.clone();
        if self.fixed.contains(&map) || !admitted_map(&map_ty, &key.ty, &value.ty) { return None; }
        let site = Site { map, key: key_id, fixed: &self.fixed, vars: self.vars };
        let mut reads = 0;
        let init = site.body(value, None, &mut reads)?;
        if reads != 1 { return None; }
        let old = self.vars.alloc_fresh("upsert_old", value.ty.clone(), Mutability::Let, None);
        let site = Site { map, key: key_id, fixed: &self.fixed, vars: self.vars };
        let read = node(IrExprKind::Var { id: old }, value.ty.clone());
        let update = site.body(value, Some(&read), &mut reads)?;
        let closure = Ty::Fn { params: vec![value.ty.clone()], ret: Box::new(value.ty.clone()), is_effect: false };
        let lambda = node(IrExprKind::Lambda { params: vec![(old, value.ty.clone())], body: Box::new(update), lambda_id: None }, closure);
        let receiver = node(IrExprKind::Var { id: map }, map_ty.clone());
        let target = CallTarget::Module { module: sym("map"), func: sym("upsert"), def_id: None };
        Some(node(IrExprKind::Call { target, args: vec![receiver, key.clone(), init, lambda], type_args: Vec::new() }, map_ty))
    }
}

impl Site<'_> {
    fn body(&self, e: &IrExpr, read: Option<&IrExpr>, reads: &mut usize) -> Option<IrExpr> {
        let kind = match &e.kind {
            IrExprKind::UnwrapOr { expr, fallback } => {
                if !self.is_read(expr) { return None; }
                *reads += 1;
                return read.cloned().or_else(|| self.operand(fallback));
            }
            IrExprKind::BinOp { op, left, right } if total_bin(*op) => IrExprKind::BinOp {
                op: *op,
                left: Box::new(self.body(left, read, reads)?),
                right: Box::new(self.body(right, read, reads)?),
            },
            IrExprKind::UnOp { op, operand } if matches!(op, UnOp::NegInt | UnOp::NegFloat) => IrExprKind::UnOp {
                op: *op,
                operand: Box::new(self.body(operand, read, reads)?),
            },
            _ => return self.operand(e),
        };
        Some(IrExpr { kind, ty: e.ty.clone(), span: e.span, def_id: None })
    }

    fn is_read(&self, e: &IrExpr) -> bool {
        let IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } = &e.kind else { return false; };
        let [m, k] = args.as_slice() else { return false; };
        module.as_str() == "map" && func.as_str() == "get"
            && matches!(m.kind, IrExprKind::Var { id } if id == self.map)
            && matches!(k.kind, IrExprKind::Var { id } if id == self.key)
    }

    fn operand(&self, e: &IrExpr) -> Option<IrExpr> {
        let leaf = match &e.kind {
            IrExprKind::LitInt { .. } | IrExprKind::LitFloat { .. } => true,
            IrExprKind::Var { id } => *id != self.map && *id != self.key && !self.fixed.contains(id)
                && self.vars.get(*id).mutability == Mutability::Let,
            _ => false,
        };
        (leaf && matches!(e.ty, Ty::Int | Ty::Float)).then(|| e.clone())
    }
}

fn total_bin(op: BinOp) -> bool {
    matches!(op, BinOp::AddInt | BinOp::SubInt | BinOp::MulInt
        | BinOp::AddFloat | BinOp::SubFloat | BinOp::MulFloat | BinOp::DivFloat)
}

fn admitted_map(map: &Ty, key: &Ty, value: &Ty) -> bool {
    let Ty::Applied(C::Map, args) = map else { return false; };
    let [k, v] = args.as_slice() else { return false; };
    k == key && v == value && matches!(k, Ty::String | Ty::Int) && matches!(v, Ty::Int | Ty::Float)
}

fn node(kind: IrExprKind, ty: Ty) -> IrExpr {
    IrExpr { kind, ty, span: None, def_id: None }
}
