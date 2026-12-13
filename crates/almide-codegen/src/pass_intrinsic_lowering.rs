use std::collections::{HashMap, HashSet};
use almide_base::intern::{Sym, sym};
use almide_ir::*;
use almide_ir::visit_mut::{IrMutVisitor, walk_expr_mut, walk_stmt_mut};
use almide_lang::ast;
use almide_lang::types::{Ty, TypeConstructorId};
use super::pass::{NanoPass, PassResult, Target};

type DefaultArgs = Vec<Option<ast::Expr>>;

#[derive(Debug)]
pub(crate) struct IntrinsicLoweringPass;

impl NanoPass for IntrinsicLoweringPass {
    fn name(&self) -> &str { "IntrinsicLowering" }

    fn targets(&self) -> Option<Vec<Target>> {
        None
    }

    fn run_before(&self) -> Vec<&'static str> { vec!["BorrowInsertion", "StdlibLowering"] }

    fn run(&self, mut program: IrProgram, _target: Target) -> PassResult {
        let (map, defaults) = collect_intrinsics(&program);
        if map.is_empty() {
            return PassResult { program, changed: false };
        }
        let symbols: HashSet<Sym> = map.values().copied().collect();

        struct Rewriter<'a> {
            map: &'a HashMap<(Sym, Sym), Sym>,
            defaults: &'a HashMap<Sym, DefaultArgs>,
            symbols: &'a HashSet<Sym>,
            route_float_ord: bool,
            current_module: Option<Sym>,
        }
        impl<'a> Rewriter<'a> {
            fn fill_defaults(&self, symbol: Sym, args: &mut Vec<IrExpr>) {
                let Some(defs) = self.defaults.get(&symbol) else { return };
                if args.len() >= defs.len() { return; }
                for idx in args.len()..defs.len() {
                    if let Some(def_expr) = &defs[idx] {
                        args.push(ast_literal_to_ir_expr(def_expr));
                    }
                }
            }

            fn route_symbol(&self, symbol: Sym, args: &[IrExpr]) -> Sym {
                if !self.route_float_ord {
                    return symbol;
                }
                let elem_is_float = |list_arg: Option<&IrExpr>| -> bool {
                    matches!(list_arg.map(|a| &a.ty),
                        Some(Ty::Applied(TypeConstructorId::List, inner))
                            if inner.first() == Some(&Ty::Float))
                };
                let key_is_float = |fn_arg: Option<&IrExpr>| -> bool {
                    matches!(fn_arg.map(|a| &a.ty),
                        Some(Ty::Fn { ret, .. }) if **ret == Ty::Float)
                };
                match symbol.as_str() {
                    "almide_rt_list_sort" if elem_is_float(args.first()) => sym("almide_rt_list_sort_float"),
                    "almide_rt_list_min" if elem_is_float(args.first()) => sym("almide_rt_list_min_float"),
                    "almide_rt_list_max" if elem_is_float(args.first()) => sym("almide_rt_list_max_float"),
                    "almide_rt_list_sort_by" if key_is_float(args.get(1)) => sym("almide_rt_list_sort_by_float"),
                    _ => symbol,
                }
            }
        }
        impl<'a> IrMutVisitor for Rewriter<'a> {
            fn visit_expr_mut(&mut self, expr: &mut IrExpr) {
                walk_expr_mut(self, expr);
                let IrExprKind::Call { target, args, .. } = &mut expr.kind else { return };
                match target {
                    CallTarget::Module { module, func, .. } => {
                        let Some(&symbol) = self.map.get(&(*module, *func)) else { return };
                        let mut args = std::mem::take(args);
                        self.fill_defaults(symbol, &mut args);
                        let symbol = self.route_symbol(symbol, &args);
                        expr.kind = IrExprKind::RuntimeCall { symbol, args };
                    }
                    CallTarget::Named { name } => {
                        if let Some(&symbol) = self.current_module.and_then(|m| self.map.get(&(m, *name))) {
                            let mut args = std::mem::take(args);
                            self.fill_defaults(symbol, &mut args);
                            let symbol = self.route_symbol(symbol, &args);
                            expr.kind = IrExprKind::RuntimeCall { symbol, args };
                            return;
                        }
                        if self.symbols.contains(name) {
                            let symbol = *name;
                            let mut args = std::mem::take(args);
                            self.fill_defaults(symbol, &mut args);
                            let symbol = self.route_symbol(symbol, &args);
                            expr.kind = IrExprKind::RuntimeCall { symbol, args };
                            return;
                        }
                        if let Some(rest) = name.as_str().strip_prefix("almide_rt_") {
                            if let Some(underscore) = rest.find('_') {
                                let m = sym(&rest[..underscore]);
                                let f = sym(&rest[underscore + 1..]);
                                if let Some(&symbol) = self.map.get(&(m, f)) {
                                    let mut args = std::mem::take(args);
                                    self.fill_defaults(symbol, &mut args);
                                    let symbol = self.route_symbol(symbol, &args);
                                    expr.kind = IrExprKind::RuntimeCall { symbol, args };
                                }
                            }
                        }
                    }
                    CallTarget::Method { object, method } => {
                        let method_str = method.as_str();
                        let (module, func) = if let Some(dot) = method_str.find('.') {
                            (sym(&method_str[..dot]), sym(&method_str[dot + 1..]))
                        } else {
                            let Some(m) = module_for_ty(&object.ty) else { return };
                            (m, *method)
                        };
                        let Some(&symbol) = self.map.get(&(module, func)) else { return };
                        let obj = std::mem::replace(object.as_mut(), IrExpr::default());
                        let mut new_args = Vec::with_capacity(args.len() + 1);
                        new_args.push(obj);
                        new_args.extend(std::mem::take(args));
                        self.fill_defaults(symbol, &mut new_args);
                        let symbol = self.route_symbol(symbol, &new_args);
                        expr.kind = IrExprKind::RuntimeCall { symbol, args: new_args };
                    }
                    _ => {}
                }
            }
            fn visit_stmt_mut(&mut self, stmt: &mut IrStmt) {
                walk_stmt_mut(self, stmt);
            }
        }

