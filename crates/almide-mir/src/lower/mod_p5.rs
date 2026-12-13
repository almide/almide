pub(crate) fn is_self_host_result_module_fn(module: &str, func: &str) -> bool {
    let func = crate::lower::base_stdlib_fn_name(func);
    matches!(
        (module, func),
        ("int", "parse")
            | ("float", "parse")
            | ("option", "to_result")
            | ("result", "collect")
            | ("result", "map")
            | ("result", "flat_map")
            | ("result", "map_err")
            | ("result", "filter")
            | ("result", "or_else")
            | ("result", "flatten")
            | ("value", "as_int")
            | ("value", "as_bool")
            | ("value", "as_float")
            | ("fan", "any_map")
            | ("datetime", "parse_iso")
    )
}

/// Does `module.func` return a materialized HEAP-Ok `Result[String, String]` (the cap-as-tag
/// DynListStr layout, both Ok and Err owning a String)? Its result is tracked in
/// `materialized_results_str` so an `Ok`/`Err` `match` over it EXECUTES reading cap@8.
pub fn is_self_host_result_str_module_fn(module: &str, func: &str) -> bool {
    let func = crate::lower::base_stdlib_fn_name(func);
    matches!(
        (module, func),
        ("value", "as_string") | ("result", "zip") | ("value", "as_array")
            | ("value", "as_object")
            | ("json", "parse")
            | ("fs", "read_text")
            | ("fs", "create_temp_dir")
            | ("fs", "create_temp_file")
            | ("env", "cwd")
            | ("fs", "read_bytes")
            | ("fs", "list_dir")
            | ("fs", "walk")
            | ("fs", "glob")
            | ("fs", "read_lines")
            | ("fs", "read_text_if_exists")
            | ("fs", "read_lines_if_exists")
            | ("fs", "read_bytes_if_exists")
            | ("fs", "fold_lines")
            | ("fs", "fold_lines_chunked")
            | ("fs", "fold_lines_range")
            | ("fs", "__fallible_fold_lines")
            | ("fs", "for_each_line")
            | ("fs", "__fallible_for_each_line")
            | ("value", "set_path")
            | ("value", "__field")
            | ("zlib", "deflate")
            | ("zlib", "deflate_level")
            | ("zlib", "compress")
            | ("zlib", "compress_level")
            | ("zlib", "gzip")
            | ("zlib", "inflate")
            | ("zlib", "decompress")
            | ("zlib", "gunzip")
            | ("hex", "decode")
            | ("base64", "decode")
            | ("base64", "decode_url")
            | ("bytes", "to_string")
            | ("fs", "stat")
            | ("fs", "write_text")
            | ("fs", "mkdir_p")
            | ("fs", "rename")
            | ("fs", "copy")
            | ("fs", "append_text")
            | ("fs", "append_bytes")
            | ("fs", "remove")
            | ("fs", "write_bytes")
            | ("fs", "remove_all")
            | ("fan", "map")
            | ("fan", "map_is")
            | ("fan", "map_ss")
            | ("fan", "map_si")
    )
}

/// Is `ty` a `value.as_array`-style Result whose Ok arm is a `List[Value]` (a heap-Ok Result with a
/// LIST-of-Value payload)? Such a Result reuses the cap@16 str-result MATCH machinery, but its DROP
/// must free the list RECURSIVELY (`Op::DropResultListValue`/`value_result_lists`), not flat
/// (`DropListStr` would leak the list's element Values). The DISTINGUISHER from `value.as_string`'s
/// `Result[String, String]` is the Ok-arm being a `List`, so the tracking is TYPE-driven (sound
/// wherever only the `ValueId` + its `ty` are known — seed_variant_param, the match subject).
pub fn is_result_listval_ty(ty: &Ty) -> bool {
    use almide_lang::types::constructor::TypeConstructorId;
    matches!(ty, Ty::Applied(TypeConstructorId::Result, a)
        if a.len() == 2 && matches!(&a[0], Ty::Applied(TypeConstructorId::List, le)
            if le.len() == 1 && is_value_ty(&le[0])))
}

#[derive(Default, Clone, PartialEq, Eq, Debug)]
pub(crate) struct DropFacts {
    pub(crate) named_route: Option<String>,
    pub(crate) list_str_result: bool,
    pub(crate) value_result: bool,
    pub(crate) value_result_list: bool,
    pub(crate) str_int_result: bool,
    pub(crate) value_int_result: bool,
    pub(crate) list_value_int_result: bool,
    pub(crate) list_str_int_result: bool,
    pub(crate) list_list_str: bool,
    pub(crate) str_str_elems: bool,
    pub(crate) flat_elems: bool,
}

#[derive(PartialEq, Eq, Clone, Copy, Debug)]
pub(crate) enum VariantShape {
    Option,
    ResultScalar,
    ResultHeapOk,
}

