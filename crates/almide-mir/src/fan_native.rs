use almide_ir::visit::{walk_expr, IrVisitor};
use almide_ir::visit_mut::{walk_expr_mut, IrMutVisitor};
use almide_ir::{CallTarget, IrExpr, IrExprKind, IrFunction, IrParam, IrProgram, Mutability, VarId};
use almide_lang::types::constructor::TypeConstructorId as TC;
use almide_lang::types::Ty;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};

use crate::lower::LowerError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Arm {
    pub group: usize,
    pub index: usize,
    pub count: usize,
    pub waits: bool,
}

thread_local! {
    static ARMS: RefCell<BTreeMap<String, Arm>> = const { RefCell::new(BTreeMap::new()) };
}

pub(crate) fn arm(name: &str) -> Option<Arm> {
    ARMS.with(|a| a.borrow().get(name).copied())
}

#[cfg(test)]
pub(crate) fn groups() -> BTreeMap<usize, Vec<String>> {
    let mut out: BTreeMap<usize, Vec<String>> = BTreeMap::new();
    ARMS.with(|a| {
        for (name, arm) in a.borrow().iter() {
            let v = out.entry(arm.group).or_default();
            if v.len() < arm.count {
                v.resize(arm.count, String::new());
            }
            v[arm.index] = name.clone();
        }
    });
    out
}

pub(crate) fn arm_name(group: usize, index: usize) -> String {
    format!("__fan_arm_{group}_{index}")
}

const DECLINE: &str = "native: fan concurrency requires the scoped-thread codegen";

pub(crate) fn reaches_global_slots(functions: &[crate::MirFunction]) -> bool {
    let roots = functions.iter().filter(|f| arm(&f.name).is_some() || crate::native_parallel_maps::is_wrapper(&f.name)).map(|f| f.name.as_str()).collect();
    reaches_slot_range(functions, roots, crate::lower::mutable_global_slot_count())
}

fn reaches_slot_range<'a>(functions: &'a [crate::MirFunction], mut todo: Vec<&'a str>, slots: u32) -> bool {
    let by_name: BTreeMap<_, _> = functions.iter().map(|f| (f.name.as_str(), f)).collect();
    let mut seen = HashSet::new();
    let base = crate::mg_slot_addr(0) as i64;
    let end = base + 8 * i64::from(slots);
    while let Some(name) = todo.pop() {
        if !seen.insert(name) { continue; }
        let Some(f) = by_name.get(name) else { continue };
        for op in &f.ops {
            match op {
                crate::Op::ConstInt { value, .. } if *value >= base && *value < end => return true,
                crate::Op::CallIndirect { .. } | crate::Op::CallImport { .. } => return true,
                crate::Op::CallFn { name, .. } | crate::Op::FuncRef { name, .. } => todo.push(name.as_str()),
                _ => {}
            }
        }
    }
    false
}

pub(crate) fn lift_fan_arms(mut ir: IrProgram) -> Result<IrProgram, LowerError> {
    ARMS.with(|a| a.borrow_mut().clear());
    almide_codegen::pass_fan_lowering::open_settle_fans(&mut ir);
    crate::native_parallel_maps::prepare(&mut ir)?;
    almide_codegen::pass_fan_lowering::mark_inline_fans(&mut ir);
    let fans = Fans::of(&ir);
    if fans.blocks == 0 {
        return Ok(ir);
    }
    if almide_ir::meter_plan::program_has_regions(&ir) {
        return Err(LowerError::at(fans.first, format!("{DECLINE} (a metered region's budget is per thread)")));
    }
    let user: BTreeMap<String, (Vec<Ty>, Ty, bool)> = ir
        .functions
        .iter()
        .filter(|f| !f.is_test)
        .map(|f| (f.name.as_str().to_string(), (f.params.iter().map(|p| p.ty.clone()).collect(), f.ret_ty.clone(), f.is_effect)))
        .collect();
    let globals: HashSet<VarId> = ir.top_lets.iter().map(|t| t.var).collect();
    let mut lift = Lift { user: &user, globals: &globals, vt: &mut ir.var_table, decls: &ir.type_decls, inline: &ir.codegen_annotations, out: Vec::new(), err: None, next_group: 0 };
    for f in ir.functions.iter_mut().filter(|f| !f.is_test) {
        lift.visit_expr_mut(&mut f.body);
    }
    let Lift { out, err, .. } = lift;
    if let Some(e) = err {
        return Err(e);
    }
    ARMS.with(|a| {
        let mut a = a.borrow_mut();
        for (f, arm) in &out {
            a.insert(f.name.as_str().to_string(), *arm);
        }
    });
    let lifted = !out.is_empty();
    ir.functions.extend(out.into_iter().map(|(f, _)| f));
    if lifted {
        crate::lower::install_effect_abi_facts(&ir);
    }
    Ok(ir)
}

