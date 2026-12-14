pub(crate) fn body_breaks_or_continues(stmts: &[IrStmt]) -> bool {
    use almide_ir::visit::{walk_expr, IrVisitor};
    struct Scan {
        found: bool,
    }
    impl IrVisitor for Scan {
        fn visit_expr(&mut self, e: &IrExpr) {
            match &e.kind {
                IrExprKind::Break | IrExprKind::Continue => self.found = true,
                IrExprKind::ForIn { .. } | IrExprKind::While { .. } => {}
                _ => walk_expr(self, e),
            }
        }
    }
    let mut s = Scan { found: false };
    for stmt in stmts {
        s.visit_stmt(stmt);
    }
    s.found
}

pub(crate) fn loop_reassigned_vars(body: &IrExpr) -> std::collections::HashSet<VarId> {
    use almide_ir::visit::{walk_expr, IrVisitor};
    struct Scan {
        in_loop: u32,
        found: std::collections::HashSet<VarId>,
    }
    impl IrVisitor for Scan {
        fn visit_stmt(&mut self, stmt: &IrStmt) {
            if self.in_loop > 0 {
                if let IrStmtKind::Assign { var, .. } = &stmt.kind {
                    self.found.insert(*var);
                }
            }
            almide_ir::visit::walk_stmt(self, stmt);
        }
        fn visit_expr(&mut self, e: &IrExpr) {
            match &e.kind {
                IrExprKind::ForIn { .. } | IrExprKind::While { .. } => {
                    self.in_loop += 1;
                    walk_expr(self, e);
                    self.in_loop -= 1;
                }
                _ => walk_expr(self, e),
            }
        }
    }
    let mut s = Scan { in_loop: 0, found: std::collections::HashSet::new() };
    s.visit_expr(body);
    s.found
}

pub(crate) fn reassigned_vars(body: &IrExpr) -> std::collections::HashSet<VarId> {
    use almide_ir::visit::IrVisitor;
    struct Scan(std::collections::HashSet<VarId>);
    impl IrVisitor for Scan {
        fn visit_stmt(&mut self, stmt: &IrStmt) {
            if let IrStmtKind::Assign { var, .. } = &stmt.kind {
                self.0.insert(*var);
            }
            almide_ir::visit::walk_stmt(self, stmt);
        }
    }
    let mut s = Scan(std::collections::HashSet::new());
    s.visit_expr(body);
    s.0
}

pub(crate) fn vars_bound_in(stmts: &[IrStmt]) -> std::collections::HashSet<VarId> {
    use almide_ir::visit::{walk_stmt, IrVisitor};
    struct Scan(std::collections::HashSet<VarId>);
    impl IrVisitor for Scan {
        fn visit_stmt(&mut self, stmt: &IrStmt) {
            if let IrStmtKind::Bind { var, .. } = &stmt.kind {
                self.0.insert(*var);
            }
            walk_stmt(self, stmt);
        }
    }
    let mut s = Scan(std::collections::HashSet::new());
    for stmt in stmts {
        s.visit_stmt(stmt);
    }
    s.0
}

pub(crate) fn body_reassigns_heap(stmts: &[IrStmt], rebinds_locally: impl Fn(VarId) -> bool) -> bool {
    use almide_ir::visit::{walk_expr, walk_stmt, IrVisitor};
    struct Scan {
        found: bool,
    }
    impl IrVisitor for Scan {
        fn visit_stmt(&mut self, stmt: &IrStmt) {
            if self.found {
                return;
            }
            if let IrStmtKind::Assign { value, .. } = &stmt.kind {
                if is_heap_ty(&value.ty) {
                    self.found = true;
                    return;
                }
            }
            walk_stmt(self, stmt);
        }
        fn visit_expr(&mut self, e: &IrExpr) {
            if self.found {
                return;
            }
            match &e.kind {
                IrExprKind::ForIn { .. } | IrExprKind::While { .. } => {}
                _ => walk_expr(self, e),
            }
        }
    }
    let mut s = Scan { found: false };
    let mut bound = std::collections::HashSet::new();
    for stmt in stmts {
        match &stmt.kind {
            IrStmtKind::Assign { var, value } if bound.contains(var) && rebinds_locally(*var) => s.visit_expr(value),
            _ => s.visit_stmt(stmt),
        }
        if let IrStmtKind::Bind { var, .. } = &stmt.kind {
            bound.insert(*var);
        }
    }
    s.found
}

