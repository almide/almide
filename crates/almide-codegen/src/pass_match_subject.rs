use almide_ir::*;
use almide_ir::visit_mut::{IrMutVisitor, walk_expr_mut};
use almide_lang::types::Ty;
use super::pass::{NanoPass, PassResult, Target};

#[derive(Debug)]
pub struct MatchSubjectPass;

impl NanoPass for MatchSubjectPass {
    fn name(&self) -> &str { "MatchSubject" }

    fn targets(&self) -> Option<Vec<Target>> {
        Some(vec![Target::Rust])
    }

    fn run_before(&self) -> Vec<&'static str> { vec!["EffectInference"] }

    fn run(&self, mut program: IrProgram, _target: Target) -> PassResult {
        let mut v = MatchSubjectVisitor;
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
        PassResult { program, changed: true }
    }
}

struct MatchSubjectVisitor;

impl IrMutVisitor for MatchSubjectVisitor {
    fn visit_expr_mut(&mut self, expr: &mut IrExpr) {
        walk_expr_mut(self, expr);
        if let IrExprKind::Match { subject, arms } = &mut expr.kind {
            transform_match_subject(subject, arms);
        }
    }
}

pub(crate) fn matches_through_str_view(ty: &Ty, arms: &[IrMatchArm]) -> bool {
    matches!(ty, Ty::String) && arms.iter().any(|a| {
        matches!(&a.pattern, IrPattern::Literal { expr } if matches!(&expr.kind, IrExprKind::LitStr { .. }))
    })
}

fn transform_match_subject(subject: &mut Box<IrExpr>, arms: &[IrMatchArm]) {
    if matches_through_str_view(&subject.ty, arms)
        && !matches!(subject.kind, IrExprKind::Borrow { as_str: true, mutable: false, .. })
    {
        let inner = std::mem::replace(
            subject.as_mut(),
            IrExpr { kind: IrExprKind::Unit, ty: Ty::Unit, span: None, def_id: None },
        );
        **subject = IrExpr {
            kind: IrExprKind::Borrow { expr: Box::new(inner), as_str: true, mutable: false },
            ty: Ty::String,
            span: subject.span, def_id: None,
        };
    }

}
