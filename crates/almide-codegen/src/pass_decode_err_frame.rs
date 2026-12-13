use std::collections::HashSet;

use almide_base::intern::{sym, Sym};
use almide_ir::*;
use almide_ir::visit::{walk_expr, walk_stmt, IrVisitor};
use almide_ir::visit_mut::{walk_expr_mut, walk_stmt_mut, IrMutVisitor};
use super::pass::{NanoPass, PassResult, Target};

const FRAME_MARK: &str = "__erratw_";
const ERR_AT_SYM: &str = "almide_rt___err_at";

#[derive(Debug)]
pub struct DecodeErrFramePass;

impl NanoPass for DecodeErrFramePass {
    fn name(&self) -> &str { "DecodeErrFrame" }
    fn targets(&self) -> Option<Vec<Target>> { Some(vec![Target::Rust]) }

    fn depends_on(&self) -> Vec<&'static str> { vec!["BuiltinLowering", "DecodeSlotHint"] }
    fn run_before(&self) -> Vec<&'static str> { vec!["NormalizeRuntimeCalls"] }

    fn run(&self, mut program: IrProgram, _target: Target) -> PassResult {
        let mut rw = Rewriter { changed: false };
        for func in &mut program.functions {
            rw.visit_expr_mut(&mut func.body);
        }
        for tl in &mut program.top_lets {
            rw.visit_expr_mut(&mut tl.value);
        }
        for module in &mut program.modules {
            for func in &mut module.functions {
                rw.visit_expr_mut(&mut func.body);
            }
            for tl in &mut module.top_lets {
                rw.visit_expr_mut(&mut tl.value);
            }
        }
        if !rw.changed {
            return PassResult { program, changed: false };
        }

        let mut refs = FrameRefs { named: HashSet::new() };
        for func in &program.functions {
            refs.visit_expr(&func.body);
        }
        for tl in &program.top_lets {
            refs.visit_expr(&tl.value);
        }
        for module in &program.modules {
            for func in &module.functions {
                refs.visit_expr(&func.body);
            }
            for tl in &module.top_lets {
                refs.visit_expr(&tl.value);
            }
        }
        let keep = |f: &IrFunction| {
            if !is_frame_worker(f.name) { return true }
            let flat = flat_name(f.name);
            refs.named.iter().any(|n| n.as_str().ends_with(&flat))
        };
        program.functions.retain(keep);
        for module in &mut program.modules {
            module.functions.retain(keep);
        }
        PassResult { program, changed: true }
    }
}

fn is_frame_worker(name: Sym) -> bool {
    name.as_str().contains(FRAME_MARK)
}

fn flat_name(name: Sym) -> String {
    name.as_str().replace('.', "_")
}

fn seg_literal(e: &IrExpr) -> Option<&str> {
    match &e.kind {
        IrExprKind::LitStr { value } => Some(value),
        IrExprKind::Borrow { expr, .. } => match &expr.kind {
            IrExprKind::LitStr { value } => Some(value),
            _ => None,
        },
        _ => None,
    }
}

struct Rewriter {
    changed: bool,
}

impl IrMutVisitor for Rewriter {
    fn visit_expr_mut(&mut self, expr: &mut IrExpr) {
        walk_expr_mut(self, expr);
        let IrExprKind::Try { expr: tried } = &mut expr.kind else { return };
        let IrExprKind::Call { target: CallTarget::Named { name }, args, .. } = &mut tried.kind else { return };
        if !is_frame_worker(*name) || args.len() != 2 { return }
        let Some(seg) = seg_literal(&args[1]) else { return };
        let template = format!("{{r}}.map_err(|_we| {ERR_AT_SYM}(_we, AlmideString::from({seg:?})))");
        let res = args.swap_remove(0);
        tried.kind = IrExprKind::InlineRust { template, args: vec![(sym("r"), res)] };
        self.changed = true;
    }
    fn visit_stmt_mut(&mut self, stmt: &mut IrStmt) {
        walk_stmt_mut(self, stmt);
    }
}

struct FrameRefs {
    named: HashSet<Sym>,
}

impl IrVisitor for FrameRefs {
    fn visit_expr(&mut self, expr: &IrExpr) {
        walk_expr(self, expr);
        match &expr.kind {
            IrExprKind::Call { target: CallTarget::Named { name }, .. }
            | IrExprKind::TailCall { target: CallTarget::Named { name }, .. }
            | IrExprKind::FnRef { name } if is_frame_worker(*name) => {
                self.named.insert(*name);
            }
            _ => {}
        }
    }
    fn visit_stmt(&mut self, stmt: &IrStmt) {
        walk_stmt(self, stmt);
    }
}
