use std::collections::HashSet;
use almide_ir::*;
use almide_ir::visit_mut::{IrMutVisitor, walk_expr_mut, walk_stmt_mut};
use almide_base::intern::sym;
use super::pass::{NanoPass, PassResult, Postcondition, Target};

#[derive(Debug)]
pub struct ResolveCallsPass;

impl NanoPass for ResolveCallsPass {
    fn name(&self) -> &str { "ResolveCalls" }

    fn targets(&self) -> Option<Vec<Target>> {
        None
    }

    fn run_before(&self) -> Vec<&'static str> { vec!["BorrowInsertion", "IntrinsicLowering", "EggSaturation"] }

    fn postconditions(&self) -> Vec<Postcondition> {
        vec![Postcondition::Custom(verify_all_calls_resolved)]
    }

    fn run(&self, mut program: IrProgram, _target: Target) -> PassResult {
        let symbols = SymbolTable::build(&program);

        struct Rewriter<'a> { symbols: &'a SymbolTable, minted: Vec<(almide_base::intern::Sym, (almide_base::intern::Sym, almide_base::intern::Sym))> }
        impl<'a> IrMutVisitor for Rewriter<'a> {
            fn visit_expr_mut(&mut self, expr: &mut IrExpr) {
                walk_expr_mut(self, expr);
                if let IrExprKind::Call { target, .. } = &mut expr.kind {
                    if let CallTarget::Module { module, func, .. } = target {
                        let m = module.as_str();
                        let f = func.as_str();
                        let is_stdlib = almide_lang::stdlib_info::is_any_stdlib(m);
                        let bundled_has = self.symbols.module_has_fn(m, f);
                        let has_override = self.symbols.has_codegen_override(m, f);
                        if is_stdlib && bundled_has && !has_override {
                            let mangled = format!(
                                "almide_rt_{}_{}",
                                m.replace('.', "_"),
                                f.replace('.', "_"),
                            );
                            self.minted.push((sym(&mangled), (*module, *func)));
                            *target = CallTarget::Named { name: sym(&mangled) };
                        }
                    }
                }
            }
            fn visit_stmt_mut(&mut self, stmt: &mut IrStmt) {
                walk_stmt_mut(self, stmt);
            }
        }
        let mut rw = Rewriter { symbols: &symbols, minted: Vec::new() };
        for func in &mut program.functions {
            rw.visit_expr_mut(&mut func.body);
        }
        for tl in &mut program.top_lets {
            rw.visit_expr_mut(&mut tl.value);
        }
        for mi in 0..program.modules.len() {
            for fi in 0..program.modules[mi].functions.len() {
                let mut body = std::mem::replace(
                    &mut program.modules[mi].functions[fi].body,
                    IrExpr { kind: IrExprKind::Unit, ty: almide_lang::types::Ty::Unit, span: None, def_id: None },
                );
                rw.visit_expr_mut(&mut body);
                program.modules[mi].functions[fi].body = body;
            }
            for ti in 0..program.modules[mi].top_lets.len() {
                let mut val = std::mem::replace(
                    &mut program.modules[mi].top_lets[ti].value,
                    IrExpr { kind: IrExprKind::Unit, ty: almide_lang::types::Ty::Unit, span: None, def_id: None },
                );
                rw.visit_expr_mut(&mut val);
                program.modules[mi].top_lets[ti].value = val;
            }
        }
        program.codegen_annotations.minted_call_symbols.extend(rw.minted);
        PassResult { program, changed: true }
    }
}

fn verify_all_calls_resolved(program: &IrProgram) -> Vec<String> {
    use almide_ir::visit::{IrVisitor, walk_expr, walk_stmt};

    struct CallChecker<'a> {
        symbols: &'a SymbolTable,
        in_fn: Option<String>,
        violations: Vec<String>,
    }
    impl<'a> IrVisitor for CallChecker<'a> {
        fn visit_expr(&mut self, expr: &IrExpr) {
            if let IrExprKind::Call { target, .. } = &expr.kind {
                if let CallTarget::Module { module, func, .. } = target {
                    let m = module.as_str();
                    let f = func.as_str();
                    let is_stdlib = almide_lang::stdlib_info::is_any_stdlib(m);
                    let resolved = if is_stdlib {
                        self.symbols.module_has_fn(m, f) || bundled_has_fn(m, f)
                    } else if self.symbols.has_user_module(m) {
                        self.symbols.module_has_fn(m, f)
                    } else {
                        true
                    };
                    if !resolved {
                        self.violations.push(format!(
                            "[ResolveCalls] Unresolved call: {}.{} (in {})",
                            m, f,
                            self.in_fn.as_deref().unwrap_or("<unknown>"),
                        ));
                    }
                }
            }
            walk_expr(self, expr);
        }
        fn visit_stmt(&mut self, stmt: &IrStmt) {
            walk_stmt(self, stmt);
        }
    }

    let symbols = SymbolTable::build(program);
    let mut checker = CallChecker {
        symbols: &symbols,
        in_fn: None,
        violations: Vec::new(),
    };

    for func in &program.functions {
        checker.in_fn = Some(func.name.to_string());
        checker.visit_expr(&func.body);
    }
    for (i, tl) in program.top_lets.iter().enumerate() {
        checker.in_fn = Some(format!("top_let[{}]", i));
        checker.visit_expr(&tl.value);
    }
    for module in &program.modules {
        let mod_name = module.name.to_string();
        for func in &module.functions {
            checker.in_fn = Some(format!("{}::{}", mod_name, func.name));
            checker.visit_expr(&func.body);
        }
        for (i, tl) in module.top_lets.iter().enumerate() {
            checker.in_fn = Some(format!("{}::top_let[{}]", mod_name, i));
            checker.visit_expr(&tl.value);
        }
    }

    checker.violations
}

struct SymbolTable {
    user_modules: std::collections::HashMap<String, HashSet<String>>,
    codegen_override: HashSet<(String, String)>,
}

impl SymbolTable {
    fn build(program: &IrProgram) -> Self {
        let mut user_modules = std::collections::HashMap::new();
        let mut codegen_override: HashSet<(String, String)> = HashSet::new();
        for module in &program.modules {
            let name = module.name.to_string();
            let funcs: HashSet<String> = module.functions.iter()
                .filter(|f| !f.is_test)
                .map(|f| f.name.to_string())
                .collect();
            for f in &module.functions {
                if f.attrs.iter().any(|a|
                    matches!(a.name.as_str(), "inline_rust" | "wasm_intrinsic"))
                {
                    codegen_override.insert((name.clone(), f.name.to_string()));
                }
            }
            user_modules.insert(name, funcs);
        }
        Self { user_modules, codegen_override }
    }

    fn has_user_module(&self, name: &str) -> bool {
        self.user_modules.contains_key(name)
    }

    fn module_has_fn(&self, module: &str, func: &str) -> bool {
        self.user_modules.get(module)
            .map(|fs| fs.contains(func))
            .unwrap_or(false)
    }

    fn has_codegen_override(&self, module: &str, func: &str) -> bool {
        self.codegen_override.contains(&(module.to_string(), func.to_string()))
    }
}

fn bundled_has_fn(module: &str, func: &str) -> bool {
    use almide_lang::ast::Decl;
    let Some(source) = almide_lang::stdlib_info::bundled_source(module) else {
        return false;
    };
    let Some(program) = almide_lang::parse_cached(source) else { return false; };
    program.decls.iter().any(|decl| {
        matches!(decl, Decl::Fn { name, .. } if name.as_str() == func)
    })
}