pub(crate) fn body_reads_var_field(body: &[IrStmt], v: VarId) -> bool {
    use almide_ir::visit::{walk_expr, IrVisitor};
    struct Scan {
        v: VarId,
        found: bool,
    }
    impl IrVisitor for Scan {
        fn visit_expr(&mut self, e: &IrExpr) {
            if self.found {
                return;
            }
            let obj = match &e.kind {
                IrExprKind::Member { object, .. } => Some(object),
                IrExprKind::TupleIndex { object, .. } => Some(object),
                _ => None,
            };
            if let Some(o) = obj {
                if matches!(&o.kind, IrExprKind::Var { id } if *id == self.v) {
                    self.found = true;
                    return;
                }
            }
            walk_expr(self, e);
        }
    }
    let mut s = Scan { v, found: false };
    for stmt in body {
        s.visit_stmt(stmt);
    }
    s.found
}

pub(crate) fn find_var_ty(stmts: &[IrStmt], var: VarId) -> Option<Ty> {
    use almide_ir::visit::{walk_expr, IrVisitor};
    struct Find {
        var: VarId,
        ty: Option<Ty>,
    }
    impl IrVisitor for Find {
        fn visit_expr(&mut self, e: &IrExpr) {
            if self.ty.is_some() {
                return;
            }
            if let IrExprKind::Var { id } = &e.kind {
                if *id == self.var {
                    self.ty = Some(e.ty.clone());
                    return;
                }
            }
            walk_expr(self, e);
        }
    }
    let mut f = Find { var, ty: None };
    for stmt in stmts {
        if f.ty.is_some() {
            break;
        }
        f.visit_stmt(stmt);
    }
    f.ty
}

fn is_numeric_module(module: &str) -> bool {
    matches!(
        module,
        "int" | "float" | "int8" | "int16" | "int32" | "int64"
            | "uint8" | "uint16" | "uint32" | "uint64" | "float32" | "float64"
    )
}

pub fn is_self_host_option_module_fn(module: &str, func: &str) -> bool {
    let func = base_stdlib_fn_name(func);
    let cell = func.strip_prefix("__").unwrap_or(func);
    if is_numeric_module(module)
        && (cell.starts_with("to_") || cell.starts_with("from_"))
        && cell.ends_with("_checked")
    {
        return true;
    }
    match module {
        "list" => {
            matches!(func, "get" | "first" | "last" | "index_of" | "binary_search" | "max" | "min" | "find" | "find_int_str" | "find_index" | "reduce" | "fold" | "get_str" | "first_str" | "last_str" | "pop")
        }
        "string" => matches!(func, "index_of" | "last_index_of" | "codepoint" | "first" | "last" | "get" | "strip_prefix" | "strip_suffix"),
        "bytes" => matches!(func, "get" | "index_of"),
        "matrix" => matches!(func, "get" | "from_bytes_f16_le" | "from_bytes_f32_le" | "from_bytes_f64_le"),
        "regex" => matches!(func, "find" | "captures"),
        "random" => func == "choice",
        "env" => func == "get",
        "result" => matches!(func, "to_option" | "to_err_option"),
        "option" => matches!(func, "map" | "filter" | "flat_map" | "or_else" | "flatten" | "zip" | "collect" | "collect_map"),
        "map" => matches!(func, "get" | "find"),
        "http" => matches!(func, "__http_response_header" | "poll"),
        "value" => matches!(
            func,
            "get" | "get_string" | "get_int" | "get_float" | "get_bool" | "get_array" | "get_object"
                | "get_path"
        ),
        _ => false,
    }
}

fn sym(s: &str) -> almide_lang::intern::Sym {
    almide_lang::intern::sym(s)
}

fn lit_str(s: &str) -> IrExpr {
    IrExpr { kind: IrExprKind::LitStr { value: s.to_string() }, ty: Ty::String, span: None, def_id: None }
}

fn concat_all(parts: Vec<IrExpr>) -> IrExpr {
    let mut acc = lit_str("");
    for p in parts {
        acc = IrExpr {
            kind: IrExprKind::BinOp {
                op: almide_ir::BinOp::ConcatStr,
                left: Box::new(acc),
                right: Box::new(p),
            },
            ty: Ty::String,
            span: None,
            def_id: None,
        };
    }
    acc
}

fn to_string_call(module: &str, func: &str, value: IrExpr) -> IrExpr {
    IrExpr {
        kind: IrExprKind::Call {
            target: CallTarget::Module { module: sym(module), func: sym(func), def_id: None },
            args: vec![value],
            type_args: Vec::new(),
        },
        ty: Ty::String,
        span: None,
        def_id: None,
    }
}

