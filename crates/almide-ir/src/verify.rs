use super::*;
use super::visit::{IrVisitor, walk_expr, walk_stmt, walk_pattern};
use almide_lang::types::Ty;

/// An internal compiler error detected by IR verification.
#[derive(Debug)]
pub struct IrVerifyError {
    pub message: String,
    pub fn_name: String,
    pub span: Option<Span>,
}

impl std::fmt::Display for IrVerifyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "IR verify: {} (in {})", self.message, self.fn_name)?;
        if let Some(s) = &self.span {
            write!(f, " at line {}", s.line)?;
        }
        Ok(())
    }
}

struct KnownNames {
    module_functions: std::collections::HashMap<String, std::collections::HashSet<String>>,
}

struct Verifier<'a> {
    var_table: &'a VarTable,
    fn_name: String,
    in_loop: bool,
    errors: Vec<IrVerifyError>,
    known: &'a KnownNames,
    predefined: u32,
    defined_vars: std::collections::HashSet<u32>,
}

impl<'a> Verifier<'a> {
    fn err(&mut self, message: String, span: Option<Span>) {
        self.errors.push(IrVerifyError {
            message,
            fn_name: self.fn_name.clone(),
            span,
        });
    }

    fn check_var_id(&mut self, id: VarId, span: Option<Span>) {
        if (id.0 as usize) >= self.var_table.len() {
            self.err(
                format!("VarId({}) out of bounds (table size: {})", id.0, self.var_table.len()),
                span,
            );
        }
    }

    fn define_var(&mut self, id: VarId) {
        if id.0 >= self.predefined {
            self.defined_vars.insert(id.0);
        }
    }

    fn check_var_defined(&mut self, id: VarId, span: Option<Span>) {
        if (id.0 as usize) >= self.var_table.len() {
            return;
        }
        if id.0 >= self.predefined && !self.defined_vars.contains(&id.0) {
            self.err(
                format!("VarId({}) used but never defined (no Bind/param/pattern)", id.0),
                span,
            );
        }
    }

}

impl<'a> Verifier<'a> {
    fn check_loop_context(&mut self, expr: &IrExpr) {
        if !self.in_loop {
            let kind = if matches!(expr.kind, IrExprKind::Break) { "break" } else { "continue" };
            self.err(format!("{} outside of loop", kind), expr.span);
        }
    }

    fn walk_in_loop(&mut self, expr: &IrExpr) {
        let prev = self.in_loop;
        self.in_loop = true;
        walk_expr(self, expr);
        self.in_loop = prev;
    }

    fn define_loop_vars(&mut self, var: VarId, var_tuple: Option<&Vec<VarId>>, span: Option<Span>) {
        self.check_var_id(var, span);
        self.define_var(var);
        for v in var_tuple.into_iter().flatten() {
            self.check_var_id(*v, span);
            self.define_var(*v);
        }
    }

    fn define_lambda_params(&mut self, params: &[(VarId, Ty)], span: Option<Span>) {
        for (var, _) in params {
            self.check_var_id(*var, span);
            self.define_var(*var);
        }
    }

    fn check_call_target(&mut self, target: &CallTarget, span: Option<Span>) {
        let CallTarget::Module { module, func, .. } = target else { return };
        let absent = self
            .known
            .module_functions
            .get::<str>(module)
            .is_some_and(|funcs| !funcs.contains::<str>(func));
        if absent {
            self.err(format!("call to unknown function '{}.{}'", module, func), span);
        }
    }

    fn check_indexing(&mut self, object: &IrExpr, want_map: bool, span: Option<Span>) {
        if is_unresolved(&object.ty) || object.ty.is_map() == want_map {
            return;
        }
        let message = if want_map {
            format!("MapAccess used on non-Map type '{}'", object.ty.display())
        } else {
            "IndexAccess used on Map type (should be MapAccess)".to_string()
        };
        self.err(message, span);
    }
}

