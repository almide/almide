use almide_base::intern::{sym, Sym};
use almide_ir::{
    substitute_var_in_expr, BinOp, CallTarget, IrExpr, IrExprKind, IrStmtKind, Mutability,
    VarId, VarTable,
};
use almide_lang::types::Ty;
use egg::{Id, RecExpr, Symbol as EggSym};

use crate::AlmideExpr;

/// Lifter for `IrExpr` → `RecExpr<AlmideExpr>`.
///
/// Stateful: accumulates opaque leaves in `slots` so that the caller
/// (or a future lower pass) can recover the original IrExpr fragments
/// referenced from the e-graph.
pub struct Bridge {
    slots: Vec<IrExpr>,
}

impl Bridge {
    pub fn new() -> Self {
        Self { slots: Vec::new() }
    }

    /// Opaque subtrees captured during lift, indexed by the `_slot_N`
    /// suffix embedded in their placeholder symbols.
    pub fn slots(&self) -> &[IrExpr] {
        &self.slots
    }

    /// Lift an `IrExpr` into an e-graph representation. Returns the
    /// full `RecExpr` plus the root id. Callers hand the `RecExpr`
    /// (plus `self.slots()`) to egg's `Runner`.
    ///
    /// Pre-processing: `let`-split chains of matrix ops are inlined
    /// into the trailing expression when every binding is used
    /// exactly once downstream. This lets equality saturation fuse
    /// patterns the imperative `MatrixFusionPass` would otherwise
    /// have to pick up via `fuse_let_split_chain`.
    pub fn lift(&mut self, expr: &IrExpr) -> (RecExpr<AlmideExpr>, Id) {
        let inlined = inline_let_split_matrix_chain(expr);
        let subject = inlined.as_ref().unwrap_or(expr);
        let mut rec = RecExpr::default();
        let root = self.lift_node(subject, &mut rec);
        (rec, root)
    }

    fn lift_node(&mut self, expr: &IrExpr, rec: &mut RecExpr<AlmideExpr>) -> Id {
        if let IrExprKind::BinOp { op, left, right } = &expr.kind {
            match op {
                BinOp::MulMatrix | BinOp::AddMatrix => {
                    let a = self.lift_node(left, rec);
                    let b = self.lift_node(right, rec);
                    let node = if *op == BinOp::MulMatrix { AlmideExpr::MatrixMul([a, b]) } else { AlmideExpr::MatrixAdd([a, b]) };
                    return rec.add(node);
                }
                BinOp::ScaleMatrix => {
                    let (m, s) = if is_matrix_ty(&left.ty) { (left, right) } else { (right, left) };
                    if s.ty == Ty::Float {
                        let m = self.lift_node(m, rec);
                        let s = self.lift_node(s, rec);
                        return rec.add(AlmideExpr::MatrixScale([m, s]));
                    }
                }
                _ => {}
            }
        }
        if let IrExprKind::Call { target, args, .. } = &expr.kind {
            if let CallTarget::Module { module, func, .. } = target {
                let m = module.as_str();
                let f = func.as_str();

                if m == "list" && f == "map" && args.len() == 2 {
                    let xs = self.lift_node(&args[0], rec);
                    let f_id = self.lift_lambda(&args[1], rec);
                    return rec.add(AlmideExpr::Map([xs, f_id]));
                }
                if m == "list" && f == "filter" && args.len() == 2 {
                    let xs = self.lift_node(&args[0], rec);
                    let p = self.lift_lambda(&args[1], rec);
                    return rec.add(AlmideExpr::Filter([xs, p]));
                }
                if m == "list" && f == "fold" && args.len() == 3 {
                    let xs = self.lift_node(&args[0], rec);
                    let init = self.lift_node(&args[1], rec);
                    let f_id = self.lift_lambda(&args[2], rec);
                    return rec.add(AlmideExpr::Fold([xs, init, f_id]));
                }
                if m == "list" && f == "flat_map" && args.len() == 2 {
                    let xs = self.lift_node(&args[0], rec);
                    let f_id = self.lift_lambda(&args[1], rec);
                    return rec.add(AlmideExpr::FlatMap([xs, f_id]));
                }
                if m == "list" && f == "filter_map" && args.len() == 2 {
                    let xs = self.lift_node(&args[0], rec);
                    let f_id = self.lift_lambda(&args[1], rec);
                    return rec.add(AlmideExpr::FilterMap([xs, f_id]));
                }

                if m == "matrix" {
                    if let Some(node) = self.lift_matrix(f, args, rec) {
                        return node;
                    }
                }
            }
        }
        self.opaque(expr, rec)
    }

