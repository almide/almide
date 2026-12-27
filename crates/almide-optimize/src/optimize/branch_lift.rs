use std::collections::HashSet;
use almide_ir::free_vars::free_vars;
use almide_ir::substitute::substitute_var_in_expr;
use almide_ir::visit_mut::{walk_expr_mut, walk_stmt_mut, IrMutVisitor};
use almide_ir::*;
use almide_base::intern::{sym, Sym};
use almide_ir::mut_args::{place_root, CallWrites, MutParamTable};
use almide_lang::types::{is_heap_ty, Ty};

/// Lift every heap-typed `let`/`var`-bound `if`/`match` value into a fresh tail
/// helper function, replacing the bind value with a call to that helper.
pub fn lift_heap_branch_binds(program: &mut IrProgram) {
    let mut counter: u32 = 0;
    let mut_params = MutParamTable::of(program);

    {
        let IrProgram { functions, top_lets, var_table, .. } = &mut *program;
        let globals: HashSet<VarId> = top_lets.iter().map(|tl| tl.var).collect();
        let mut lifter = BranchLifter { vt: var_table, counter: &mut counter, new_funcs: Vec::new(), loop_depth: 0,
        dense_depth: 0, globals, mut_params: &mut_params, scope: None };
        for func in functions.iter_mut() {
            let before = lifter.new_funcs.len();
            lifter.visit_expr_mut(&mut func.body);
            if func.declares_effect() {
                IrFunction::mark_effect_origin(&mut lifter.new_funcs[before..]);
            }
        }
        for tl in top_lets.iter_mut() {
            lifter.visit_expr_mut(&mut tl.value);
        }
        let lifted = lifter.new_funcs;
        functions.extend(lifted);
    }

    for module in program.modules.iter_mut() {
        let IrModule { name, functions, top_lets, var_table, .. } = &mut *module;
        let globals: HashSet<VarId> = top_lets.iter().map(|tl| tl.var).collect();
        let scope = Some(*name);
        let mut lifter = BranchLifter { vt: var_table, counter: &mut counter, new_funcs: Vec::new(), loop_depth: 0, dense_depth: 0, globals, mut_params: &mut_params, scope };
        for func in functions.iter_mut() {
            let before = lifter.new_funcs.len();
            lifter.visit_expr_mut(&mut func.body);
            if func.declares_effect() {
                IrFunction::mark_effect_origin(&mut lifter.new_funcs[before..]);
            }
        }
        for tl in top_lets.iter_mut() {
            lifter.visit_expr_mut(&mut tl.value);
        }
        let lifted = lifter.new_funcs;
        functions.extend(lifted);
    }
}

struct BranchLifter<'a> {
    vt: &'a mut VarTable,
    counter: &'a mut u32,
    new_funcs: Vec<IrFunction>,
    loop_depth: u32,
    globals: HashSet<VarId>,
    dense_depth: u32,
    mut_params: &'a MutParamTable,
    scope: Option<Sym>,
}

fn collect_mut_arg_vars(e: &IrExpr, mut_params: &MutParamTable, scope: Option<Sym>, out: &mut HashSet<u32>) {
    struct V<'m, 'o> {
        mut_params: &'m MutParamTable,
        scope: Option<Sym>,
        out: &'o mut HashSet<u32>,
    }
    impl visit::IrVisitor for V<'_, '_> {
        fn visit_expr(&mut self, e: &IrExpr) {
            if let IrExprKind::Call { target, args, .. } = &e.kind {
                if let CallWrites::Positions(idxs) = self.mut_params.writes(target, self.scope) {
                    for id in idxs.iter().filter_map(|&i| args.get(i).and_then(place_root)) {
                        self.out.insert(id.0);
                    }
                }
            }
            visit::walk_expr(self, e);
        }
    }
    visit::IrVisitor::visit_expr(&mut V { mut_params, scope, out }, e);
}

