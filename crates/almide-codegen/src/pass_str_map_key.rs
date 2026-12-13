use almide_base::intern::sym;
use almide_ir::*;
use almide_ir::visit_mut::{walk_expr_mut, IrMutVisitor};
use almide_lang::types::Ty;
use super::pass::{NanoPass, PassResult, Target};

#[derive(Debug)]
pub struct StrMapKeyPass;

impl NanoPass for StrMapKeyPass {
    fn name(&self) -> &str { "StrMapKey" }
    fn targets(&self) -> Option<Vec<Target>> { Some(vec![Target::Rust]) }
    fn depends_on(&self) -> Vec<&'static str> { vec!["BorrowLowering", "SliceBinders"] }

    fn run(&self, mut program: IrProgram, _target: Target) -> PassResult {
        let mut v = Rewriter { changed: false };
        for func in &mut program.functions {
            v.visit_expr_mut(&mut func.body);
        }
        for tl in &mut program.top_lets {
            v.visit_expr_mut(&mut tl.value);
        }
        for module in &mut program.modules {
            for func in &mut module.functions {
                v.visit_expr_mut(&mut func.body);
            }
            for tl in &mut module.top_lets {
                v.visit_expr_mut(&mut tl.value);
            }
        }
        PassResult { program, changed: v.changed }
    }
}

fn str_key_twin(symbol: &str) -> Option<&'static str> {
    match symbol {
        "almide_rt_map_set" => Some("almide_rt_map_set_str"),
        "almide_rt_map_upsert_fn" => Some("almide_rt_map_upsert_str_fn"),
        _ => None,
    }
}

fn owned_copy_of_var(e: &IrExpr) -> Option<&IrExpr> {
    let IrExprKind::Call { target: CallTarget::Method { object, method }, args, .. } = &e.kind else { return None };
    let is_copy = method.as_str() == "to_string" && args.is_empty();
    (is_copy && matches!(object.kind, IrExprKind::Var { .. }) && matches!(object.ty, Ty::String)).then_some(&**object)
}

struct Rewriter {
    changed: bool,
}

impl IrMutVisitor for Rewriter {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        walk_expr_mut(self, e);
        let IrExprKind::RuntimeCall { symbol, args } = &mut e.kind else { return };
        let Some(twin) = str_key_twin(symbol.as_str()) else { return };
        let Some(key) = args.get_mut(1) else { return };
        let Some(var) = owned_copy_of_var(key).cloned() else { return };
        let span = key.span;
        *key = IrExpr {
            kind: IrExprKind::Borrow { expr: Box::new(var), as_str: true, mutable: false },
            ty: Ty::String,
            span,
            def_id: None,
        };
        *symbol = sym(twin);
        self.changed = true;
    }
}
