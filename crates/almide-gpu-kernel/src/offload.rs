use almide_base::intern::sym;
use almide_base::span::Span;
use almide_ir::visit_mut::{walk_expr_mut, IrMutVisitor};
use almide_ir::*;
use almide_lang::types::constructor::TypeConstructorId as TC;
use almide_lang::types::Ty;

use crate::kernel::{map_kernel, Refusal};

/// The generated crate's module holding the runner, and the program function
/// bound to it: `(List[Int], String) -> List[Int]`, empty when no device ran.
pub const RUNNER_MODULE: &str = "almide_gpu";
pub const RUNNER: &str = "__almide_gpu_int_map";
const RUNNER_ITEM: &str = "int_map";

/// One `fan.map` the writer spelled, and why it stays on the CPU (`None`: it
/// is offered to the device).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Site {
    pub function: String,
    pub span: Option<Span>,
    pub refusal: Option<Refusal>,
}

/// Offer every `fan.map` of the program's own functions to the device. An
/// accepted site keeps the map as written for when no device answers.
pub fn offload(ir: &mut IrProgram) -> Vec<Site> {
    let mut sites = Vec::new();
    let known = ir.functions.clone();
    rewrite(&mut ir.functions, &known, &mut ir.var_table, &mut sites);
    if sites.iter().any(|s| s.refusal.is_none()) {
        let runner = runner(&mut ir.var_table);
        ir.functions.push(runner);
    }
    for m in ir.modules.iter_mut().filter(|m| !meter_plan::is_library_module(m.name.as_str())) {
        let known = m.functions.clone();
        let before = sites.len();
        rewrite(&mut m.functions, &known, &mut m.var_table, &mut sites);
        if sites[before..].iter().any(|s| s.refusal.is_none()) {
            let runner = runner(&mut m.var_table);
            m.functions.push(runner);
        }
    }
    sites
}

fn rewrite(fns: &mut [IrFunction], known: &[IrFunction], vars: &mut VarTable, sites: &mut Vec<Site>) {
    for f in fns.iter_mut() {
        let mut pass = Pass { known, vars, sites, function: f.name.as_str().to_string() };
        pass.visit_expr_mut(&mut f.body);
    }
}

struct Pass<'a> {
    known: &'a [IrFunction],
    vars: &'a mut VarTable,
    sites: &'a mut Vec<Site>,
    function: String,
}

impl IrMutVisitor for Pass<'_> {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        walk_expr_mut(self, e);
        let IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } = &e.kind else { return };
        if module.as_str() != "fan" || func.as_str() != "map" || args.len() != 2 || self.synthesized(&args[1]) {
            return;
        }
        let kernel = self.kernel(&args[0], &args[1]);
        self.sites.push(Site { function: self.function.clone(), span: e.span, refusal: kernel.as_ref().err().cloned() });
        if let Ok(wgsl) = kernel {
            self.offer(e, wgsl);
        }
    }
}