struct Fans<'a> {
    inline: &'a almide_ir::annotations::CodegenAnnotations,
    blocks: usize,
    first: Option<almide_ir::Span>,
}

impl<'a> Fans<'a> {
    fn of(ir: &'a IrProgram) -> Fans<'a> {
        let mut v = Fans { inline: &ir.codegen_annotations, blocks: 0, first: None };
        for f in ir.functions.iter().filter(|f| !f.is_test) {
            v.visit_expr(&f.body);
        }
        v
    }
}

impl IrVisitor for Fans<'_> {
    fn visit_expr(&mut self, e: &IrExpr) {
        match &e.kind {
            IrExprKind::Fan { exprs } if !self.inline.is_inline_fan(e.span) => {
                self.first = self.first.or(e.span);
                if exprs.len() >= 2 {
                    self.blocks += 1;
                }
            }
            _ => {}
        }
        walk_expr(self, e);
    }
}


pub(crate) fn thread_crossable(ty: &Ty, decls: &[almide_ir::IrTypeDecl]) -> bool {
    crosses(ty, decls, &mut Vec::new())
}

fn crosses(ty: &Ty, decls: &[almide_ir::IrTypeDecl], seen: &mut Vec<almide_base::intern::Sym>) -> bool {
    match ty {
        Ty::Int | Ty::Float | Ty::Bool | Ty::Unit | Ty::String | Ty::Bytes => true,
        Ty::RawPtr => false,
        t if crate::render_native_rec::is_lane_scalar(t) => true,
        Ty::Applied(TC::List | TC::Option | TC::Result | TC::Map | TC::Set, args) => args.iter().all(|t| crosses(t, decls, seen)),
        Ty::Tuple(elems) => elems.iter().all(|t| crosses(t, decls, seen)),
        Ty::Record { fields } => fields.iter().all(|(_, t)| crosses(t, decls, seen)),
        Ty::Named(name, args) if args.is_empty() => {
            if seen.contains(name) {
                return true;
            }
            let Some(d) = decls.iter().find(|d| d.name == *name) else {
                return crate::native_runtime_types::RuntimeType::of(name.as_str()).is_some();
            };
            seen.push(*name);
            let mut ok = |t: &Ty| crosses(t, decls, seen);
            let all = match &d.kind {
                almide_ir::IrTypeDeclKind::Record { fields } => fields.iter().all(|f| ok(&f.ty)),
                almide_ir::IrTypeDeclKind::Alias { target } => ok(target),
                almide_ir::IrTypeDeclKind::Variant { cases, .. } => cases.iter().all(|c| match &c.kind {
                    almide_ir::IrVariantKind::Unit => true,
                    almide_ir::IrVariantKind::Tuple { fields } => fields.iter().all(&mut ok),
                    almide_ir::IrVariantKind::Record { fields } => fields.iter().all(|f| ok(&f.ty)),
                }),
            };
            seen.pop();
            all
        }
        _ => false,
    }
}

struct Lift<'a> {
    inline: &'a almide_ir::annotations::CodegenAnnotations,
    user: &'a BTreeMap<String, (Vec<Ty>, Ty, bool)>,
    globals: &'a HashSet<VarId>,
    vt: &'a mut almide_ir::VarTable,
    decls: &'a [almide_ir::IrTypeDecl],
    out: Vec<(IrFunction, Arm)>,
    err: Option<LowerError>,
    next_group: usize,
}

impl IrMutVisitor for Lift<'_> {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        walk_expr_mut(self, e);
        if self.err.is_some() {
            return;
        }
        let span = e.span;
        if self.inline.is_inline_fan(span) { return; }
        let IrExprKind::Fan { exprs } = &mut e.kind else { return };
        if exprs.len() < 2 {
            return;
        }
        let group = self.next_group;
        self.next_group += 1;
        let count = exprs.len();
        let waits = self.inline.is_waiting_fan(span);
        for (index, arm) in exprs.iter_mut().enumerate() {
            if let Err(why) = self.lift_arm(arm, Arm { group, index, count, waits }) {
                self.err = Some(LowerError::at(span, format!("{DECLINE} ({why})")));
                return;
            }
        }
    }
}