impl<'a> IrVisitor for Verifier<'a> {
    fn visit_expr(&mut self, expr: &IrExpr) {
        match &expr.kind {
            IrExprKind::Var { id } => {
                self.check_var_id(*id, expr.span);
                self.check_var_defined(*id, expr.span);
            }

            IrExprKind::BinOp { op, left, right } => {
                verify_binop_types(*op, left, right, self, expr.span);
            }
            IrExprKind::UnOp { op, operand } => {
                verify_unop_types(*op, operand, self, expr.span);
            }

            IrExprKind::Break | IrExprKind::Continue => self.check_loop_context(expr),

            IrExprKind::ForIn { var, var_tuple, .. } => {
                self.define_loop_vars(*var, var_tuple.as_ref(), expr.span);
                self.walk_in_loop(expr);
                return;
            }
            IrExprKind::While { .. } => {
                self.walk_in_loop(expr);
                return;
            }

            IrExprKind::Lambda { params, .. } => self.define_lambda_params(params, expr.span),

            IrExprKind::Call { target, .. } => self.check_call_target(target, expr.span),

            IrExprKind::IndexAccess { object, .. } => self.check_indexing(object, false, expr.span),
            IrExprKind::MapAccess { object, .. } => self.check_indexing(object, true, expr.span),

            _ => {}
        }

        walk_expr(self, expr);
    }

    fn visit_stmt(&mut self, stmt: &IrStmt) {
        match &stmt.kind {
            IrStmtKind::Bind { var, .. } => {
                self.check_var_id(*var, stmt.span);
                self.define_var(*var);
            }
            IrStmtKind::Assign { var, .. } => {
                self.check_var_id(*var, stmt.span);
            }
            IrStmtKind::IndexAssign { target, .. } => {
                self.check_var_id(*target, stmt.span);
            }
            IrStmtKind::MapInsert { target, .. } => {
                self.check_var_id(*target, stmt.span);
            }
            IrStmtKind::FieldAssign { target, .. } => {
                self.check_var_id(*target, stmt.span);
            }
            _ => {}
        }

        walk_stmt(self, stmt);
    }

    fn visit_pattern(&mut self, pat: &IrPattern) {
        match pat {
            IrPattern::Bind { var, .. } => {
                self.check_var_id(*var, None);
                self.define_var(*var);
            }
            _ => {}
        }
        walk_pattern(self, pat);
    }
}

/// Verify IR integrity for the main program. Returns errors found.
/// Intended for debug builds — call after optimization, before monomorphization.
pub fn verify_program(program: &IrProgram) -> Vec<IrVerifyError> {
    let mut errors = Vec::new();
    let known = KnownNames {
        module_functions: collect_known_module_functions(program),
    };

    verify_type_decls(&program.type_decls, "", &mut errors);
    for f in &program.functions {
        verify_function(f, &program.var_table, &f.name, &known, &mut errors);
    }
    for tl in &program.top_lets {
        verify_top_let(tl, &program.var_table, "<top-level>".into(), &known, &mut errors);
    }

    for m in &program.modules {
        verify_module(m, &program.var_table, &known, &mut errors);
    }
    verify_binder_ownership(program, &mut errors);

    errors
}