impl<'a> IrMutVisitor for BranchLifter<'a> {
    fn visit_expr_mut(&mut self, expr: &mut IrExpr) {
        let is_loop = matches!(expr.kind, IrExprKind::ForIn { .. } | IrExprKind::While { .. });
        if is_loop {
            self.loop_depth += 1;
        }
        let is_dense = match &expr.kind {
            IrExprKind::Block { stmts, .. } => {
                stmts
                    .iter()
                    .filter(|s| stmt_holds_heap_if(s))
                    .count()
                    > 3
            }
            _ => false,
        };
        if is_dense {
            self.dense_depth += 1;
        }
        walk_expr_mut(self, expr);
        if is_dense {
            self.dense_depth -= 1;
        }
        if is_loop {
            self.loop_depth -= 1;
        }
        let heap_branch_kind = match &expr.kind {
            IrExprKind::If { .. } => true,
            IrExprKind::Match { arms, .. } => arms.iter().all(|a| {
                matches!(
                    a.pattern,
                    IrPattern::Some { .. }
                        | IrPattern::None
                        | IrPattern::Ok { .. }
                        | IrPattern::Err { .. }
                        | IrPattern::Bind { .. }
                        | IrPattern::Wildcard
                )
            }),
            _ => false,
        };
        if self.dense_depth > 0
            && heap_branch_kind
            && is_heap_ty(&expr.ty)
            && !holds_error_op(expr)
        {
            let ty = expr.ty.clone();
            self.lift_bind_value(ty, expr);
        }
    }

    fn visit_stmt_mut(&mut self, stmt: &mut IrStmt) {
        walk_stmt_mut(self, stmt);

        if let IrStmtKind::Bind { ty, value, .. } = &mut stmt.kind {
            if !is_heap_ty(ty) {
                return;
            }
            let fire = match &value.kind {
                IrExprKind::Match { arms, .. } => {
                    self.loop_depth > 0
                        || arms.iter().all(|a| {
                            matches!(
                                a.pattern,
                                IrPattern::Some { .. }
                                    | IrPattern::None
                                    | IrPattern::Ok { .. }
                                    | IrPattern::Err { .. }
                                    | IrPattern::Bind { .. }
                                    | IrPattern::Wildcard
                            )
                        })
                }
                IrExprKind::If { .. } if self.loop_depth > 0 => !is_var_selection(value),
                IrExprKind::If { .. } => self.dense_depth > 0,
                _ => false,
            };
            if fire && !holds_error_op(value) {
                self.lift_bind_value(ty.clone(), value);
            }
        }
    }
}

fn holds_error_op(e: &IrExpr) -> bool {
    struct V {
        found: bool,
    }
    impl visit::IrVisitor for V {
        fn visit_expr(&mut self, e: &IrExpr) {
            if self.found || matches!(e.kind, IrExprKind::Lambda { .. }) {
                return;
            }
            if matches!(
                e.kind,
                IrExprKind::Unwrap { .. }
                    | IrExprKind::Try { .. }
                    | IrExprKind::Break
                    | IrExprKind::Continue
            ) {
                self.found = true;
                return;
            }
            if let IrExprKind::Match { arms, .. } = &e.kind
                && !e.ty.is_result()
                && arms.iter().any(|a| matches!(a.body.kind, IrExprKind::ResultErr { .. }))
            {
                self.found = true;
                return;
            }
            visit::walk_expr(self, e);
        }
        fn visit_stmt(&mut self, s: &IrStmt) {
            if matches!(s.kind, IrStmtKind::Guard { .. }) {
                self.found = true;
                return;
            }
            visit::walk_stmt(self, s);
        }
    }
    let mut v = V { found: false };
    visit::IrVisitor::visit_expr(&mut v, e);
    v.found
}