impl Lift<'_> {
    fn lift_arm(&mut self, arm: &mut IrExpr, at: Arm) -> Result<(), String> {
        let x = match &mut arm.kind {
            IrExprKind::Unwrap { expr } | IrExprKind::ResultOk { expr } => &mut **expr,
            _ => arm,
        };
        let direct = match &x.kind {
            IrExprKind::Call { target: CallTarget::Named { name }, args, .. } => {
                self.user.get(name.as_str()).cloned().filter(|_| args.iter().all(is_arg_leaf))
            }
            _ => None,
        };
        let direct_carrier = direct.as_ref().is_some_and(|(_, ret, effect)|
            *effect && !ret.is_result() && x.ty == Ty::result(ret.clone(), Ty::String));
        if calls_implicit_result_effect_fn(x, self.user) && !direct_carrier {
            return Err("an arm calling an effect fn whose declared result is not a Result".to_string());
        }
        let lifted = arm_name(at.group, at.index);
        let (body, ret, is_effect) = match direct {
            Some((_, ret, is_effect)) => {
                let ret = if direct_carrier { x.ty.clone() } else { ret };
                let mut body = x.clone();
                body.ty = ret.clone();
                (body, ret, is_effect)
            }
            None => {
                if !is_arm_expr(x) {
                    let shape: String = format!("{:?}", x.kind).chars().take(120).collect();
                    return Err(format!("an arm that is not a call or an operator expression: {shape}"));
                }
                let is_effect = calls_effect_fn(x, self.user);
                let body = match &x.kind {
                    IrExprKind::Call { target: CallTarget::Computed { callee }, args, .. } if args.is_empty() => {
                        match &callee.kind {
                            IrExprKind::Lambda { params, body, .. } if params.is_empty() => (**body).clone(),
                            _ => x.clone(),
                        }
                    }
                    _ => x.clone(),
                };
                (body, x.ty.clone(), is_effect)
            }
        };
        if !thread_crossable(&x.ty, self.decls) || !thread_crossable(&ret, self.decls) {
            return Err(format!("an arm whose result `{:?}` cannot cross a thread", x.ty));
        }
        let free = almide_ir::free_vars::free_vars(&body, &HashSet::new());
        let mut subst: BTreeMap<VarId, VarId> = BTreeMap::new();
        let mut params = Vec::new();
        let mut outer_args = Vec::new();
        for id in free {
            if subst.contains_key(&id) {
                continue;
            }
            let info = self.vt.get(id).clone();
            if info.mutability == Mutability::Var {
                return Err(format!("an arm that captures the `var` `{}`", info.name));
            }
            if self.globals.contains(&id) {
                return Err(format!("an arm that reads the top-level `{}`", info.name));
            }
            if !thread_crossable(&info.ty, self.decls) {
                return Err(format!("an arm argument `{}` that cannot cross a thread", info.name));
            }
            let p = self.vt.alloc_like(id, info.ty.clone(), Mutability::Let);
            subst.insert(id, p);
            params.push(IrParam {
                var: p,
                ty: info.ty.clone(),
                name: info.name,
                borrow: almide_ir::ParamBorrow::Own,
                is_mut: false,
                open_record: None,
                default: None,
                attrs: Vec::new(),
            });
            outer_args.push(IrExpr { kind: IrExprKind::Var { id }, ty: info.ty.clone(), span: x.span, def_id: None });
        }
        let mut body = body;
        rename_vars(&mut body, &subst);
        let call_ty = x.ty.clone();
        *x = IrExpr {
            kind: IrExprKind::Call {
                target: CallTarget::Named { name: almide_base::intern::sym(&lifted) },
                args: outer_args,
                type_args: Vec::new(),
            },
            ty: call_ty,
            span: x.span,
            def_id: None,
        };
        let f = IrFunction {
            name: almide_base::intern::sym(&lifted),
            params,
            ret_ty: ret,
            body,
            is_effect,
            is_test: false,
            generics: None,
            extern_attrs: Vec::new(),
            export_attrs: Vec::new(),
            attrs: Vec::new(),
            visibility: almide_ir::IrVisibility::Private,
            doc: None,
            blank_lines_before: 0,
            def_id: None,
            mutated_params: Vec::new(), // fresh-fn: a lifted fan arm's params are fresh immutable lets (a `var` arm is refused above)
            module_origin: None,
        };
        self.out.push((f, at));
        Ok(())
    }
}