fn verify_binder_ownership(program: &IrProgram, errors: &mut Vec<IrVerifyError>) {
    let mut owner: std::collections::HashMap<(String, VarId), String> = std::collections::HashMap::new();
    let mut claim = |table: &str, id: VarId, scope: &str, span: Option<Span>, errors: &mut Vec<IrVerifyError>| {
        match owner.get(&(table.to_string(), id)) {
            Some(first) if first != scope => errors.push(IrVerifyError {
                message: format!("VarId({}) is bound in two functions: '{}' and '{}'", id.0, first, scope),
                fn_name: scope.to_string(),
                span,
            }),
            Some(_) => {}
            None => {
                owner.insert((table.to_string(), id), scope.to_string());
            }
        }
    };
    let mut scan = |table: &str, f: &IrFunction, scope: String, errors: &mut Vec<IrVerifyError>| {
        for p in &f.params {
            claim(table, p.var, &scope, None, errors);
        }
        let mut bound: Vec<VarId> = super::free_vars::bound_vars(&f.body).into_iter().collect();
        bound.sort_by_key(|v| v.0);
        for v in bound {
            claim(table, v, &scope, f.body.span, errors);
        }
    };
    for f in &program.functions {
        scan("", f, f.name.to_string(), errors);
    }
    for m in &program.modules {
        let table = if m.var_table.entries.is_empty() { String::new() } else { m.name.to_string() };
        for f in &m.functions {
            scan(&table, f, format!("{}::{}", m.name, f.name), errors);
        }
    }
}

fn collect_known_module_functions(
    program: &IrProgram,
) -> std::collections::HashMap<String, std::collections::HashSet<String>> {
    let mut known = std::collections::HashMap::new();
    for m in &program.modules {
        if almide_lang::stdlib_info::is_bundled_module(m.name.as_str()) {
            continue;
        }
        known
            .entry(m.name.to_string())
            .or_insert_with(std::collections::HashSet::new)
            .extend(module_call_surface(m));
    }
    known
}

fn module_call_surface(m: &IrModule) -> std::collections::HashSet<String> {
    let mut funcs: std::collections::HashSet<String> =
        m.functions.iter().map(|f| f.name.to_string()).collect();
    let bases: Vec<String> = funcs
        .iter()
        .filter_map(|n| crate::mono_instance_base(n).map(str::to_string))
        .collect();
    funcs.extend(bases);
    funcs.extend(m.exports.iter().filter_map(|e| match e {
        crate::IrExport::Function { name, .. } => Some(name.to_string()),
        _ => None,
    }));
    funcs
}

fn verify_module(
    m: &IrModule,
    program_vt: &VarTable,
    known: &KnownNames,
    errors: &mut Vec<IrVerifyError>,
) {
    verify_type_decls(&m.type_decls, &m.name, errors);
    let vt: &VarTable = if m.var_table.entries.is_empty() { program_vt } else { &m.var_table };
    for f in &m.functions {
        let qual_name = format!("{}.{}", m.name, f.name);
        verify_function(f, vt, &qual_name, known, errors);
    }
    for tl in &m.top_lets {
        verify_top_let(tl, vt, format!("{}.<top-level>", m.name), known, errors);
    }
}

fn verify_top_let(
    tl: &IrTopLet,
    var_table: &VarTable,
    fn_name: String,
    known: &KnownNames,
    errors: &mut Vec<IrVerifyError>,
) {
    let mut v = Verifier {
        var_table,
        fn_name,
        in_loop: false,
        errors: Vec::new(),
        known,
        predefined: var_table.len() as u32,
        defined_vars: std::collections::HashSet::new(),
    };
    v.check_var_id(tl.var, None);
    v.visit_expr(&tl.value);
    errors.append(&mut v.errors);
}

fn verify_function(
    f: &IrFunction,
    var_table: &VarTable,
    name: &str,
    known: &KnownNames,
    errors: &mut Vec<IrVerifyError>,
) {
    let mut v = Verifier {
        var_table,
        fn_name: name.to_string(),
        in_loop: false,
        errors: Vec::new(),
        known,
        predefined: var_table.len() as u32,
        defined_vars: std::collections::HashSet::new(),
    };

    let mut seen_param_ids = std::collections::HashSet::new();
    for p in &f.params {
        v.check_var_id(p.var, None);
        if !seen_param_ids.insert(p.var.0) {
            v.err(format!("duplicate parameter VarId({}) for '{}'", p.var.0, p.name), None);
        }
    }

    v.visit_expr(&f.body);
    errors.append(&mut v.errors);
}