impl<'a> BranchLifter<'a> {
    fn lift_bind_value(&mut self, ty: Ty, value: &mut IrExpr) {
        let mut assigned = HashSet::new();
        almide_ir::collect_assigned_vars(value, &mut assigned);
        collect_mut_arg_vars(value, self.mut_params, self.scope, &mut assigned);
        if !assigned.is_empty() {
            let locals = almide_ir::free_vars::bound_vars(value);
            if assigned.iter().any(|id| {
                let var = VarId(*id);
                !locals.contains(&var) && !self.globals.contains(&var)
            }) {
                return;
            }
        }

        let bound: HashSet<VarId> = HashSet::new();
        let params: Vec<VarId> = free_vars(value, &bound)
            .into_iter()
            .filter(|v| !self.globals.contains(v))
            .collect();
        if names_type_param(&ty)
            || params.iter().any(|&v| names_type_param(&self.vt.get(v).ty))
            || almide_ir::free_vars::bound_vars(value).iter().any(|&v| names_type_param(&self.vt.get(v).ty))
            || holds_type_param(value)
        {
            return;
        }

        let id = *self.counter;
        *self.counter = id + 1;
        let func_name = sym(&format!("{}{}", almide_ir::runtime_use::LIFTED_BRANCH_PREFIX, id));
        let body = std::mem::replace(value, IrExpr::default());
        let body_span = body.span;

        let mut body = body;
        let func_params: Vec<IrParam> = params
            .iter()
            .map(|&vid| {
                let info = self.vt.get(vid).clone();
                let fresh = self.vt.alloc_like(vid, info.ty.clone(), Mutability::Let);
                let read = IrExpr { kind: IrExprKind::Var { id: fresh }, ty: info.ty.clone(), span: info.span, def_id: None };
                body = substitute_var_in_expr(&body, vid, &read);
                IrParam {
                    var: fresh,
                    ty: info.ty,
                    name: info.name,
                    borrow: ParamBorrow::Own,
                    is_mut: false,
                    open_record: None,
                    default: None,
                    attrs: vec![],
                }
            })
            .collect();

        self.new_funcs.push(IrFunction {
            name: func_name,
            params: func_params,
            ret_ty: ty.clone(),
            body,
            is_effect: false,
                is_test: false,
            generics: None,
            extern_attrs: vec![],
            export_attrs: vec![],
            attrs: vec![],
            visibility: IrVisibility::Private,
            doc: None,
            blank_lines_before: 0,
            def_id: None,
            mutated_params: vec![], // fresh-fn: lifted helper owns fresh non-mut params
            module_origin: None,
        });

        let args: Vec<IrExpr> = params
            .iter()
            .map(|&vid| IrExpr {
                kind: IrExprKind::Var { id: vid },
                ty: self.vt.get(vid).ty.clone(),
                span: body_span,
                def_id: None,
            })
            .collect();

        *value = IrExpr {
            kind: IrExprKind::Call {
                target: CallTarget::Named { name: func_name },
                args,
                type_args: vec![],
            },
            ty,
            span: body_span,
            def_id: None,
        };
    }
}

fn names_type_param(ty: &Ty) -> bool {
    matches!(ty, Ty::TypeVar(_)) || ty.any_child_recursive(&|child| matches!(child, Ty::TypeVar(_)))
}

fn holds_type_param(value: &IrExpr) -> bool {
    struct V(bool);
    impl visit::IrVisitor for V {
        fn visit_expr(&mut self, e: &IrExpr) {
            self.0 = self.0 || names_type_param(&e.ty);
            if !self.0 {
                visit::walk_expr(self, e);
            }
        }
    }
    let mut v = V(false);
    visit::IrVisitor::visit_expr(&mut v, value);
    v.0
}

fn is_var_selection(e: &IrExpr) -> bool {
    match &e.kind {
        IrExprKind::Var { .. } => true,
        IrExprKind::If { then, else_, .. } => is_var_selection(then) && is_var_selection(else_),
        _ => false,
    }
}

fn stmt_holds_heap_if(stmt: &IrStmt) -> bool {
    use almide_ir::visit::{walk_stmt, IrVisitor};
    struct V(bool);
    impl IrVisitor for V {
        fn visit_expr(&mut self, e: &IrExpr) {
            if matches!(e.kind, IrExprKind::If { .. } | IrExprKind::Match { .. })
                && is_heap_ty(&e.ty)
            {
                self.0 = true;
            }
            almide_ir::visit::walk_expr(self, e);
        }
    }
    let mut v = V(false);
    walk_stmt(&mut v, stmt);
    v.0
}


#[cfg(test)]
mod tests {
    use super::*;

