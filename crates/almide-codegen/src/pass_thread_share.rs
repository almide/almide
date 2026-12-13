use std::collections::HashSet;
use almide_base::intern::sym;
use almide_ir::*;
use almide_ir::annotations::CodegenAnnotations;
use almide_ir::visit_mut::{walk_expr_mut, IrMutVisitor};
use super::pass::{NanoPass, PassResult, Target};

#[derive(Debug)]
pub(crate) struct ThreadShareMarksPass;

impl NanoPass for ThreadShareMarksPass {
    fn name(&self) -> &str { "ThreadShareMarks" }
    fn targets(&self) -> Option<Vec<Target>> { Some(vec![Target::Rust]) }
    fn depends_on(&self) -> Vec<&'static str> {
        vec![
            "FanLowering", "NormalizeRuntimeCalls", "SharedCellBorrow", "VarStorage",
            "RangeCountingVars", "TopLetStorage", "BorrowLowering", "SliceBinders", "StrMapKey",
        ]
    }

    fn run(&self, mut program: IrProgram, _target: Target) -> PassResult {
        let mut v = Marker { var_table: &program.var_table, ann: &program.codegen_annotations, changed: false };
        let mut bodies: Vec<&mut IrExpr> = Vec::new();
        bodies.extend(program.functions.iter_mut().map(|f| &mut f.body));
        bodies.extend(program.top_lets.iter_mut().map(|t| &mut t.value));
        for module in &mut program.modules {
            bodies.extend(module.functions.iter_mut().map(|f| &mut f.body));
            bodies.extend(module.top_lets.iter_mut().map(|t| &mut t.value));
        }
        for body in bodies {
            v.visit_expr_mut(body);
        }
        let changed = v.changed;
        PassResult { program, changed }
    }
}

fn threaded_code<'e>(e: &'e IrExpr, ann: &CodegenAnnotations) -> Option<&'e [IrExpr]> {
    match &e.kind {
        IrExprKind::Fan { exprs } if exprs.len() > 1 && !ann.is_inline_fan(e.span) => Some(exprs),
        IrExprKind::RuntimeCall { symbol, args } if crosses_threads(symbol.as_str()) => Some(args),
        IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. }
            if crosses_threads(&module_call_symbol(module.as_str(), func.as_str())) => Some(args),
        _ => None,
    }
}

fn crosses_threads(symbol: &str) -> bool {
    crate::generated::runtime_fn_modes::crosses_threads(symbol)
}

fn module_call_symbol(module: &str, func: &str) -> String {
    format!("almide_rt_{}_{}", almide_base::names::module_ident(module), func.replace('.', "_"))
}

fn thread_reachable(exprs: &[IrExpr]) -> Vec<VarId> {
    let mut seen = HashSet::new();
    exprs.iter()
        .flat_map(|e| almide_ir::free_vars::free_vars(e, &HashSet::new()))
        .filter(|id| seen.insert(*id))
        .collect()
}

fn wrap_in_marks(node: IrExpr, vars: &[VarId], var_table: &VarTable) -> IrExpr {
    let mut template = String::from("{ ");
    let mut args: Vec<(almide_base::intern::Sym, IrExpr)> = Vec::with_capacity(vars.len() + 1);
    for (i, id) in vars.iter().enumerate() {
        let name = format!("__almide_share{i}");
        template.push_str(&format!("({{{name}}}).almide_share(); "));
        let var = IrExpr { kind: IrExprKind::Var { id: *id }, ty: var_table.get(*id).ty.clone(), ..Default::default() };
        args.push((sym(&name), var));
    }
    template.push_str("{__almide_shared_node} }");
    let ty = node.ty.clone();
    args.push((sym("__almide_shared_node"), node));
    IrExpr { kind: IrExprKind::InlineRust { template, args }, ty, ..Default::default() }
}

struct Marker<'a> {
    var_table: &'a VarTable,
    ann: &'a CodegenAnnotations,
    changed: bool,
}

impl IrMutVisitor for Marker<'_> {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        let vars = threaded_code(e, self.ann).map(thread_reachable).unwrap_or_default();
        walk_expr_mut(self, e);
        if vars.is_empty() { return; }
        let node = std::mem::take(e);
        *e = wrap_in_marks(node, &vars, self.var_table);
        self.changed = true;
    }
}