fn resolve_aggregate(
    ty: &Ty,
    registry: &RecordLayouts,
) -> Option<(Option<String>, bool, Vec<(Option<String>, Ty)>)> {
    match ty {
        Ty::Tuple(elems) => {
            Some((None, true, elems.iter().map(|t| (None, t.clone())).collect()))
        }
        Ty::Record { fields } => Some((
            None,
            false,
            fields.iter().map(|(n, t)| (Some(n.as_str().to_string()), t.clone())).collect(),
        )),
        Ty::Named(name, args) => {
            let (generics, decl_fields) = registry.get(name.as_str())?;
            let mut subst: HashMap<almide_lang::intern::Sym, Ty> = HashMap::new();
            for (g, a) in generics.iter().zip(args.iter()) {
                subst.insert(*g, a.clone());
            }
            let fields = decl_fields
                .iter()
                .map(|(n, t)| (Some(n.as_str().to_string()), calls::subst_type_var(t, &subst)))
                .collect();
            Some((Some(name.as_str().to_string()), false, fields))
        }
        _ => None,
    }
}

fn display_aggregate(obj: &IrExpr, ty: &Ty, registry: &RecordLayouts) -> Option<IrExpr> {
    let (type_name, is_tuple, fields) = resolve_aggregate(ty, registry)?;
    let mut parts: Vec<IrExpr> = Vec::new();
    if is_tuple {
        parts.push(lit_str("("));
    } else {
        let name = type_name?;
        let shown = almide_ir::declared_type_name(&name);
        parts.push(lit_str(&format!("{shown} {{ ")));
    }
    for (idx, (fname, fty)) in fields.iter().enumerate() {
        if idx > 0 {
            parts.push(lit_str(", "));
        }
        if let Some(fname) = fname {
            parts.push(lit_str(&format!("{fname}: ")));
        }
        let access = if is_tuple {
            IrExpr {
                kind: IrExprKind::TupleIndex { object: Box::new(obj.clone()), index: idx },
                ty: fty.clone(),
                span: None,
                def_id: None,
            }
        } else {
            IrExpr {
                kind: IrExprKind::Member {
                    object: Box::new(obj.clone()),
                    field: sym(fname.as_deref().unwrap_or("")),
                },
                ty: fty.clone(),
                span: None,
                def_id: None,
            }
        };
        parts.push(display_value(&access, registry)?);
    }
    parts.push(lit_str(if is_tuple { ")" } else { " }" }));
    Some(concat_all(parts))
}

fn display_value(expr: &IrExpr, registry: &RecordLayouts) -> Option<IrExpr> {
    if matches!(expr.ty, Ty::Record { .. } | Ty::Tuple(_) | Ty::Named(..))
        && resolve_aggregate(&expr.ty, registry).is_some()
    {
        return display_aggregate(expr, &expr.ty, registry);
    }
    let (module, func) = display_leaf_call(&expr.ty)?;
    Some(to_string_call(module, func, expr.clone()))
}

fn display_leaf_call(ty: &Ty) -> Option<(&'static str, &'static str)> {
    match ty {
        Ty::Int
        | Ty::Int8
        | Ty::Int16
        | Ty::Int32
        | Ty::Int64
        | Ty::UInt8
        | Ty::UInt16
        | Ty::UInt32 => Some(("int", "to_string")),
        Ty::Bool => Some(("bool", "to_string")),
        Ty::Float => Some(("float", "to_string_compound")),
        Ty::String => Some(("string", "quote")),
        _ => interp_to_string_call(ty),
    }
}

fn interp_set_to_string(elem: &Ty) -> (&'static str, &'static str) {
    match elem {
        Ty::Int => ("set", "to_string"),
        Ty::String => ("set", "to_string_s"),
        _ => ("set", "to_string_x"),
    }
}

fn interp_map_to_string(k: &Ty, v: &Ty) -> (&'static str, &'static str) {
    use almide_lang::types::constructor::TypeConstructorId;
    match (k, v) {
                (Ty::String, Ty::Int) => ("map", "to_string"),
                (Ty::String, Ty::String) => ("map", "to_string_ss"),
                (Ty::String, Ty::Bool) => ("map", "to_string_sb"),
                (Ty::String, Ty::Float) => ("map", "to_string_sf"),
                (Ty::String, Ty::Applied(TypeConstructorId::List, b))
                    if b.len() == 1
                        && matches!(&b[0], Ty::Applied(TypeConstructorId::Option, o)
                            if o.len() == 1 && matches!(o[0], Ty::Int)) =>
                {
                    ("map", "to_string_mlo")
                }
                (Ty::Int, Ty::String) => ("map", "to_string_ivh"),
                (Ty::Int, Ty::Float) => ("map", "to_string_if"),
                (Ty::String, Ty::Applied(TypeConstructorId::List, b))
                    if b.len() == 1 && matches!(b[0], Ty::Int) =>
                {
                    ("map", "to_string_hval")
                }
                _ => ("map", "to_string_x"),
            }
}

