use std::collections::{BTreeSet, HashMap, HashSet};

use almide_base::intern::Sym;
use almide_base::Span;
use almide_ir::free_vars::free_vars;
use almide_ir::visit::{walk_expr, IrVisitor};
use almide_ir::*;
use almide_lang::types::Ty;

/// One refused capture.
#[derive(Debug, Clone)]
pub struct ClosureCellViolation {
    /// `name`, or `module.name` in a module.
    pub function: String,
    /// The module the function is declared in (`None`: the entry program).
    pub module: Option<String>,
    pub what: CellCapture,
    pub site: Option<Span>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CellCapture {
    /// The closure captures `var`, whose type holds a function. `keyword` is
    /// how the source declares it: `var`, or `mut` for a parameter.
    Var { keyword: &'static str, var: String, ty: String },
    /// The call binds `param` of `callee`, which captures a `var` of it.
    Bound { callee: String, param: String, ty: String },
}

struct Unit<'a> {
    module: Option<&'a str>,
    f: &'a IrFunction,
    vars: &'a VarTable,
    globals: &'a HashSet<VarId>,
}

impl Unit<'_> {
    fn is_type_param(&self, name: Sym) -> bool {
        self.f.generics.iter().flatten().any(|g| g.name.as_str() == name.as_str())
    }

    fn shared_as(&self, v: VarId) -> Option<&'static str> {
        if self.globals.contains(&v) {
            return None;
        }
        if self.f.params.iter().any(|p| p.is_mut && p.var == v) {
            return Some("mut");
        }
        self.vars.entries.get(v.0 as usize).filter(|i| i.mutability == Mutability::Var).map(|_| "var")
    }

    fn violation(&self, what: CellCapture, site: Option<Span>) -> ClosureCellViolation {
        let name = self.f.name.as_str();
        ClosureCellViolation {
            function: self.module.map_or_else(|| name.to_string(), |m| format!("{m}.{name}")),
            module: self.module.map(str::to_string),
            what,
            site,
        }
    }
}

#[derive(Default)]
struct Holds {
    function: bool,
    params: BTreeSet<Sym>,
}

struct Types<'a> {
    decls: HashMap<String, &'a IrTypeDecl>,
}

impl<'a> Types<'a> {
    fn new(program: &'a IrProgram) -> Self {
        let mut decls = HashMap::new();
        for d in &program.type_decls {
            decls.entry(d.name.to_string()).or_insert(d);
        }
        for m in &program.modules {
            for d in &m.type_decls {
                decls.entry(format!("{}.{}", m.name, d.declared_name())).or_insert(d);
            }
        }
        Types { decls }
    }

    fn holds(&self, ty: &Ty, unit: &Unit<'_>) -> Holds {
        let mut out = Holds::default();
        self.walk(ty, unit, &mut HashSet::new(), &mut out);
        out
    }

    fn walk(&self, ty: &Ty, unit: &Unit<'_>, seen: &mut HashSet<String>, out: &mut Holds) {
        match ty {
            Ty::Fn { .. } => out.function = true,
            Ty::TypeVar(n) => {
                out.params.insert(*n);
            }
            Ty::Named(n, args) if args.is_empty() && unit.is_type_param(*n) => {
                out.params.insert(*n);
            }
            Ty::Named(n, args) => {
                for a in args.iter() {
                    self.walk(a, unit, seen, out);
                }
                self.walk_decl(n.as_str(), unit, seen, out);
            }
            _ => ty.children().into_iter().for_each(|c| self.walk(c, unit, seen, out)),
        }
    }

    fn walk_decl(&self, name: &str, unit: &Unit<'_>, seen: &mut HashSet<String>, out: &mut Holds) {
        let qualified = unit.module.map(|m| format!("{m}.{name}"));
        let Some(d) = qualified.and_then(|q| self.decls.get(&q)).or_else(|| self.decls.get(name)) else { return };
        if !seen.insert(name.to_string()) {
            return;
        }
        let mut parts = Holds::default();
        for t in decl_parts(d) {
            self.walk(t, unit, seen, &mut parts);
        }
        out.function |= parts.function;
    }
}