    fn lit_str(v: &str) -> IrExpr {
        IrExpr { kind: IrExprKind::LitStr { value: v.into() }, ty: Ty::String, span: None, def_id: None }
    }
    fn lit_int(v: i64) -> IrExpr {
        IrExpr { kind: IrExprKind::LitInt { value: v }, ty: Ty::Int, span: None, def_id: None }
    }
    fn var(id: u32, ty: Ty) -> IrExpr {
        IrExpr { kind: IrExprKind::Var { id: VarId(id) }, ty, span: None, def_id: None }
    }
    fn iff(cond_var: u32, then: IrExpr, else_: IrExpr, ty: Ty) -> IrExpr {
        IrExpr {
            kind: IrExprKind::If {
                cond: Box::new(var(cond_var, Ty::Bool)),
                then: Box::new(then),
                else_: Box::new(else_),
            },
            ty,
            span: None,
            def_id: None,
        }
    }
    fn bind(var_id: u32, ty: Ty, value: IrExpr) -> IrStmt {
        IrStmt {
            kind: IrStmtKind::Bind { var: VarId(var_id), mutability: Mutability::Let, ty, value },
            span: None,
        }
    }
    fn block(stmts: Vec<IrStmt>) -> IrExpr {
        IrExpr { kind: IrExprKind::Block { stmts, expr: None }, ty: Ty::Unit, span: None, def_id: None }
    }
    fn for_in(loop_var: u32, body: Vec<IrStmt>) -> IrExpr {
        IrExpr {
            kind: IrExprKind::ForIn {
                var: VarId(loop_var),
                var_tuple: None,
                iterable: Box::new(IrExpr {
                    kind: IrExprKind::List { elements: vec![] },
                    ty: Ty::Unit,
                    span: None,
                    def_id: None,
                }),
                body,
            },
            ty: Ty::Unit,
            span: None,
            def_id: None,
        }
    }

    fn program_with_main(body: IrExpr, vt_tys: &[Ty]) -> IrProgram {
        let mut var_table = VarTable::new();
        for (i, ty) in vt_tys.iter().enumerate() {
            var_table.alloc(sym(&format!("v{i}")), ty.clone(), Mutability::Let, None);
        }
        let main = IrFunction {
            name: sym("main"),
            params: vec![],
            ret_ty: Ty::Unit,
            body,
            is_effect: true,
                is_test: false,
            generics: None,
            extern_attrs: vec![],
            export_attrs: vec![],
            attrs: vec![],
            visibility: IrVisibility::Public,
            doc: None,
            blank_lines_before: 0,
            def_id: None,
            mutated_params: vec![], // fresh-fn: lifted helper owns fresh non-mut params
            module_origin: None,
        };
        IrProgram { functions: vec![main], var_table, ..Default::default() }
    }

    fn main_bind_value_kind(p: &IrProgram) -> &IrExprKind {
        let main = p.functions.iter().find(|f| f.name == sym("main")).unwrap();
        let IrExprKind::ForIn { body, .. } = &main.body.kind else { panic!("expected ForIn") };
        let IrStmtKind::Bind { value, .. } = &body[0].kind else { panic!("expected Bind") };
        &value.kind
    }

    #[test]
    fn lifts_in_loop_heap_branch_to_helper_call() {
        let branch = iff(1, lit_str("a"), lit_str("b"), Ty::String);
        let body = for_in(0, vec![bind(2, Ty::String, branch)]);
        let mut prog = program_with_main(body, &[Ty::Unit, Ty::Bool, Ty::String]);

        lift_heap_branch_binds(&mut prog);

        match main_bind_value_kind(&prog) {
            IrExprKind::Call { target: CallTarget::Named { name }, args, .. } => {
                assert_eq!(name.as_str(), "__almd_lift_0", "deterministic helper name");
                assert_eq!(args.len(), 1, "captures exactly the one free var");
                assert!(matches!(args[0].kind, IrExprKind::Var { id: VarId(1) }));
            }
            other => panic!("in-loop heap branch must be lifted to a Call, got {other:?}"),
        }
        let helper = prog
            .functions
            .iter()
            .find(|f| f.name == sym("__almd_lift_0"))
            .expect("helper synthesized");
        assert_eq!(helper.visibility, IrVisibility::Private);
        assert_eq!(helper.ret_ty, Ty::String);
        assert_eq!(helper.params.len(), 1);
        assert!(!helper.is_effect && helper.is_effect_origin() && helper.declares_effect());
        let fresh = helper.params[0].var;
        assert_eq!(fresh, VarId(3));
        assert_eq!(prog.var_table.get(fresh).ty, Ty::Bool);
        let IrExprKind::If { cond, .. } = &helper.body.kind else { panic!("helper body is the branch") };
        assert!(matches!(cond.kind, IrExprKind::Var { id } if id == fresh), "the body reads the fresh param");
    }