#[derive(PartialEq, Eq, Clone, Copy, Debug)]
pub(crate) enum ResultFamily {
    Scalar,
    HeapOk,
}

pub(crate) fn result_family(ty: &Ty) -> ResultFamily {
    use almide_lang::types::constructor::TypeConstructorId;
    let both_heap = matches!(ty, Ty::Applied(TypeConstructorId::Result, a)
        if a.len() == 2 && is_heap_ty(&a[0]) && is_heap_ty(&a[1]));
    if both_heap || is_result_unit_str_ty(ty) {
        ResultFamily::HeapOk
    } else {
        ResultFamily::Scalar
    }
}

pub(crate) fn is_self_host_materialized_result_fn(module: &str, func: &str) -> bool {
    is_self_host_result_module_fn(module, func)
        || is_self_host_result_str_module_fn(module, func)
        || crate::host_ops::host_op(module, func).is_some_and(|o| o.returns_result)
        || almide_lang::implements::surface_prim_free(module, func)
}

/// Is `ty` a `Result[Unit, String]` (the fs.write/fs.copy shape — no Ok payload, a String
/// Err)? Since result-family-from-type Phase 1 this type has ONE physical layout regardless
/// of producer (prim render or ok(())/err(m) ctors): Ok = len@4 0 + @12 0 + tag@16 0,
/// Err = len@4 1 + @12 msg + tag@16 1 — BOTH the len-as-tag read (the `??` scalar route,
/// inverse sense) and the cap-as-tag read (the str-family `match`/`!` route) are valid on
/// it, so gates may admit it on whichever route fits the consumer.
pub fn is_result_unit_str_ty(ty: &Ty) -> bool {
    use almide_lang::types::constructor::TypeConstructorId;
    matches!(ty, Ty::Applied(TypeConstructorId::Result, a)
        if a.len() == 2 && matches!(&a[0], Ty::Unit) && matches!(&a[1], Ty::String))
}

pub(crate) fn alloc_init(value: &IrExpr) -> Init {
    if let IrExprKind::LitStr { value } = &value.kind {
        return Init::Str(value.clone());
    }
    if let IrExprKind::List { elements } | IrExprKind::Tuple { elements } = &value.kind {
        let ints: Option<Vec<i64>> = elements
            .iter()
            .map(|e| match &e.kind {
                IrExprKind::LitInt { value } => Some(*value),
                IrExprKind::LitFloat { value } => Some(crate::lower::float_lit_bits(*value, &e.ty)),
                IrExprKind::LitBool { value } => Some(*value as i64),
                _ => None,
            })
            .collect();
        if let Some(ints) = ints {
            return Init::IntList(ints);
        }
    }
    if matches!(value.kind, IrExprKind::EmptyMap) {
        return Init::Empty;
    }
    Init::Opaque
}

pub(crate) fn stmt_kind_name(k: &IrStmtKind) -> &'static str {
    match k {
        IrStmtKind::Bind { .. } => "Bind",
        IrStmtKind::BindDestructure { .. } => "BindDestructure",
        IrStmtKind::Assign { .. } => "Assign",
        IrStmtKind::IndexAssign { .. } => "IndexAssign",
        IrStmtKind::MapInsert { .. } => "MapInsert",
        IrStmtKind::FieldAssign { .. } => "FieldAssign",
        IrStmtKind::Guard { .. } => "Guard",
        IrStmtKind::Expr { .. } => "Expr",
        IrStmtKind::Comment { .. } => "Comment",
        IrStmtKind::RcInc { .. } => "RcInc",
        IrStmtKind::RcDec { .. } => "RcDec",
        IrStmtKind::ListSwap { .. } => "ListSwap",
        IrStmtKind::ListReverse { .. } => "ListReverse",
        IrStmtKind::ListRotateLeft { .. } => "ListRotateLeft",
        IrStmtKind::ListCopySlice { .. } => "ListCopySlice",
    }
}

pub(crate) fn extraction_container(expr: &IrExpr) -> Option<&IrExpr> {
    match &expr.kind {
        IrExprKind::Member { object, .. }
        | IrExprKind::IndexAccess { object, .. }
        | IrExprKind::TupleIndex { object, .. }
        | IrExprKind::MapAccess { object, .. } => Some(object),
        _ => None,
    }
}