fn interp_list_nested_elem(inner: &Ty) -> (&'static str, &'static str) {
    use almide_lang::types::constructor::TypeConstructorId;
    match inner {
        Ty::Applied(TypeConstructorId::List, inner)
            if inner.len() == 1 && matches!(inner[0], Ty::Int) =>
        {
            ("list", "to_string_ll")
        }
        Ty::Applied(TypeConstructorId::List, inner)
            if inner.len() == 1 && matches!(inner[0], Ty::Float) =>
        {
            ("list", "to_string_llf")
        }
        Ty::Applied(TypeConstructorId::Option, inner)
            if inner.len() == 1 && matches!(inner[0], Ty::Int) =>
        {
            ("list", "to_string_lo")
        }
        Ty::Applied(TypeConstructorId::Option, inner)
            if inner.len() == 1 && matches!(inner[0], Ty::Bool) =>
        {
            ("list", "to_string_lob")
        }
        Ty::Applied(TypeConstructorId::Result, inner)
            if inner.len() == 2
                && matches!(inner[0], Ty::Int)
                && matches!(inner[1], Ty::String) =>
        {
            ("list", "to_string_lr")
        }
        _ => ("list", "to_string_x"),
    }
}

fn interp_list_map_elem(inner: &Ty) -> (&'static str, &'static str) {
    use almide_lang::types::constructor::TypeConstructorId;
    match inner {
        Ty::Applied(TypeConstructorId::Map, kv)
            if kv.len() == 2 && matches!(kv[0], Ty::String)
                && matches!(&kv[1], Ty::Applied(TypeConstructorId::List, b)
                    if b.len() == 1
                        && matches!(&b[0], Ty::Applied(TypeConstructorId::Option, o)
                            if o.len() == 1 && matches!(o[0], Ty::Int))) =>
        {
            ("list", "to_string_lmlo")
        }
        Ty::Applied(TypeConstructorId::Map, kv)
            if kv.len() == 2 && matches!(kv[0], Ty::String)
                && matches!(&kv[1], Ty::Applied(TypeConstructorId::List, b)
                    if b.len() == 1 && matches!(b[0], Ty::Int)) =>
        {
            ("list", "to_string_lmh")
        }
        _ => ("list", "to_string_x"),
    }
}

fn interp_to_string_call(ty: &Ty) -> Option<(&'static str, &'static str)> {
    use almide_lang::types::constructor::TypeConstructorId;
    Some(match ty {
        Ty::Int
        | Ty::Int8
        | Ty::Int16
        | Ty::Int32
        | Ty::Int64
        | Ty::UInt8
        | Ty::UInt16
        | Ty::UInt32 => ("int", "to_string"),
        Ty::UInt64 => ("uint64", "to_string"),
        Ty::Bool => ("bool", "to_string"),
        Ty::Float | Ty::Float64 => ("float", "to_string_compound"),
        Ty::Float32 => ("float32", "to_string_compound"),
        Ty::Applied(TypeConstructorId::List, args) if args.len() == 1 => {
            interp_list_to_string(&args[0])
        }
        Ty::Applied(TypeConstructorId::Option, args) if args.len() == 1 => {
            interp_option_to_string(&args[0])
        }
        Ty::Applied(TypeConstructorId::Result, args) if args.len() == 2 => {
            interp_result_to_string(&args[0], &args[1])
        }
        Ty::Applied(TypeConstructorId::Set, args) if args.len() == 1 => {
            interp_set_to_string(&args[0])
        }
        Ty::Applied(TypeConstructorId::Map, args) if args.len() == 2 => {
            interp_map_to_string(&args[0], &args[1])
        }
        _ => ("compound", "to_string"),
    })
}

fn interp_list_to_string(inner: &Ty) -> (&'static str, &'static str) {
    use almide_lang::types::constructor::TypeConstructorId;
    match inner {
        Ty::Int => ("list", "to_string"),
        Ty::Float => ("list", "to_string_f"),
        Ty::Bool => ("list", "to_string_b"),
        Ty::String => ("list", "to_string_s"),
        Ty::Applied(
            TypeConstructorId::List | TypeConstructorId::Option | TypeConstructorId::Result,
            _,
        ) => interp_list_nested_elem(inner),
        Ty::Applied(TypeConstructorId::Map, _) => interp_list_map_elem(inner),
        Ty::Tuple(ts)
            if ts.len() == 2 && matches!(ts[0], Ty::String) && matches!(ts[1], Ty::Int) =>
        {
            ("list", "to_string_lsi")
        }
        _ => ("list", "to_string_x"),
    }
    }