fn decl_parts(d: &IrTypeDecl) -> Vec<&Ty> {
    match &d.kind {
        IrTypeDeclKind::Record { fields } => fields.iter().map(|f| &f.ty).collect(),
        IrTypeDeclKind::Alias { target } => vec![target],
        IrTypeDeclKind::Variant { cases, .. } => cases
            .iter()
            .flat_map(|c| match &c.kind {
                IrVariantKind::Unit => Vec::new(),
                IrVariantKind::Tuple { fields } => fields.iter().collect(),
                IrVariantKind::Record { fields } => fields.iter().map(|f| &f.ty).collect(),
            })
            .collect(),
    }
}

struct Captures<'a> {
    unit: &'a Unit<'a>,
    found: Vec<(VarId, &'static str, Option<Span>)>,
}

impl IrVisitor for Captures<'_> {
    fn visit_expr(&mut self, e: &IrExpr) {
        if let IrExprKind::Lambda { params, body, .. } = &e.kind {
            let bound: HashSet<VarId> = params.iter().map(|(v, _)| *v).collect();
            for v in free_vars(body, &bound) {
                let Some(keyword) = self.unit.shared_as(v) else { continue };
                if !self.found.iter().any(|(seen, ..)| *seen == v) {
                    self.found.push((v, keyword, e.span.or(body.span)));
                }
            }
        }
        walk_expr(self, e);
    }
}

struct Use {
    module: Option<String>,
    name: String,
    params: Vec<Ty>,
    ret: Option<Ty>,
    type_args: Vec<Ty>,
    site: Option<Span>,
}

#[derive(Default)]
struct Uses(Vec<Use>);

impl IrVisitor for Uses {
    fn visit_expr(&mut self, e: &IrExpr) {
        match &e.kind {
            IrExprKind::Call { target, args, type_args } => {
                let (module, name, receiver) = match target {
                    CallTarget::Named { name } => (None, Some(*name), None),
                    CallTarget::Module { module, func, .. } => (Some(module.to_string()), Some(*func), None),
                    CallTarget::Method { object, method } => (None, Some(*method), Some(object.ty.clone())),
                    CallTarget::Computed { .. } => (None, None, None),
                };
                if let Some(name) = name {
                    self.0.push(Use {
                        module,
                        name: name.to_string(),
                        params: receiver.into_iter().chain(args.iter().map(|a| a.ty.clone())).collect(),
                        ret: Some(e.ty.clone()),
                        type_args: type_args.clone(),
                        site: e.span,
                    });
                }
            }
            IrExprKind::FnRef { name } => {
                if let Ty::Fn { params, ret, .. } = &e.ty {
                    self.0.push(Use {
                        module: None,
                        name: name.to_string(),
                        params: params.clone(),
                        ret: Some((**ret).clone()),
                        type_args: Vec::new(),
                        site: e.span,
                    });
                }
            }
            _ => {}
        }
        walk_expr(self, e);
    }
}

fn callee(units: &[Unit<'_>], from: &Unit<'_>, u: &Use) -> Option<usize> {
    let find = |m: Option<&str>, n: &str| units.iter().position(|x| x.module == m && x.f.name.as_str() == n);
    if let Some(m) = &u.module {
        return find(Some(m), &u.name);
    }
    find(from.module, &u.name)
        .or_else(|| find(None, &u.name))
        .or_else(|| u.name.rsplit_once('.').and_then(|(m, n)| find(Some(m), n)))
}

fn bound_types<'t>(declared: &Ty, used: &'t Ty, param: Sym, out: &mut Vec<&'t Ty>) {
    match declared {
        Ty::TypeVar(n) if *n == param => out.push(used),
        Ty::Named(n, args) if args.is_empty() && *n == param => out.push(used),
        _ => {
            let (d, u) = (declared.children(), used.children());
            if d.len() == u.len() {
                d.into_iter().zip(u).for_each(|(d, u)| bound_types(d, u, param, out));
            }
        }
    }
}