pub(crate) fn rebuild_extraction(expr: &IrExpr, new_container: IrExpr) -> IrExpr {
    let kind = match &expr.kind {
        IrExprKind::Member { field, .. } => IrExprKind::Member {
            object: Box::new(new_container),
            field: *field,
        },
        IrExprKind::TupleIndex { index, .. } => IrExprKind::TupleIndex {
            object: Box::new(new_container),
            index: *index,
        },
        IrExprKind::IndexAccess { index, .. } => IrExprKind::IndexAccess {
            object: Box::new(new_container),
            index: index.clone(),
        },
        IrExprKind::MapAccess { key, .. } => IrExprKind::MapAccess {
            object: Box::new(new_container),
            key: key.clone(),
        },
        _ => return expr.clone(),
    };
    IrExpr { kind, ty: expr.ty.clone(), span: expr.span, def_id: expr.def_id }
}

pub(crate) fn is_higher_order(args: &[IrExpr]) -> bool {
    args.iter().any(|a| {
        matches!(a.ty, Ty::Fn { .. })
            || matches!(
                a.kind,
                IrExprKind::Lambda { .. }
                    | IrExprKind::ClosureCreate { .. }
                    | IrExprKind::FnRef { .. }
            )
    })
}

#[allow(dead_code)]
pub(crate) fn max_var_id(body: &IrExpr) -> u32 {
    use almide_ir::visit::IrVisitor;
    use almide_ir::IrPattern;
    fn pat_max(p: &IrPattern, acc: &mut u32) {
        match p {
            IrPattern::Bind { var, .. } => *acc = (*acc).max(var.0),
            IrPattern::Some { inner } | IrPattern::Ok { inner } | IrPattern::Err { inner } => {
                pat_max(inner, acc)
            }
            IrPattern::Tuple { elements }
            | IrPattern::Constructor { args: elements, .. } => {
                for e in elements {
                    pat_max(e, acc);
                }
            }
            IrPattern::List { elements, rest } => {
                for e in elements {
                    pat_max(e, acc);
                }
                if let Some(r) = rest {
                    pat_max(r, acc);
                }
            }
            IrPattern::As { inner, .. } => pat_max(inner, acc),
            IrPattern::RecordPattern { fields, .. } => {
                for f in fields {
                    if let Some(fp) = &f.pattern {
                        pat_max(fp, acc);
                    }
                }
            }
            IrPattern::Wildcard | IrPattern::None | IrPattern::Literal { .. } => {}
        }
    }
    struct M(u32);
    impl IrVisitor for M {
        fn visit_expr(&mut self, e: &IrExpr) {
            if let IrExprKind::Var { id } = &e.kind {
                self.0 = self.0.max(id.0);
            }
            if let IrExprKind::Match { arms, .. } = &e.kind {
                for arm in arms {
                    pat_max(&arm.pattern, &mut self.0);
                }
            }
            if let IrExprKind::Lambda { params, .. } = &e.kind {
                for (v, _) in params {
                    self.0 = self.0.max(v.0);
                }
            }
            almide_ir::visit::walk_expr(self, e);
        }
        fn visit_stmt(&mut self, s: &IrStmt) {
            if let IrStmtKind::Bind { var, .. } = &s.kind {
                self.0 = self.0.max(var.0);
            }
            almide_ir::visit::walk_stmt(self, s);
        }
    }
    let mut m = M(0);
    m.visit_expr(body);
    m.0
}

fn is_heap_branch(e: &IrExpr) -> bool {
    is_heap_ty(&e.ty) && matches!(e.kind, IrExprKind::If { .. } | IrExprKind::Match { .. })
}

fn tco_ir(kind: IrExprKind, ty: Ty) -> IrExpr {
    IrExpr { kind, ty, span: None, def_id: None }
}

fn tco_empty_for(ty: &Ty) -> Option<IrExpr> {
    use almide_lang::types::constructor::TypeConstructorId;
    match ty {
        Ty::Bytes if crate::lower::owned_tco_slots() => Some(tco_ir(IrExprKind::Call {
            target: CallTarget::Module { module: sym("bytes"), func: sym("zeros"), def_id: None },
            args: vec![tco_ir(IrExprKind::LitInt { value: 0 }, Ty::Int)], type_args: vec![],
        }, Ty::Bytes)),
        Ty::String => Some(tco_ir(IrExprKind::LitStr { value: String::new() }, Ty::String)),
        Ty::Applied(TypeConstructorId::List, _) => {
            Some(tco_ir(IrExprKind::List { elements: vec![] }, ty.clone()))
        }
        Ty::Applied(TypeConstructorId::Map, _) if crate::lower::owned_tco_slots() => Some(tco_ir(
            IrExprKind::Call {
                target: CallTarget::Module { module: sym("map"), func: sym("new"), def_id: None },
                args: vec![],
                type_args: vec![],
            },
            ty.clone(),
        )),
        Ty::Applied(TypeConstructorId::Option, _) if crate::lower::owned_tco_slots() => {
            Some(tco_ir(IrExprKind::OptionNone, ty.clone()))
        }
        Ty::Int => Some(tco_ir(IrExprKind::LitInt { value: 0 }, Ty::Int)),
        Ty::Float => Some(tco_ir(IrExprKind::LitFloat { value: 0.0 }, Ty::Float)),
        Ty::Bool => Some(tco_ir(IrExprKind::LitBool { value: false }, Ty::Bool)),
        Ty::Tuple(tys) => {
            let elements: Option<Vec<IrExpr>> = tys.iter().map(tco_empty_for).collect();
            elements.map(|elements| tco_ir(IrExprKind::Tuple { elements }, ty.clone()))
        }
        _ if is_value_ty(ty) => Some(tco_ir(
            IrExprKind::Call {
                target: CallTarget::Module { module: sym("value"), func: sym("null"), def_id: None },
                args: vec![],
                type_args: vec![],
            },
            ty.clone(),
        )),
        Ty::Applied(TypeConstructorId::Result, a) if a.len() == 2 && matches!(&a[1], Ty::String) => {
            Some(tco_ir(
                IrExprKind::ResultErr {
                    expr: Box::new(tco_ir(IrExprKind::LitStr { value: String::new() }, Ty::String)),
                },
                ty.clone(),
            ))
        }
        _ => None,
    }
}

