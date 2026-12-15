use crate::*;
use almide_base::intern::{sym, Sym};
use almide_lang::types::Ty;

#[derive(Clone)]
pub(crate) enum Step {
    Field(Sym, Ty),
    Slot(usize, Ty),
}

pub(crate) enum ArgPlace {
    Path(VarId, Ty, Vec<Step>),
    None,
}

pub(crate) fn mut_arg_place(arg: &IrExpr) -> ArgPlace {
    let mut steps = Vec::new();
    let mut cur = arg;
    loop {
        match &cur.kind {
            IrExprKind::Var { id } => {
                steps.reverse();
                return ArgPlace::Path(*id, cur.ty.clone(), steps);
            }
            IrExprKind::Member { object, field } => {
                steps.push(Step::Field(*field, cur.ty.clone()));
                cur = object;
            }
            IrExprKind::TupleIndex { object, index } => {
                steps.push(Step::Slot(*index, cur.ty.clone()));
                cur = object;
            }
            _ => return ArgPlace::None,
        }
    }
}

fn node(kind: IrExprKind, ty: Ty) -> IrExpr {
    IrExpr { kind, ty, span: None, def_id: None }
}

pub(crate) fn writeback_stmts(place: &ArgPlace, value: IrExpr, vt: &mut VarTable, span: Option<Span>) -> Vec<IrStmt> {
    let ArgPlace::Path(root, root_ty, steps) = place else { return Vec::new() };
    let Some((last, inner)) = steps.split_last() else {
        return vec![IrStmt { kind: IrStmtKind::Assign { var: *root, value }, span }];
    };
    let mut stmts = Vec::new();
    let mut holders: Vec<(VarId, Ty)> = vec![(*root, root_ty.clone())];
    for step in inner {
        let (h, h_ty) = holders.last().cloned().expect("root holder");
        let read = step_read(h, &h_ty, step);
        let ty = read.ty.clone();
        let tmp = vt.alloc(sym("__mp_place"), ty.clone(), Mutability::Var, None);
        stmts.push(IrStmt { kind: IrStmtKind::Bind { var: tmp, mutability: Mutability::Var, ty: ty.clone(), value: read }, span });
        holders.push((tmp, ty));
    }
    let mut writes = vec![(holders.last().cloned().expect("holder"), last.clone(), value)];
    for (k, step) in inner.iter().enumerate().rev() {
        let (tmp, tmp_ty) = holders[k + 1].clone();
        writes.push((holders[k].clone(), step.clone(), node(IrExprKind::Var { id: tmp }, tmp_ty)));
    }
    for ((h, h_ty), step, v) in writes {
        match step_write(h, &h_ty, &step, v) {
            Some(kind) => stmts.push(IrStmt { kind, span }),
            None => return Vec::new(),
        }
    }
    stmts
}

fn step_read(h: VarId, h_ty: &Ty, step: &Step) -> IrExpr {
    let object = Box::new(node(IrExprKind::Var { id: h }, h_ty.clone()));
    match step {
        Step::Field(field, ty) => node(IrExprKind::Member { object, field: *field }, ty.clone()),
        Step::Slot(index, ty) => node(IrExprKind::TupleIndex { object, index: *index }, ty.clone()),
    }
}

fn step_write(h: VarId, h_ty: &Ty, step: &Step, v: IrExpr) -> Option<IrStmtKind> {
    match step {
        Step::Field(field, _) => Some(IrStmtKind::FieldAssign { target: h, field: *field, value: v }),
        Step::Slot(index, _) => {
            let Ty::Tuple(elems) = h_ty else { return None };
            let mut v = Some(v);
            let elements = elems
                .iter()
                .enumerate()
                .map(|(i, t)| match i == *index {
                    true => v.take().expect("one slot"),
                    false => step_read(h, h_ty, &Step::Slot(i, t.clone())),
                })
                .collect();
            Some(IrStmtKind::Assign { var: h, value: node(IrExprKind::Tuple { elements }, h_ty.clone()) })
        }
    }
}