fn verify_type_decls(decls: &[IrTypeDecl], module: &str, errors: &mut Vec<IrVerifyError>) {
    for decl in decls {
        let loc = if module.is_empty() { decl.name.to_string() } else { format!("{}.{}", module, decl.name) };
        match &decl.kind {
            IrTypeDeclKind::Record { fields } => {
                let mut seen = std::collections::HashSet::new();
                for f in fields {
                    if !seen.insert(&f.name) {
                        errors.push(IrVerifyError {
                            message: format!("duplicate field '{}' in record type", f.name),
                            fn_name: loc.clone(),
                            span: None,
                        });
                    }
                }
            }
            IrTypeDeclKind::Variant { cases, .. } => {
                let mut seen = std::collections::HashSet::new();
                for c in cases {
                    if !seen.insert(&c.name) {
                        errors.push(IrVerifyError {
                            message: format!("duplicate variant case '{}'", c.name),
                            fn_name: loc.clone(),
                            span: None,
                        });
                    }
                }
            }
            IrTypeDeclKind::Alias { .. } => {}
        }
    }
}

fn verify_binop_types(op: BinOp, left: &IrExpr, right: &IrExpr, v: &mut Verifier, span: Option<Span>) {
    let lt = &left.ty;
    let rt = &right.ty;

    if is_unresolved(lt) || is_unresolved(rt) { return; }
    let fits = |t: &Ty, want: &Ty| *t == Ty::Never || ty_matches(t, want);

    let expected = match op {
        BinOp::AddInt | BinOp::SubInt | BinOp::MulInt
        | BinOp::DivInt | BinOp::ModInt | BinOp::PowInt => Some(Ty::Int),
        BinOp::AddFloat | BinOp::SubFloat | BinOp::MulFloat
        | BinOp::DivFloat | BinOp::PowFloat => Some(Ty::Float),
        BinOp::ConcatStr => Some(Ty::String),
        _ => None,
    };

    if let Some(expected_ty) = expected {
        if !fits(lt, &expected_ty) || !fits(rt, &expected_ty) {
            v.err(
                format!(
                    "{:?} expects {} operands, got {} and {}",
                    op, expected_ty.display(), lt.display(), rt.display()
                ),
                span,
            );
        }
    }

    if matches!(op, BinOp::And | BinOp::Or)
        && (!fits(lt, &Ty::Bool) || !fits(rt, &Ty::Bool))
    {
        v.err(
            format!(
                "{:?} expects Bool operands, got {} and {}",
                op, lt.display(), rt.display()
            ),
            span,
        );
    }
}

fn verify_unop_types(op: UnOp, operand: &IrExpr, v: &mut Verifier, span: Option<Span>) {
    let t = &operand.ty;
    if is_unresolved(t) { return; }

    let expected = match op {
        UnOp::NegInt => Some(Ty::Int),
        UnOp::NegFloat => Some(Ty::Float),
        UnOp::Not => Some(Ty::Bool),
    };

    if let Some(expected_ty) = expected {
        if !ty_matches(t, &expected_ty) {
            v.err(
                format!(
                    "{:?} expects {} operand, got {}",
                    op, expected_ty.display(), t.display()
                ),
                span,
            );
        }
    }
}

fn is_unresolved(ty: &Ty) -> bool {
    matches!(ty, Ty::Unknown | Ty::TypeVar(_))
}

fn ty_matches(actual: &Ty, expected: &Ty) -> bool {
    if is_unresolved(actual) { return true; }
    if expected == &Ty::Int
        && matches!(
            actual,
            Ty::Int8 | Ty::Int16 | Ty::Int32 | Ty::Int64
                | Ty::UInt8 | Ty::UInt16 | Ty::UInt32 | Ty::UInt64
        )
    {
        return true;
    }
    if expected == &Ty::Float && matches!(actual, Ty::Float32 | Ty::Float64) {
        return true;
    }
    std::mem::discriminant(actual) == std::mem::discriminant(expected)
}

include!("verify_tests.rs");