impl Pass<'_> {
    /// `fan.min` and its kin expand to a `fan.map` of the compiler's own.
    fn synthesized(&self, f: &IrExpr) -> bool {
        matches!(&f.kind, IrExprKind::Lambda { params, .. } if params.iter().any(|(p, _)| self.vars.get(*p).name.as_str().starts_with("__")))
    }

    fn kernel(&self, xs: &IrExpr, f: &IrExpr) -> Result<String, Refusal> {
        if xs.ty != list(Ty::Int) {
            return Err(Refusal(format!("the elements are {}, and only `List[Int]` is offered", shown(&xs.ty))));
        }
        let IrExprKind::Lambda { params, body, .. } = &f.kind else {
            return Err(Refusal("the callback is not written in place".into()));
        };
        let [(p, _)] = params.as_slice() else {
            return Err(Refusal("the callback does not take one element".into()));
        };
        let value = always_ok(body).ok_or_else(|| Refusal("the callback can return an error; only `(x) => ok(expr)` is offered".into()))?;
        if value.ty != Ty::Int {
            return Err(Refusal(format!("the results are {}, and only `List[Int]` is offered", shown(&value.ty))));
        }
        map_kernel(self.known, *p, &value)
    }

    /// `{ let xs = <xs>; let ys = runner(xs, wgsl); if ys is empty then
    /// fan.map(xs, f) else ok(ys) }`.
    fn offer(&mut self, e: &mut IrExpr, wgsl: String) {
        let (ty, span) = (e.ty.clone(), e.span);
        let mk = |kind, ty| IrExpr { kind, ty, span, def_id: None };
        let ints = list(Ty::Int);
        let xs = self.vars.alloc_fresh("__gpu_xs", ints.clone(), Mutability::Let, span);
        let ys = self.vars.alloc_fresh("__gpu_ys", ints.clone(), Mutability::Let, span);
        let mut written = std::mem::take(e);
        let IrExprKind::Call { args, .. } = &mut written.kind else { return };
        let input = std::mem::replace(&mut args[0], mk(IrExprKind::Var { id: xs }, ints.clone()));
        let var = |id| mk(IrExprKind::Var { id }, ints.clone());
        let runner = CallTarget::Named { name: sym(RUNNER) };
        let ran = mk(IrExprKind::Call { target: runner, args: vec![var(xs), mk(IrExprKind::LitStr { value: wgsl }, Ty::String)], type_args: vec![] }, ints.clone());
        let len = CallTarget::Module { module: sym("list"), func: sym("len"), def_id: None };
        let count = mk(IrExprKind::Call { target: len, args: vec![var(ys)], type_args: vec![] }, Ty::Int);
        let zero = mk(IrExprKind::LitInt { value: 0 }, Ty::Int);
        let none = mk(IrExprKind::BinOp { op: BinOp::Eq, left: Box::new(count), right: Box::new(zero) }, Ty::Bool);
        let served = mk(IrExprKind::ResultOk { expr: Box::new(var(ys)) }, ty.clone());
        let pick = mk(IrExprKind::If { cond: Box::new(none), then: Box::new(written), else_: Box::new(served) }, ty.clone());
        let bind = |var, value| IrStmt { kind: IrStmtKind::Bind { var, mutability: Mutability::Let, ty: ints.clone(), value }, span };
        *e = mk(IrExprKind::Block { stmts: vec![bind(xs, input), bind(ys, ran)], expr: Some(Box::new(pick)) }, ty);
    }
}

/// The value of a callback body that always answers `ok(value)`.
fn always_ok(body: &IrExpr) -> Option<IrExpr> {
    match &body.kind {
        IrExprKind::ResultOk { expr } => Some((**expr).clone()),
        IrExprKind::Block { stmts, expr: Some(tail) } => {
            let value = always_ok(tail)?;
            let ty = value.ty.clone();
            Some(IrExpr { kind: IrExprKind::Block { stmts: stmts.clone(), expr: Some(Box::new(value)) }, ty, span: body.span, def_id: None })
        }
        _ => None,
    }
}

fn list(t: Ty) -> Ty {
    Ty::Applied(TC::List, vec![t].into())
}

fn shown(t: &Ty) -> String {
    format!("`{}`", t.display())
}

fn runner(vars: &mut VarTable) -> IrFunction {
    let mut param = |name: &str, ty: Ty| IrParam {
        var: vars.alloc_fresh(name, ty.clone(), Mutability::Let, None),
        ty,
        name: sym(name),
        borrow: ParamBorrow::Own,
        is_mut: false,
        open_record: None,
        default: None,
        attrs: vec![],
    };
    let params = vec![param("xs", list(Ty::Int)), param("wgsl", Ty::String)];
    IrFunction {
        name: sym(RUNNER),
        params,
        ret_ty: list(Ty::Int),
        body: IrExpr { kind: IrExprKind::Hole, ty: list(Ty::Int), span: None, def_id: None },
        is_effect: false,
        is_test: false,
        generics: None,
        extern_attrs: vec![almide_lang::ast::ExternAttr { target: sym("rs"), module: sym(RUNNER_MODULE), function: sym(RUNNER_ITEM), returns_promise: false }],
        export_attrs: vec![],
        attrs: vec![],
        visibility: IrVisibility::Private,
        doc: None,
        blank_lines_before: 0,
        def_id: None,
        mutated_params: Vec::new(), // fresh-fn: the runner reads its list and its kernel text, never writes them
        module_origin: None,
    }
}