    #[test]
    fn declines_a_branch_holding_a_guard_break_or_continue() {
        let exit = |kind: IrExprKind| IrExpr { kind, ty: Ty::Unit, span: None, def_id: None };
        let guarded = |else_: IrExpr| IrStmt {
            kind: IrStmtKind::Guard { cond: var(1, Ty::Bool), else_ },
            span: None,
        };
        let shapes = [
            vec![guarded(exit(IrExprKind::Continue))],
            vec![IrStmt { kind: IrStmtKind::Expr { expr: exit(IrExprKind::Break) }, span: None }],
            vec![IrStmt { kind: IrStmtKind::Expr { expr: exit(IrExprKind::Continue) }, span: None }],
        ];
        for stmts in shapes {
            let then = IrExpr {
                kind: IrExprKind::Block { stmts, expr: Some(Box::new(lit_str("a"))) },
                ty: Ty::String,
                span: None,
                def_id: None,
            };
            let branch = iff(1, then, lit_str("b"), Ty::String);
            let body = for_in(0, vec![bind(2, Ty::String, branch)]);
            let mut prog = program_with_main(body, &[Ty::Unit, Ty::Bool, Ty::String]);
            lift_heap_branch_binds(&mut prog);
            assert!(matches!(main_bind_value_kind(&prog), IrExprKind::If { .. }), "exit branch stays inline");
            assert_eq!(prog.functions.len(), 1, "no helper synthesized");
        }
    }

    #[test]
    fn leaves_out_of_loop_heap_branch_untouched() {
        let branch = iff(0, lit_str("a"), lit_str("b"), Ty::String);
        let body = block(vec![bind(1, Ty::String, branch)]);
        let mut prog = program_with_main(body, &[Ty::Bool, Ty::String]);

        lift_heap_branch_binds(&mut prog);

        let main = prog.functions.iter().find(|f| f.name == sym("main")).unwrap();
        let IrExprKind::Block { stmts, .. } = &main.body.kind else { panic!() };
        let IrStmtKind::Bind { value, .. } = &stmts[0].kind else { panic!() };
        assert!(matches!(value.kind, IrExprKind::If { .. }), "out-of-loop branch stays inline");
        assert_eq!(prog.functions.len(), 1, "no helper synthesized");
    }

    #[test]
    fn leaves_an_in_loop_variable_selection_untouched() {
        let inner = iff(1, var(3, Ty::String), var(2, Ty::String), Ty::String);
        let branch = iff(1, var(2, Ty::String), inner, Ty::String);
        let body = for_in(0, vec![bind(4, Ty::String, branch)]);
        let mut prog = program_with_main(body, &[Ty::Unit, Ty::Bool, Ty::String, Ty::String, Ty::String]);

        lift_heap_branch_binds(&mut prog);

        assert!(matches!(main_bind_value_kind(&prog), IrExprKind::If { .. }), "the selection stays inline");
        assert_eq!(prog.functions.len(), 1, "no helper synthesized");
    }

    #[test]
    fn leaves_scalar_in_loop_branch_untouched() {
        let branch = iff(1, lit_int(1), lit_int(2), Ty::Int);
        let body = for_in(0, vec![bind(2, Ty::Int, branch)]);
        let mut prog = program_with_main(body, &[Ty::Unit, Ty::Bool, Ty::Int]);

        lift_heap_branch_binds(&mut prog);

        assert!(matches!(main_bind_value_kind(&prog), IrExprKind::If { .. }), "scalar branch stays inline");
        assert_eq!(prog.functions.len(), 1, "no helper synthesized");
    }

    #[test]
    fn declines_a_branch_writing_an_outer_var_through_a_bundled_mut_param() {
        let push = IrExpr {
            kind: IrExprKind::Call {
                target: CallTarget::Module { module: sym("list"), func: sym("push"), def_id: None },
                args: vec![var(3, Ty::list(Ty::String)), lit_str("x")],
                type_args: vec![],
            },
            ty: Ty::Unit,
            span: None,
            def_id: None,
        };
        let then = IrExpr {
            kind: IrExprKind::Block { stmts: vec![IrStmt { kind: IrStmtKind::Expr { expr: push }, span: None }], expr: Some(Box::new(lit_str("a"))) },
            ty: Ty::String,
            span: None,
            def_id: None,
        };
        let branch = iff(1, then, lit_str("b"), Ty::String);
        let body = for_in(0, vec![bind(2, Ty::String, branch)]);
        let mut prog = program_with_main(body, &[Ty::Unit, Ty::Bool, Ty::String, Ty::list(Ty::String)]);

        lift_heap_branch_binds(&mut prog);

        assert!(matches!(main_bind_value_kind(&prog), IrExprKind::If { .. }), "the writing branch stays inline");
        assert_eq!(prog.functions.len(), 1, "no helper synthesized");
    }