    fn lift_matrix(
        &mut self,
        func: &str,
        args: &[IrExpr],
        rec: &mut RecExpr<AlmideExpr>,
    ) -> Option<Id> {
        match (func, args.len()) {
            ("__mul", 2) => {
                let a = self.lift_node(&args[0], rec);
                let b = self.lift_node(&args[1], rec);
                Some(rec.add(AlmideExpr::MatrixMul([a, b])))
            }
            ("__add", 2) => {
                let a = self.lift_node(&args[0], rec);
                let b = self.lift_node(&args[1], rec);
                Some(rec.add(AlmideExpr::MatrixAdd([a, b])))
            }
            ("scale", 2) => {
                let m = self.lift_node(&args[0], rec);
                let s = self.lift_node(&args[1], rec);
                Some(rec.add(AlmideExpr::MatrixScale([m, s])))
            }
            ("__mul_scaled", 3) => {
                let a = self.lift_node(&args[0], rec);
                let s = self.lift_node(&args[1], rec);
                let b = self.lift_node(&args[2], rec);
                Some(rec.add(AlmideExpr::MatrixMulScaled([a, s, b])))
            }
            _ => None,
        }
    }

    fn lift_lambda(&mut self, expr: &IrExpr, rec: &mut RecExpr<AlmideExpr>) -> Id {
        if is_identity_lambda(expr) {
            return rec.add(AlmideExpr::Symbol(EggSym::from("identity")));
        }
        let slot_id = self.opaque(expr, rec);
        rec.add(AlmideExpr::Lam([slot_id]))
    }

    fn opaque(&mut self, expr: &IrExpr, rec: &mut RecExpr<AlmideExpr>) -> Id {
        let idx = self.slots.len();
        self.slots.push(expr.clone());
        let name = format!("_slot_{}", idx);
        rec.add(AlmideExpr::Symbol(EggSym::from(name.as_str())))
    }
}

fn is_identity_lambda(expr: &IrExpr) -> bool {
    let IrExprKind::Lambda { params, body, .. } = &expr.kind else {
        return false;
    };
    let [(param_var, _)] = params.as_slice() else {
        return false;
    };
    matches!(&body.kind, IrExprKind::Var { id } if id == param_var)
}

/// Errors that can arise during `lower`.
#[derive(Debug)]
pub enum LowerError {
    /// A node appeared in a position where the lower pass cannot
    /// reconstruct a well-typed IrExpr (e.g. `compose` outside a
    /// lambda slot, an unknown bare symbol).
    UnexpectedNode(String),
    /// A `_slot_N` symbol referenced a slot index that is out of
    /// range for the bridge's slot table.
    SlotOutOfRange(usize),
    /// A slot expected to hold a unary lambda did not.
    NotUnaryLambda,
    /// The element type of a combinator's list argument could not be
    /// resolved from the IR; lowering cannot synthesize a well-typed
    /// lambda param.
    MissingElementType,
}

impl std::fmt::Display for LowerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnexpectedNode(msg) => write!(f, "unexpected node: {msg}"),
            Self::SlotOutOfRange(idx) => write!(f, "slot index {idx} out of range"),
            Self::NotUnaryLambda => write!(f, "slot is not a unary lambda"),
            Self::MissingElementType => write!(f, "could not resolve list element type"),
        }
    }
}

impl std::error::Error for LowerError {}

include!("bridge_lowering.rs");
include!("bridge_matrix_analysis.rs");