        let mut rw = Rewriter {
            map: &map,
            defaults: &defaults,
            symbols: &symbols,
            route_float_ord: matches!(_target, Target::Rust),
            current_module: None,
        };
        for func in &mut program.functions {
            rw.visit_expr_mut(&mut func.body);
        }
        for tl in &mut program.top_lets {
            rw.visit_expr_mut(&mut tl.value);
        }
        for mi in 0..program.modules.len() {
            rw.current_module = Some(program.modules[mi].name);
            for fi in 0..program.modules[mi].functions.len() {
                let mut body = std::mem::replace(
                    &mut program.modules[mi].functions[fi].body,
                    IrExpr::default(),
                );
                rw.visit_expr_mut(&mut body);
                program.modules[mi].functions[fi].body = body;
            }
            for ti in 0..program.modules[mi].top_lets.len() {
                let mut val = std::mem::replace(
                    &mut program.modules[mi].top_lets[ti].value,
                    IrExpr::default(),
                );
                rw.visit_expr_mut(&mut val);
                program.modules[mi].top_lets[ti].value = val;
            }
        }
        PassResult { program, changed: true }
    }
}

fn module_for_ty(ty: &Ty) -> Option<Sym> {
    let name = match ty {
        Ty::Int => "int",
        Ty::Int8 => "int8",
        Ty::Int16 => "int16",
        Ty::Int32 => "int32",
        Ty::UInt8 => "uint8",
        Ty::UInt16 => "uint16",
        Ty::UInt32 => "uint32",
        Ty::UInt64 => "uint64",
        Ty::Float => "float",
        Ty::Float32 => "float32",
        Ty::String => "string",
        Ty::Bool => "bool",
        Ty::Bytes => "bytes",
        Ty::Applied(tc, _) => match tc {
            TypeConstructorId::List => "list",
            TypeConstructorId::Map => "map",
            TypeConstructorId::Set => "set",
            TypeConstructorId::Option => "option",
            TypeConstructorId::Result => "result",
            _ => return None,
        },
        _ => return None,
    };
    Some(sym(name))
}

fn collect_intrinsics(program: &IrProgram) -> (HashMap<(Sym, Sym), Sym>, HashMap<Sym, DefaultArgs>) {
    use almide_lang::ast::{AttrValue, Decl};

    let mut out = HashMap::new();
    let mut defaults: HashMap<Sym, DefaultArgs> = HashMap::new();

    for module in &program.modules {
        for func in &module.functions {
            let Some(attr) = func.attrs.iter().find(|a| a.name.as_str() == "intrinsic") else {
                continue;
            };
            let Some(first) = attr.args.first() else { continue };
            let AttrValue::String { value } = &first.value else { continue };
            out.insert((module.name, func.name), sym(value));
        }
    }

    for &mod_name in almide_lang::stdlib_info::BUNDLED_MODULES {
        let Some(source) = almide_lang::stdlib_info::bundled_source(mod_name) else { continue };
        let Some(parsed) = almide_lang::parse_cached(source) else { continue };
        let module_sym = sym(mod_name);
        for decl in &parsed.decls {
            let Decl::Fn { name, attrs, params, .. } = decl else { continue };
            let Some(attr) = attrs.iter().find(|a| a.name.as_str() == "intrinsic") else {
                continue;
            };
            let Some(first) = attr.args.first() else { continue };
            let AttrValue::String { value } = &first.value else { continue };
            let symbol = sym(value);
            out.entry((module_sym, *name)).or_insert(symbol);
            if params.iter().any(|p| p.default.is_some()) {
                let defs: DefaultArgs = params.iter()
                    .map(|p| p.default.as_ref().map(|d| (**d).clone()))
                    .collect();
                defaults.entry(symbol).or_insert(defs);
            }
        }
    }

    (out, defaults)
}

fn ast_literal_to_ir_expr(expr: &ast::Expr) -> IrExpr {
    use almide_lang::ast::ExprKind;
    let (kind, ty) = match &expr.kind {
        ExprKind::Int { value, .. } => {
            let n = value.as_i64().unwrap_or_else(|| {
                value.as_f64().map(|f| f as i64).unwrap_or(0)
            });
            (IrExprKind::LitInt { value: n }, Ty::Int)
        }
        ExprKind::Float { value, .. } => (
            IrExprKind::LitFloat { value: *value },
            Ty::Float,
        ),
        ExprKind::Bool { value } => (
            IrExprKind::LitBool { value: *value },
            Ty::Bool,
        ),
        ExprKind::String { value, .. } => (
            IrExprKind::LitStr { value: value.clone() },
            Ty::String,
        ),
        _ => return IrExpr::default(),
    };
    IrExpr { kind, ty, span: expr.span, def_id: None }
}