    fn stub_fn(name: &str, mutated_params: Vec<usize>) -> IrFunction {
        IrFunction {
            name: sym(name),
            params: vec![],
            ret_ty: Ty::Unit,
            body: IrExpr { kind: IrExprKind::Unit, ty: Ty::Unit, span: None, def_id: None },
            is_effect: false,
            is_test: false,
            generics: None,
            extern_attrs: vec![],
            export_attrs: vec![],
            attrs: vec![],
            visibility: IrVisibility::Public,
            doc: None,
            blank_lines_before: 0,
            def_id: None,
            mutated_params,
            module_origin: None,
        }
    }

    fn lowered_module(name: &str, fns: Vec<IrFunction>) -> IrModule {
        IrModule {
            name: sym(name),
            versioned_name: None,
            package: None,
            type_decls: vec![],
            functions: fns,
            top_lets: vec![],
            var_table: VarTable::new(),
            exports: vec![],
            imports: vec![],
        }
    }

    fn loop_with_writing_branch(call: IrExpr) -> IrProgram {
        let then = IrExpr {
            kind: IrExprKind::Block { stmts: vec![IrStmt { kind: IrStmtKind::Expr { expr: call }, span: None }], expr: Some(Box::new(lit_str("a"))) },
            ty: Ty::String,
            span: None,
            def_id: None,
        };
        let branch = iff(1, then, lit_str("b"), Ty::String);
        let body = for_in(0, vec![bind(2, Ty::String, branch)]);
        program_with_main(body, &[Ty::Unit, Ty::Bool, Ty::String, Ty::Unknown])
    }

    fn call(target: CallTarget, args: Vec<IrExpr>) -> IrExpr {
        IrExpr { kind: IrExprKind::Call { target, args, type_args: vec![] }, ty: Ty::Unit, span: None, def_id: None }
    }

    fn lifted(prog: &IrProgram) -> bool {
        !matches!(main_bind_value_kind(prog), IrExprKind::If { .. })
    }

    #[test]
    fn a_user_fn_named_like_a_stdlib_mutator_keeps_its_own_mut_positions() {
        let c = call(CallTarget::Named { name: sym("insert") }, vec![lit_str("a"), var(3, Ty::Unknown)]);
        let mut prog = loop_with_writing_branch(c);
        prog.functions.push(stub_fn("insert", vec![1]));
        prog.modules.push(lowered_module("map", vec![stub_fn("insert", vec![0])]));

        lift_heap_branch_binds(&mut prog);

        assert!(!lifted(&prog), "the branch writing v3 through the user's `mut m` stays inline");
    }

    #[test]
    fn every_stdlib_mut_fn_declines_the_lift_whether_or_not_its_module_is_lowered() {
        let fns = almide_ir::mut_args::stdlib_mut_fns();
        assert!(!fns.is_empty());
        let mut disagree = Vec::new();
        for (module, func, idxs) in &fns {
            let arity = idxs.iter().max().copied().unwrap_or(0) + 1;
            let args: Vec<IrExpr> = (0..arity)
                .map(|i| if i == idxs[0] { var(3, Ty::Unknown) } else { lit_int(0) })
                .collect();
            let target = CallTarget::Module { module: sym(module), func: sym(func), def_id: None };

            let mut without = loop_with_writing_branch(call(target.clone(), args.clone()));
            lift_heap_branch_binds(&mut without);

            let mut with = loop_with_writing_branch(call(target, args));
            with.modules.push(lowered_module(module, vec![stub_fn(func, vec![arity])]));
            lift_heap_branch_binds(&mut with);

            if lifted(&without) || lifted(&with) {
                disagree.push(format!("{module}.{func}: lifted without={} with={}", lifted(&without), lifted(&with)));
            }
        }
        assert!(disagree.is_empty(), "a write through a stdlib mut param was outlined:\n{}", disagree.join("\n"));
    }
}