fn is_arg_leaf(a: &IrExpr) -> bool {
    matches!(
        a.kind,
        IrExprKind::LitInt { .. } | IrExprKind::LitFloat { .. } | IrExprKind::LitStr { .. } | IrExprKind::LitBool { .. } | IrExprKind::Unit | IrExprKind::Var { .. }
    )
}

fn is_arm_expr(e: &IrExpr) -> bool {
    match &e.kind {
        IrExprKind::LitInt { .. } | IrExprKind::LitFloat { .. } | IrExprKind::LitStr { .. } | IrExprKind::LitBool { .. } | IrExprKind::Unit | IrExprKind::Var { .. } => true,
        IrExprKind::List { elements } | IrExprKind::Tuple { elements } => elements.iter().all(is_arm_expr),
        IrExprKind::StringInterp { parts } => parts.iter().all(|part| match part {
            almide_ir::IrStringPart::Expr { expr } => is_arm_expr(expr),
            _ => true,
        }),
        IrExprKind::ResultOk { expr } | IrExprKind::ResultErr { expr } | IrExprKind::OptionSome { expr } => is_arm_expr(expr),
        IrExprKind::OptionNone | IrExprKind::Lambda { .. } => true,
        IrExprKind::BinOp { left, right, .. } => is_arm_expr(left) && is_arm_expr(right),
        IrExprKind::UnOp { operand, .. } => is_arm_expr(operand),
        IrExprKind::If { cond, then, else_ } => is_arm_expr(cond) && is_arm_expr(then) && is_arm_expr(else_),
        IrExprKind::Call { target: CallTarget::Named { .. }, args, .. } => args.iter().all(is_arm_expr),
        IrExprKind::Call { target: CallTarget::Computed { callee }, args, .. } if args.is_empty() =>
            matches!(&callee.kind, IrExprKind::Lambda { params, body, .. }
                if params.is_empty() && body.ty == e.ty && e.ty.is_result()),
        IrExprKind::UnwrapOr { expr, fallback } => is_arm_expr(expr) && is_arm_expr(fallback),
        IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } =>
            (crate::purity::is_pure(module.as_str(), func.as_str())
                || crate::host_ops::host_op(module.as_str(), func.as_str()).is_some())
                && args.iter().all(is_arm_expr),
        _ => false,
    }
}

fn calls_implicit_result_effect_fn(e: &IrExpr, user: &BTreeMap<String, (Vec<Ty>, Ty, bool)>) -> bool {
    struct C<'a>(&'a BTreeMap<String, (Vec<Ty>, Ty, bool)>, bool);
    impl IrVisitor for C<'_> {
        fn visit_expr(&mut self, e: &IrExpr) {
            if let IrExprKind::Call { target: CallTarget::Named { name }, .. } = &e.kind {
                if let Some((_, ret, true)) = self.0.get(name.as_str()) {
                    self.1 |= !matches!(ret, Ty::Applied(TC::Result, _))
                        && !crate::lower::is_never_err_lifted(name.as_str());
                }
            }
            walk_expr(self, e);
        }
    }
    let mut c = C(user, false);
    c.visit_expr(e);
    c.1
}

fn calls_effect_fn(e: &IrExpr, user: &BTreeMap<String, (Vec<Ty>, Ty, bool)>) -> bool {
    struct C<'a>(&'a BTreeMap<String, (Vec<Ty>, Ty, bool)>, bool);
    impl IrVisitor for C<'_> {
        fn visit_expr(&mut self, e: &IrExpr) {
            if let IrExprKind::Call { target: CallTarget::Named { name }, .. } = &e.kind {
                if self.0.get(name.as_str()).is_some_and(|(_, _, eff)| *eff) {
                    self.1 = true;
                }
            }
            if let IrExprKind::Call { target: CallTarget::Module { module, func, .. }, .. } = &e.kind {
                self.1 |= crate::host_ops::host_op(module.as_str(), func.as_str()).is_some();
            }
            walk_expr(self, e);
        }
    }
    let mut c = C(user, false);
    c.visit_expr(e);
    c.1
}