fn bindings<'u>(callee: &IrFunction, u: &'u Use, param: Sym) -> Vec<&'u Ty> {
    let mut out = Vec::new();
    for (p, a) in callee.params.iter().zip(&u.params) {
        bound_types(&p.ty, a, param, &mut out);
    }
    if let Some(ret) = &u.ret {
        bound_types(&callee.ret_ty, ret, param, &mut out);
    }
    let at = callee.generics.iter().flatten().position(|g| g.name == param);
    out.extend(at.and_then(|i| u.type_args.get(i)));
    out
}

fn units<'a>(program: &'a IrProgram, globals: &'a [HashSet<VarId>]) -> Vec<Unit<'a>> {
    let entry = program.functions.iter().map(|f| Unit { module: None, f, vars: &program.var_table, globals: &globals[0] });
    let modules = program
        .modules
        .iter()
        .zip(&globals[1..])
        .filter(|(m, _)| !almide_lang::stdlib_info::is_bundled_module(m.name.as_str()))
        .flat_map(|(m, g)| {
            m.functions.iter().map(move |f| Unit { module: Some(m.name.as_str()), f, vars: &m.var_table, globals: g })
        });
    entry.chain(modules).collect()
}

/// Every capture the rule refuses, in declaration order.
pub fn closure_cell_violations(program: &IrProgram) -> Vec<ClosureCellViolation> {
    let globals: Vec<HashSet<VarId>> = std::iter::once(&program.top_lets)
        .chain(program.modules.iter().map(|m| &m.top_lets))
        .map(|ls| ls.iter().map(|l| l.var).collect())
        .collect();
    let units = units(program, &globals);
    let types = Types::new(program);
    let mut out = Vec::new();
    let mut open: Vec<(usize, Sym)> = Vec::new();
    for (i, unit) in units.iter().enumerate() {
        let mut captures = Captures { unit, found: Vec::new() };
        captures.visit_expr(&unit.f.body);
        for (v, keyword, site) in captures.found {
            let info = unit.vars.get(v);
            let holds = types.holds(&info.ty, unit);
            if holds.function {
                let what = CellCapture::Var { keyword, var: info.name.to_string(), ty: info.ty.display() };
                out.push(unit.violation(what, site));
            }
            open.extend(holds.params.into_iter().map(|p| (i, p)));
        }
    }
    if !open.is_empty() {
        out.extend(bound_violations(&units, &types, open));
    }
    out
}

fn bound_violations(units: &[Unit<'_>], types: &Types<'_>, mut open: Vec<(usize, Sym)>) -> Vec<ClosureCellViolation> {
    let uses: Vec<(usize, usize, Use)> = units
        .iter()
        .enumerate()
        .flat_map(|(i, unit)| {
            let mut uses = Uses::default();
            uses.visit_expr(&unit.f.body);
            uses.0.into_iter().filter_map(move |u| callee(units, unit, &u).map(|c| (i, c, u)))
        })
        .collect();
    let mut out = Vec::new();
    let mut seen: HashSet<(usize, Sym)> = HashSet::new();
    while let Some((target, param)) = open.pop() {
        if !seen.insert((target, param)) {
            continue;
        }
        for (from, _, u) in uses.iter().filter(|(_, c, _)| *c == target) {
            let unit = &units[*from];
            let bound = bindings(units[target].f, u, param);
            if let Some(ty) = bound.iter().find(|t| types.holds(t, unit).function) {
                let what = CellCapture::Bound { callee: u.name.clone(), param: param.to_string(), ty: ty.display() };
                out.push(unit.violation(what, u.site));
            }
            open.extend(bound.iter().flat_map(|t| types.holds(t, unit).params).map(|p| (*from, p)));
        }
    }
    out
}