fn tco_contains_self(e: &IrExpr, fn_name: &str) -> bool {
    use almide_ir::visit::IrVisitor;
    struct S<'a>(&'a str, bool);
    impl IrVisitor for S<'_> {
        fn visit_expr(&mut self, e: &IrExpr) {
            if let IrExprKind::Call { target: CallTarget::Named { name }, .. } = &e.kind {
                if name.as_str() == self.0 {
                    self.1 = true;
                }
            }
            almide_ir::visit::walk_expr(self, e);
        }
    }
    let mut s = S(fn_name, false);
    s.visit_expr(e);
    s.1
}

fn expr_reads_var(e: &IrExpr, v: VarId) -> bool {
    use almide_ir::visit::{walk_expr, IrVisitor};
    struct R {
        v: VarId,
        found: bool,
    }
    impl IrVisitor for R {
        fn visit_expr(&mut self, e: &IrExpr) {
            if let IrExprKind::Var { id } = &e.kind {
                if *id == self.v {
                    self.found = true;
                }
            }
            walk_expr(self, e);
        }
    }
    let mut r = R { v, found: false };
    r.visit_expr(e);
    r.found
}

fn order_heap_accs_by_read_dep(
    idxs: &[usize],
    args: &[IrExpr],
    params: &[almide_ir::IrParam],
) -> Option<Vec<usize>> {
    let n = idxs.len();
    let mut indeg = vec![0usize; n];
    let mut edges: Vec<Vec<usize>> = vec![Vec::new(); n];
    for a in 0..n {
        for b in 0..n {
            if a != b && expr_reads_var(&args[idxs[a]], params[idxs[b]].var) {
                edges[a].push(b);
                indeg[b] += 1;
            }
        }
    }
    let mut queue: Vec<usize> = (0..n).filter(|&i| indeg[i] == 0).collect();
    let mut order: Vec<usize> = Vec::new();
    while let Some(a) = queue.pop() {
        order.push(idxs[a]);
        for &b in &edges[a] {
            indeg[b] -= 1;
            if indeg[b] == 0 {
                queue.push(b);
            }
        }
    }
    if order.len() == n {
        Some(order)
    } else {
        None
    }
}

fn tco_collect<'a>(
    body: &'a IrExpr,
    fn_name: &str,
    mixed: bool,
    calls: &mut Vec<&'a [IrExpr]>,
    bases: &mut Vec<&'a IrExpr>,
) -> Option<()> {
    match &body.kind {
        IrExprKind::If { then, else_, .. } => {
            tco_collect(then, fn_name, mixed, calls, bases)?;
            tco_collect(else_, fn_name, mixed, calls, bases)
        }
        IrExprKind::Match { subject, arms } => {
            if !mixed && tco_contains_self(subject, fn_name) {
                return None;
            }
            for a in arms {
                tco_collect(&a.body, fn_name, mixed, calls, bases)?;
            }
            Some(())
        }
        IrExprKind::Block { expr: Some(tail), .. } => tco_collect(tail, fn_name, mixed, calls, bases),
        IrExprKind::Unwrap { expr } | IrExprKind::Try { expr }
            if matches!(&expr.kind,
                IrExprKind::Call { target: CallTarget::Named { name }, .. }
                    if name.as_str() == fn_name) =>
        {
            let IrExprKind::Call { args, .. } = &expr.kind else { unreachable!() };
            calls.push(args);
            Some(())
        }
        IrExprKind::Call { target: CallTarget::Named { name }, args, .. }
            if name.as_str() == fn_name =>
        {
            calls.push(args);
            Some(())
        }
        _ => {
            bases.push(body);
            Some(())
        }
    }
}