pub(crate) fn rename_vars(e: &mut IrExpr, subst: &BTreeMap<VarId, VarId>) {
    struct R<'a>(&'a BTreeMap<VarId, VarId>);
    impl IrMutVisitor for R<'_> {
        fn visit_expr_mut(&mut self, e: &mut IrExpr) {
            if let IrExprKind::Var { id } = &mut e.kind {
                if let Some(n) = self.0.get(id) {
                    *id = *n;
                }
            }
            walk_expr_mut(self, e);
        }
    }
    R(subst).visit_expr_mut(e);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thread_local_slots_require_no_transitive_arm_access() {
        use crate::{MirFunction, Op, ValueId};
        let f = |name: &str, ops| MirFunction { name: name.into(), ops, ..Default::default() };
        let call = |name: &str| Op::CallFn { name: name.into(), dst: None, args: vec![], result: None };
        let slot = || Op::ConstInt { dst: ValueId(0), value: crate::mg_slot_addr(0) as i64 };
        let functions = vec![f("arm", vec![call("leaf")]), f("leaf", vec![]), f("main", vec![slot()])];
        assert!(!reaches_slot_range(&functions, vec!["arm"], 1), "main-only slots are safe");
        let mut functions = functions;
        functions[1].ops.push(slot());
        assert!(reaches_slot_range(&functions, vec!["arm"], 1), "transitive slot read");
        functions[0].ops = vec![slot()];
        assert!(reaches_slot_range(&functions, vec!["arm"], 1), "direct slot read");
        functions[0].ops = vec![Op::FuncRef { dst: ValueId(0), name: "leaf".into() }];
        assert!(reaches_slot_range(&functions, vec!["arm"], 1), "closure reaches slot");
        functions[0].ops = vec![Op::CallIndirect { dst: None, table_idx: ValueId(0), args: vec![], result: None }];
        assert!(reaches_slot_range(&functions, vec!["arm"], 1), "unknown closure");
        functions[0].ops = vec![Op::CallImport { target: crate::ImportTarget::Wasm, dst: None, module: "host".into(), name: "f".into(),
            args: vec![], abi: vec![], result: None, result_abi: None }];
        assert!(reaches_slot_range(&functions, vec!["arm"], 1), "unknown import");
        functions[0].ops = vec![call("leaf")];
        functions[1].ops = vec![call("arm")];
        assert!(!reaches_slot_range(&functions, vec!["arm"], 1), "slot-free cycle terminates");
        functions[1].ops.push(slot());
        assert!(reaches_slot_range(&functions, vec!["arm"], 1), "cycle still visits every body");
    }

    fn lift(src: &str) -> Result<IrProgram, LowerError> {
        let ir = crate::pipeline::source_to_ir_for_tests(src).expect("ir");
        lift_fan_arms(ir)
    }

    #[test]
    fn two_call_arms_lift_into_registered_functions() {
        let ir = lift(
            "effect fn f(t: String) -> Result[Int, String] = ok(string.len(t))\n\
             effect fn main() -> Unit = {\n  let s = \"ab\"\n  let (a, b) = fan { f(s), f(\"c\") }\n  println(int.to_string(a + b))\n}\n",
        )
        .expect("lifts");
        assert!(ir.functions.iter().any(|f| f.name.as_str() == "__fan_arm_0_0"));
        assert_eq!(arm("__fan_arm_0_1"), Some(Arm { group: 0, index: 1, count: 2, waits: false }));
        assert_eq!(groups().get(&0).map(Vec::len), Some(2));
    }

    #[test]
    fn implicit_effect_arms_keep_their_checked_result_carrier() {
        for (ret, ok) in [("Int", "n"), ("String", "int.to_string(n)"), ("Unit", "()") ] {
            let src = format!(
                "effect fn f(n: Int) -> {ret} = if n < 0 then err(\"negative\") else ok({ok})\n\
                 effect fn main() -> Unit = {{ let (a, b) = fan {{ f(1), f(-1) }}; println(\"settled\") }}\n"
            );
            let ir = lift(&src).expect("implicit effect arms lift");
            let arms: Vec<_> = ir.functions.iter().filter(|f| arm(f.name.as_str()).is_some()).collect();
            assert_eq!(arms.len(), 2, "{ret}: must exercise the threaded path");
            for f in arms {
                assert!(f.ret_ty.is_result(), "{ret}: thread returns the full carrier");
                assert_eq!(f.ret_ty, f.body.ty, "{ret}: call and lifted function agree");
            }
        }
    }

    #[test]
    fn an_arm_capturing_a_var_is_refused() {
        let src = "fn f(n: Int) -> Int = n + 1\n\
                   effect fn main() -> Unit = {\n  let n = 1\n  let (a, b) = fan { f(n), f(2) }\n  println(int.to_string(a + b))\n}\n";
        let ir = crate::pipeline::source_to_ir_for_tests(src).expect("ir");
        assert!(lift_fan_arms(ir.clone()).is_ok(), "the `let` form lifts");
        let mut ir = ir;
        for v in ir.var_table.entries.iter_mut().filter(|v| v.name.as_str() == "n") {
            v.mutability = Mutability::Var;
        }
        let e = lift_fan_arms(ir).expect_err("a var argument is refused");
        assert!(e.to_string().contains("captures the `var`"), "{e}");
    }

    #[test]
    fn an_arm_with_a_closure_argument_is_refused() {
        assert!(!thread_crossable(
            &Ty::Fn { params: vec![Ty::Int], ret: Box::new(Ty::Int), is_effect: false },
            &[]
        ));
        assert!(thread_crossable(&Ty::Applied(TC::List, vec![Ty::String].into()), &[]));
    }

    #[test]
    fn a_recursive_type_crosses_unless_a_case_holds_a_closure() {
        use almide_ir::{IrTypeDecl, IrTypeDeclKind};
        let decls = |source: &str| -> Vec<IrTypeDecl> { crate::pipeline::source_to_ir_for_tests(source).unwrap().type_decls };
        let tree = Ty::Named(almide_base::intern::sym("Tree"), Default::default());
        let main = "\nfn main() -> Unit = println(\"x\")";
        let plain = decls(&format!("type Tree = | Leaf(String) | Node(List[Tree]){main}"));
        assert!(matches!(plain[0].kind, IrTypeDeclKind::Variant { .. }));
        assert!(thread_crossable(&tree, &plain));
        assert!(!thread_crossable(&tree, &decls(&format!("type Tree = | Leaf((Int) -> Int) | Node(List[Tree]){main}"))));
    }

    #[test]
    fn container_threadability_recurses_into_every_stored_type() {
        let closure = Ty::Fn { params: vec![Ty::Int], ret: Box::new(Ty::Int), is_effect: false };
        for container in [TC::List, TC::Option, TC::Set] {
            assert!(thread_crossable(&Ty::Applied(container.clone(), vec![Ty::String].into()), &[]));
            assert!(!thread_crossable(&Ty::Applied(container, vec![closure.clone()].into()), &[]));
        }
        assert!(thread_crossable(&Ty::Applied(TC::Map, vec![Ty::String, Ty::Int].into()), &[]));
        assert!(!thread_crossable(&Ty::Applied(TC::Map, vec![Ty::String, closure].into()), &[]));
    }

    #[test]
    fn ordered_mappers_share_the_product_parallel_decision() {
        let ordered = "fn f(x: Int) -> Result[Int, String] = { println(int.to_string(x)); ok(x) }\neffect fn main() -> Unit = { let xs = fan.map([1, 2], (x) => f(x))!; println(int.to_string(list.len(xs))) }\n";
        assert!(lift(ordered).is_ok(), "observable callback effects stay in list order");
        let parallel = "effect fn main() -> Unit = { let xs = fan.map([1, 2], (x) => ok(x + 1))!; println(int.to_string(list.len(xs))) }\n";
        let lifted = lift(parallel).expect("parallel site lifts");
        assert!(lifted.functions.iter().any(|f| crate::native_parallel_maps::is_wrapper(f.name.as_str())),
            "parallel mapper must retain its registered runtime site");
    }

    #[test]
    fn a_fan_holding_a_higher_order_call_keeps_its_selected_runtime() {
        let e = lift(
            "effect fn main() -> Unit = {\n  let ys = fan { list.map([1, 2], (x) => x + 1) }\n  println(int.to_string(list.len(ys)))\n}\n",
        );
        let ir = e.expect("a declared parallel callback lifts");
        assert!(ir.functions.iter().any(|f| crate::native_parallel_maps::is_wrapper(f.name.as_str())));
    }
}
