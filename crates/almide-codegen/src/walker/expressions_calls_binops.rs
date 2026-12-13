fn render_iter_chain(ctx: &RenderContext, source: &IrExpr, consume: bool, steps: &[IterStep], collector: &IterCollector) -> String {
    let src = render_expr(ctx, source);
    // A borrowed source hands every step a `&T` when the clone pass bound the
    // element binders by reference (`borrowed_loop_vars`, the same mark a
    // `for` binder carries, #2287) — no element is cloned; otherwise an OWNED
    // element (`.cloned()`), mirroring the `&[A]` runtime twins that clone
    // per element, so a step lambda is prepared the same way whichever form
    // the source takes.
    let by_ref = !consume
        && almide_ir::source_element_receivers(steps, collector)
            .and_then(|r| r.first().map(|(v, _)| *v))
            .is_some_and(|v| ctx.ann.borrowed_loop_vars.contains(&v));
    // A `list.range(a, b)` source yields owned `Int`s either way: iterate the
    // range itself instead of building the `Vec<i64>` to walk it once. A
    // borrowing chain (`&i64` binders) keeps the list it reads from.
    let counted = (!by_ref)
        .then(|| list_range_bounds(ctx, source).or_else(|| range_literal_fold_bounds(ctx, source, collector)))
        .flatten();
    // A collecting chain over a counted span whose steps keep the length
    // (`list.range(a, b) |> list.map(f)`) fills ONE vector reserved for the
    // span: the reservation `almide_rt_list_range` makes, with the same C-197
    // out-of-memory abort, where `collect` sized the vector from the range
    // and panicked with `capacity overflow` on a span it cannot hold. The
    // bounds are bound once so the reservation and the range read the same
    // values.
    let reserved = counted.is_some() && matches!(collector, IterCollector::Collect) && steps_keep_length(steps);
    // One `map` over a list the chain consumes, collected: the block is
    // rewritten in place when it is unique and the element layouts agree, the
    // way std's `Vec` collects `into_iter().map(f)` into its source buffer.
    if let [IterStep::Map { lambda }] = steps {
        let list_source = matches!(source.ty, Ty::Applied(almide_lang::types::TypeConstructorId::List, _));
        if consume && counted.is_none() && list_source && matches!(collector, IterCollector::Collect) {
            return format!("AlmideList::map_owned({}, {})", src, render_expr(ctx, lambda));
        }
    }
    let mut chain = if let Some((s, e)) = &counted {
        if reserved { "(__almide_rs..__almide_re)".to_string() } else { format!("({s}..{e})") }
    } else if consume {
        format!("({}).into_iter()", src)
    } else if by_ref {
        format!("({}).iter()", src)
    } else {
        format!("({}).iter().cloned()", src)
    };

    for step in steps {
        match step {
            IterStep::Map { lambda } => chain = format!("{}.map({})", chain, render_expr(ctx, lambda)),
            IterStep::Filter { lambda } => chain = format!("{}.filter({})", chain, render_expr(ctx, lambda)),
            IterStep::FlatMap { lambda } => chain = format!("{}.flat_map({})", chain, render_expr(ctx, lambda)),
            IterStep::FilterMap { lambda } => chain = format!("{}.filter_map({})", chain, render_expr(ctx, lambda)),
            IterStep::Take { n } => chain = format!("{}.take(i64::max({}, 0) as usize)", chain, render_expr(ctx, n)), // #4147: a negative count is 0
            // `(usize, T)` re-indexed to Almide's `Int`, which is what the
            // `almide_rt_list_enumerate` twin returns — same pairs, same
            // order, no `Vec<(i64, T)>` in between (#2098).
            IterStep::Enumerate => chain = format!("{}.enumerate().map(|(__ei, __ex)| (__ei as i64, __ex))", chain),
        }
    }
    if let (true, Some((s, e))) = (reserved, &counted) {
        return format!(
            "{{ let __almide_rs: i64 = {s}; let __almide_re: i64 = {e}; let mut __almide_cv = AlmideList::new(); \
             if __almide_cv.try_reserve_exact(__almide_re.saturating_sub(__almide_rs).max(0) as usize).is_err() {{ almide_abort_oom(); }} \
             __almide_cv.extend({chain}); __almide_cv }}"
        );
    }
    // #4538: a counted span holds up to 2^64 - 1 elements, and `count() as
    // i64` wrapped a length past Int max negative (`list.range(i64::MIN,
    // i64::MAX) |> list.map(f) |> list.len` answered -1). A list that long
    // cannot exist, so the length is the C-197 out-of-memory abort, as when
    // the list is built.
    if counted.is_some() {
        let count = match collector {
            IterCollector::Count { lambda } => Some(format!("{}.filter({}).count()", chain, render_expr(ctx, lambda))),
            IterCollector::Len => Some(format!("{}.count()", chain)),
            _ => None,
        };
        if let Some(count) = count {
            return format!(
                "({{ let __almide_cn: usize = {count}; if __almide_cn > i64::MAX as usize {{ almide_abort_oom(); }} __almide_cn as i64 }})"
            );
        }
    }
    render_iter_collector(ctx, &chain, collector)
}

/// The terminal call of a rendered chain (the `collector` half of
/// [`render_iter_chain`]).
/// Every step yields exactly one element per element it reads (`map`,
/// `enumerate`), so a chain over a counted span collects exactly the span.
fn steps_keep_length(steps: &[IterStep]) -> bool {
    steps.iter().all(|s| matches!(s, IterStep::Map { .. } | IterStep::Enumerate))
}

fn render_iter_collector(ctx: &RenderContext, chain: &str, collector: &IterCollector) -> String {
    match collector {
        IterCollector::Collect => format!("{}.collect::<AlmideList<_>>()", chain),
        // #3555: a Bytes / Matrix accumulator is an `AlmideRcCow`, and rustc
        // infers `fold`'s accumulator type from the expected type first — as
        // a by-reference argument that is the raw `Vec<u8>`, which the init
        // then mismatches (E0308). Name the accumulator type outright.
        IterCollector::Fold { init, lambda } if rc_cow_needs_glue(&init.ty) => format!(
            "{}.fold::<{}, _>({}, {})",
            chain,
            render_type(ctx, &init.ty),
            render_expr(ctx, init),
            render_expr(ctx, lambda)
        ),
        IterCollector::Fold { init, lambda } => format!("{}.fold({}, {})", chain, render_expr(ctx, init), render_expr(ctx, lambda)),
        IterCollector::Any { lambda } => format!("{}.any({})", chain, render_expr(ctx, lambda)),
        IterCollector::All { lambda } => format!("{}.all({})", chain, render_expr(ctx, lambda)),
        IterCollector::Find { lambda } => format!("{}.find({})", chain, render_expr(ctx, lambda)),
        IterCollector::FindIndex { lambda } => format!("{}.position({}).map(|i| i as i64)", chain, render_expr(ctx, lambda)),
        IterCollector::FindMap { lambda } => format!("{}.find_map({})", chain, render_expr(ctx, lambda)),
        // #3648: parenthesized, so a template that borrows its argument
        // (`&{x}`) borrows the cast Int, not the chain (`&c.count() as i64`
        // parses as `(&c.count()) as i64`: E0606).
        IterCollector::Count { lambda } => format!("({}.filter({}).count() as i64)", chain, render_expr(ctx, lambda)),
        // Same law as `almide_rt_list_sum` (C-056): two's-complement wrapping,
        // never the profile-dependent `Iterator::sum` overflow check.
        IterCollector::Sum { float: false } => format!("{}.fold(0i64, |a: i64, b: i64| a.wrapping_add(b))", chain),
        IterCollector::Sum { float: true } => format!("{}.sum::<f64>()", chain),
        IterCollector::Len => format!("({}.count() as i64)", chain),
    }
}

// ── Binary operator rendering ──

/// #617: the matrix operators return a RAW AlmideMatrix from the runtime —
/// wrap into the AlmideRcCow value shape like every runtime-call result.
/// Extracted from `render_binop`'s BinOp::{Mul,Add,Sub,Scale}Matrix arms
/// (cog>30 decomposition, pattern 2, uniform-shaped arms grouped by a
/// shared theme). Only ever called for those four ops.
fn render_binop_matrix(ctx: &RenderContext, op: BinOp, (left, right): (&IrExpr, &IrExpr), l: &str, r: &str) -> String {
    match op {
        BinOp::MulMatrix => rc_cow_result_glue(
            ctx.templates.render_with("matrix_mul", None, &[], &[("left", l), ("right", r)])
                .unwrap_or_else(|| format!("almide_rt_matrix_mul(&{}, &{})", l, r)),
            &Ty::Matrix,
        ),
        BinOp::AddMatrix => rc_cow_result_glue(
            ctx.templates.render_with("matrix_add", None, &[], &[("left", l), ("right", r)])
                .unwrap_or_else(|| format!("almide_rt_matrix_add(&{}, &{})", l, r)),
            &Ty::Matrix,
        ),
        BinOp::SubMatrix => rc_cow_result_glue(
            ctx.templates.render_with("matrix_sub", None, &[], &[("left", l), ("right", r)])
                .unwrap_or_else(|| format!("almide_rt_matrix_sub(&{}, &{})", l, r)),
            &Ty::Matrix,
        ),
        BinOp::ScaleMatrix => {
            // Ensure matrix is first arg, scalar is second
            let (mat, scalar, scalar_ty) = if matches!(&left.ty, Ty::Matrix) {
                (l, r, &right.ty)
            } else {
                (r, l, &left.ty)
            };
            // `m * k` admits an `Int` scalar (the frontend's ScaleMatrix
            // dispatch); the runtime scales by an f64. Convert it the way
            // the wasm legs do (`float.from`), or rustc refuses the i64
            // the checker accepted (#2894).
            let scalar = if matches!(scalar_ty, Ty::Int) { format!("(({scalar}) as f64)") } else { scalar.to_string() };
            let scalar = scalar.as_str();
            rc_cow_result_glue(
                ctx.templates.render_with("matrix_scale", None, &[], &[("left", mat), ("right", scalar)])
                    .unwrap_or_else(|| format!("almide_rt_matrix_scale(&{}, {})", mat, scalar)),
                &Ty::Matrix,
            )
        }
        _ => unreachable!("render_binop_matrix called for non-matrix BinOp"),
    }
}

/// Bare infix operator string for ops that render via the generic
/// `binary_op` template (not one with dedicated totality-macro/matrix
/// handling above). Extracted from `render_binop`'s fallback arm.
fn binop_symbol(op: BinOp) -> &'static str {
    match op {
        // INT add/sub/mul are rendered as `wrapping_*` by the caller (the
        // language's overflow law is two's-complement wrapping, C-001/C-047),
        // so only the FLOAT forms reach this bare-operator table.
        BinOp::AddFloat => "+",
        BinOp::SubFloat => "-",
        BinOp::MulFloat => "*",
        // DivInt/ModInt are matched above (totality macros) and must never
        // reach this bare-operator fallback — fall to "??" loudly if they do.
        BinOp::DivFloat => "/",
        BinOp::ModFloat => "%",
        BinOp::Lt => "<",
        BinOp::Gt => ">",
        BinOp::Lte => "<=",
        BinOp::Gte => ">=",
        BinOp::And => "&&",
        BinOp::Or => "||",
        _ => "??",
    }
}

/// The `i64::wrapping_*` method for an integer arithmetic op.
///
/// The language's overflow law is TWO'S-COMPLEMENT WRAPPING (C-001/C-047), which
/// bare `+`/`-`/`*` only delivers in release: under `-C overflow-checks` (debug,
/// `cargo test`) they panic, and in a CONST-EVALUABLE position rustc rejects the
/// program outright — `let OVERFLOW = MAX_COUNT + 9223372036854775807` at module
/// scope failed to build after `check` accepted it (differential fuzz), where the
/// same expression in a local binding wrapped correctly. Spelling the wrap makes
/// the law hold in every position and profile, and matches wasm's `i64.add` /
/// `i64.sub` / `i64.mul`.
fn int_wrapping_method(op: BinOp) -> Option<&'static str> {
    match op {
        BinOp::AddInt => Some("wrapping_add"),
        BinOp::SubInt => Some("wrapping_sub"),
        BinOp::MulInt => Some("wrapping_mul"),
        _ => None,
    }
}

fn render_binop(ctx: &RenderContext, op: BinOp, left: &IrExpr, right: &IrExpr, _ty: &Ty) -> String {
    // Concat first, and WITHOUT the generic l/r pre-render below: concat uses
    // the OWNED render exclusively, so pre-rendering the plain forms too made
    // every operand of a concat chain render twice — 2^depth work on a long
    // `"a" + x + "b" + y + …` string build (the dojo harness spun for
    // minutes at 100% CPU on exactly that shape; found 2026-08-03).
    if matches!(op, BinOp::ConcatStr | BinOp::ConcatList) {
        let ty_tag = if op == BinOp::ConcatStr { "String" } else { "List" };
        // Unwrap AlmideRcCow operands to owned T for concat — except a string
        // LITERAL on the left, which stays a bare `&str`: the `&str + String`
        // impl prepends it into the right operand's own buffer, so
        // `"k" + int.to_string(i)` no longer allocates a 1-byte String, grows
        // it with a realloc and frees the right operand on every evaluation.
        let lo = match &left.kind {
            IrExprKind::LitStr { value } if op == BinOp::ConcatStr => format!("\"{}\"", escape_rust_str(value)),
            _ => render_expr_owned(ctx, left),
        };
        let ro = render_expr_owned(ctx, right);
        return ctx
            .templates
            .render_with("concat_expr", Some(ty_tag), &[], &[("left", lo.as_str()), ("right", ro.as_str())])
            .unwrap_or_else(|| format!("concat(_, _)"));
    }

    // `==` / `!=` compare in place (`($a) == ($b)` borrows both sides), so a
    // heap global operand needs no copy (#4562).
    let (l, r) = if matches!(op, BinOp::Eq | BinOp::Neq) {
        (
            global_read_place(ctx, left).unwrap_or_else(|| render_expr(ctx, left)),
            global_read_place(ctx, right).unwrap_or_else(|| render_expr(ctx, right)),
        )
    } else {
        (render_expr(ctx, left), render_expr(ctx, right))
    };

    if let Some(method) = int_wrapping_method(op) {
        return format!("({l}).{method}({r})");
    }

    // Type-dispatched operators
    match op {
        BinOp::MulMatrix | BinOp::AddMatrix | BinOp::SubMatrix | BinOp::ScaleMatrix =>
            render_binop_matrix(ctx, op, (left, right), l.as_str(), r.as_str()),
        BinOp::Eq => {
            ctx.templates.render_with("eq_expr", None, &[], &[("left", l.as_str()), ("right", r.as_str())])
                .unwrap_or_else(|| format!("_ == _"))
        }
        BinOp::Neq => {
            ctx.templates.render_with("ne_expr", None, &[], &[("left", l.as_str()), ("right", r.as_str())])
                .unwrap_or_else(|| format!("_ != _"))
        }
        BinOp::PowInt => {
            ctx.templates.render_with("power_expr", Some("Int"), &[], &[("left", l.as_str()), ("right", r.as_str())])
                .unwrap_or_else(|| format!("pow(_, _)"))
        }
        // Integer `/` and `%` are total: a zero divisor or signed MIN/-1 overflow
        // aborts via the almide_div!/almide_mod! prelude macros (`Error: <msg>\n` +
        // exit 1) instead of panicking. The macro is generic over all int widths and
        // is not const-evaluable, so a literal `10 / 0` compiles (no rustc
        // `unconditional_panic`) and aborts at runtime — matching the WASM trap.
        // Float div/mod keep IEEE semantics and fall through to the bare-operator arm.
        BinOp::DivInt => {
            ctx.templates.render_with("div_int", None, &[], &[("left", l.as_str()), ("right", r.as_str())])
                .unwrap_or_else(|| format!("almide_div!({}, {})", l, r))
        }
        // `x % <literal>` on Int: the magic-number remainder (prelude_rem.rs).
        // A literal divisor >= 3 cannot be 0 or -1, so it never aborts.
        BinOp::ModInt if matches!(left.ty, Ty::Int)
            && matches!(right.kind, IrExprKind::LitInt { value } if crate::prelude_rem::rem_const_applies(value)) =>
        {
            let IrExprKind::LitInt { value } = right.kind else { unreachable!() };
            format!("almide_rem_const::<{value}>({l})")
        }
        BinOp::ModInt => {
            ctx.templates.render_with("mod_int", None, &[], &[("left", l.as_str()), ("right", r.as_str())])
                .unwrap_or_else(|| format!("almide_mod!({}, {})", l, r))
        }
        // C-371: `**` on Float32 is the f64 pow of the widened operands,
        // rounded once to binary32 — the operands met the f64-only
        // `almide_rt_math_fpow` bare and rustc refused the build (#3082).
        BinOp::PowFloat if matches!(left.ty, Ty::Float32) || matches!(right.ty, Ty::Float32) => {
            let (lw, rw) = (format!("(({l}) as f64)"), format!("(({r}) as f64)"));
            let pow = ctx.templates.render_with("power_expr", Some("Float"), &[], &[("left", lw.as_str()), ("right", rw.as_str())])
                .unwrap_or_else(|| "pow(_, _)".to_string());
            format!("(({pow}) as f32)")
        }
        BinOp::PowFloat => {
            ctx.templates.render_with("power_expr", Some("Float"), &[], &[("left", l.as_str()), ("right", r.as_str())])
                .unwrap_or_else(|| format!("pow(_, _)"))
        }
        _ => {
            let op_str = binop_symbol(op);
            let op_s = op_str.to_string();
            // An ORDERING comparison on strings must agree about ownership on
            // both sides. A `String` parameter is emitted as `&str`, a literal
            // as `"…".to_string()`, and whether the bare var also got
            // `.to_string()` was decided per-USE by clone insertion — so in
            // `c >= "0" and c <= "9"` the first `c` (not the last use) was
            // cloned and the second was moved, leaving one comparison
            // comparing `&str` with `String`. rustc rejected code that
            // `almide check` had accepted, and only on the native leg (#1033).
            // Coercing both operands here makes the pairing independent of use
            // position; `.to_string()` on an owned String is a no-op clone.
            let (l, r) = if is_string_ordering(op, left, right) {
                (coerce_to_owned_string(&l, left), coerce_to_owned_string(&r, right))
            } else {
                (l, r)
            };
            ctx.templates.render_with("binary_op", None, &[], &[("left", l.as_str()), ("op", op_s.as_str()), ("right", r.as_str())])
                .unwrap_or_else(|| format!("({} {} {})", "l", op_str, "r"))
        }
    }
}

/// Render a generic call expression (Named, Method, or Computed target).
/// Shared trailing step of every `render_generic_call` arm: given a
/// fully-resolved callee expression string, render `callee(args...)` via
/// the `call_expr` template. Extracted from `render_generic_call`'s
/// post-match tail (cog>30 decomposition): each arm below now calls this
/// itself instead of falling through to one shared tail, since several
/// arms also need to bypass it entirely via an early `return`.
fn render_call_expr(ctx: &RenderContext, callee: &str, args: &[IrExpr]) -> String {
    // A user fn's `mut` param bound to a global place writes through the
    // global's cell (#2946).
    if let Some(rendered) = render_call_through_global_places(ctx, callee, args, false, GlobalPlaceCallee::User, &|a| render_user_call_arg(ctx, a)) {
        return rendered;
    }
    // A closure ARG is already `Rc<dyn Fn>`: the box-by-default pass boxed every
    // closure literal where it sits — including a Named user-HOF arg, whose param
    // is `Rc<dyn Fn>` under the uniform repr (top-level fns no longer take
    // `impl Fn`). No call-site boxing here — re-wrapping a capture-clone
    // `{ let __cap; lambda }` arg (kind `Block`, not `RcWrap`) double-boxed it.
    let args_str = args.iter().map(|a| render_user_call_arg(ctx, a))
        .collect::<Vec<_>>().join(", ");
    ctx.templates.render_with("call_expr", None, &[], &[("callee", callee), ("args", args_str.as_str())])
        .unwrap_or_else(|| format!("call(...)"))
}

/// #617: a module global stores the RAW Bytes/Matrix shape (an `Rc` in a
/// static is not `Sync`), and a bare read of it stays raw — which a runtime
/// callee's `&Vec<u8>` takes, but a USER fn's parameter is
/// `&AlmideRcCow<Vec<u8>>` (rustc E0308 on `f(global_bytes)`). At a user
/// callee only, borrow the glued value instead. A `var` global's read is
/// already an owned copy; an immutable one (`LazyLock`/`const`) is a place a
/// static can never be moved out of, so it is cloned first. Runtime callees
/// keep the zero-copy raw borrow (they never reach this site).
fn render_user_call_arg(ctx: &RenderContext, arg: &IrExpr) -> String {
    use almide_ir::top_let_storage::TopLetStorage;
    if let IrExprKind::Borrow { expr: inner, as_str: false, mutable: false } = &arg.kind
        && let IrExprKind::Var { id } = &inner.kind
        && let Some(global) = ctx.ann.global(*id)
        && rc_cow_needs_glue(&inner.ty)
    {
        let read = render_expr(ctx, inner);
        let owned = match global.storage {
            TopLetStorage::Cell | TopLetStorage::RcRefCell => read,
            TopLetStorage::Const | TopLetStorage::Lazy { .. } => format!("{read}.clone()"),
        };
        return format!("&{}", rc_cow_result_glue(owned, &inner.ty));
    }
    render_expr_owned(ctx, arg)
}

/// A read-only borrow of a heap `var` global (#4562): `map.get(cache, k)`,
/// `list.len(g.items)`, `f(g)` with a borrowed param, `match g { … }`.
/// The global is a `RefCell<Rc<T>>`, and its bare read is a deep copy of `T`
/// (`(**c.borrow()).clone()`), which a borrow only reads. So every lookup in a
/// module-level map copied the whole map.
///
/// The borrow now reads a SNAPSHOT of the cell's `Rc` ([`global_snapshot_place`]):
/// one reference count, not a copy. No `RefCell` borrow is held while anything
/// else runs, so this holds whatever the consumer is. Code that writes the
/// global while the snapshot lives meets a shared block, and the write's
/// `Rc::make_mut` copies it then (or `Rc::new` replaces it), so the borrow keeps
/// the value it had where it was taken, as the copy did. The temporary lives
/// exactly as long as the copy's temporary did: both are the operand of the
/// same `&`, through the same field and deref places.
fn render_global_snapshot_borrow(ctx: &RenderContext, arg: &IrExpr) -> Option<String> {
    let IrExprKind::Borrow { expr: inner, as_str, mutable: false } = &arg.kind else { return None };
    let place = global_snapshot_place(ctx, inner)?;
    Some(if *as_str { format!("&*{place}") } else { format!("&{place}") })
}

/// The cell's `Rc` of heap `var` global `id`, as an expression (#4562): a
/// reference count, never a copy of the value. `None` when `id` is not a
/// global held in a `RefCell<Rc<T>>`.
pub(crate) fn global_rc_snapshot(ctx: &RenderContext, id: VarId) -> Option<String> {
    use almide_ir::top_let_storage::TopLetStorage;
    let global = ctx.ann.global(id)?;
    matches!(global.storage, TopLetStorage::RcRefCell)
        .then(|| format!("{}.with(|__almide_cell| std::rc::Rc::clone(&*__almide_cell.borrow()))", global.static_name))
}

/// A read-only PLACE rooted at a heap `var` global (#4562): `(*snapshot)` for
/// the global itself, `(*snapshot).f.0` through its fields and tuple slots.
/// It has the type the copying read had, so a consumer that only reads it (a
/// borrow, a comparison, a format argument, a loop's `.iter()`) or clones the
/// part it needs takes no copy of the rest. A boxed field (a recursive
/// record's cycle) is not a place here: its read moves the box out.
pub(crate) fn global_snapshot_place(ctx: &RenderContext, expr: &IrExpr) -> Option<String> {
    match &expr.kind {
        IrExprKind::Var { id } => global_rc_snapshot(ctx, *id).map(|s| format!("(*{s})")),
        IrExprKind::Member { object, field } if !super::record_field_is_boxed(ctx, &object.ty, field.as_str()) => {
            Some(format!("{}.{}", global_snapshot_place(ctx, object)?, ctx.field_ident(field.as_str())))
        }
        IrExprKind::TupleIndex { object, index } => Some(format!("{}.{index}", global_snapshot_place(ctx, object)?)),
        _ => None,
    }
}

/// `expr` itself, or the expression under a `Clone` of it: the copy a
/// read-only consumer of a global place does not need.
pub(crate) fn strip_place_clone(expr: &IrExpr) -> &IrExpr {
    match &expr.kind {
        IrExprKind::Clone { expr: inner } => inner,
        _ => expr,
    }
}

/// The global place under `expr` when its consumer only reads it (#4562).
/// A Bytes/Matrix value keeps its copy: a global stores the raw shape and
/// the clone re-wraps it into the `AlmideRcCow` the consumer is typed for
/// (#617).
pub(crate) fn global_read_place(ctx: &RenderContext, expr: &IrExpr) -> Option<String> {
    let inner = strip_place_clone(expr);
    if rc_cow_needs_glue(&inner.ty) {
        return None;
    }
    global_snapshot_place(ctx, inner)
}

/// A part of a heap global (`g.f`, `t.0`) read as an owned value (#4562): a
/// scalar is read in place, anything else clones only that part, where the
/// copying read cloned the whole global and then moved the part out. `None`
/// for the global itself, whose copying read is already its one copy.
pub(crate) fn global_part_owned(ctx: &RenderContext, expr: &IrExpr) -> Option<String> {
    if matches!(expr.kind, IrExprKind::Var { .. }) {
        return None;
    }
    let place = global_snapshot_place(ctx, expr)?;
    Some(if ty_is_copy_scalar(&expr.ty) { place } else { format!("{place}.clone()") })
}

/// A type whose Rust value is `Copy`: read out of a place without a clone.
fn ty_is_copy_scalar(ty: &Ty) -> bool {
    matches!(ty,
        Ty::Int | Ty::Float | Ty::Bool | Ty::Unit
        | Ty::Int8 | Ty::Int16 | Ty::Int32 | Ty::Int64
        | Ty::UInt8 | Ty::UInt16 | Ty::UInt32 | Ty::UInt64
        | Ty::Float32 | Ty::Float64)
}

/// `CallTarget::Named` case of `render_generic_call`, extracted verbatim
/// (cog>30 decomposition, pattern 2: uniform match arms on `CallTarget`,
/// mirrors the `lower_expr`/`infer_expr_inner` extraction shape).
fn render_generic_call_named(ctx: &RenderContext, name: almide_base::intern::Sym, args: &[IrExpr], result_ty: &almide_lang::types::Ty) -> String {
    // An opaque newtype's ctor call is the tuple-struct construction, spelled
    // by the struct's name — post-flatten `almide_rt_self_Value(s)` for the
    // entry program's shadow of a stdlib-owned name, `almide_rt_m_Token(s)`
    // for a module's own (#1835). The reserved prefix is the STRUCT's (the
    // #433 mangle), not a runtime helper's, so it is decided before the
    // invariant below.
    //
    // A construction the checker typed as an ENUM's case is that case even
    // when a newtype shares its spelling: a user's `| Path(String)` beside
    // the stdlib's `mod type Path` (`value.Path`) was built as the stdlib's
    // tuple struct (#4275).
    if ctx.newtype_ctors.contains_key(&name) && !super::is_enum_case_of(ctx, name.as_str(), result_ty) {
        return render_call_expr(ctx, name.as_str(), args);
    }
    // Invariant: NormalizeRuntimeCallsPass collapses every
    // `Named { "almide_rt_*" }` into `RuntimeCall { symbol }`.
    // A `Named` target reaching the walker therefore must
    // refer to a user-defined or external function — never
    // a runtime helper. If this assertion fires, a generator
    // produced a `Named { "almide_rt_*" }` after the
    // normalize pass, or the pass was removed from the
    // pipeline.
    assert!(
        !name.as_str().starts_with("almide_rt_"),
        "walker received Named call with reserved runtime prefix: {} \
         (expected RuntimeCall — see pass_normalize_runtime_calls)",
        name.as_str()
    );
    // `name` is a variant constructor. The global `ctor_to_enum` map
    // collapses a constructor name shared across packages to the
    // last-registered enum (#413), so the construction's RESOLVED type
    // (`.ty`, disambiguated by the type checker) answers first when it is
    // an enum with this case (#3176).
    if let Some(enum_name) = super::ctor_enum_for(ctx, name.as_str(), Some(result_ty)) {
        return render_enum_constructor(ctx, &name, &enum_name, args);
    }
    // Convention methods: "Type.method" → "Type_method" (free functions in all targets)
    let callee = if name.contains('.') {
        name.replace('.', "_")
    } else {
        // A user fn named `box`/`move`/`dyn`/… is escaped at its
        // definition; the call site must match or rustc rejects `box(…)`
        // as a reserved keyword (#659).
        super::escape_rust_ident(name.as_str(), ctx.templates)
    };
    render_call_expr(ctx, &callee, args)
}

/// `CallTarget::Method` case of `render_generic_call`, extracted verbatim.
fn render_generic_call_method(ctx: &RenderContext, object: &IrExpr, method: almide_base::intern::Sym, args: &[IrExpr]) -> String {
    if let Some(full) = render_method_call_full(ctx, object, &method, args) {
        return full;
    }
    // Val-wrapped var: mutating method calls need .make_mut()
    if let IrExprKind::Var { id } = &object.kind {
        if ctx.ann.is_rc_cow(id) {
            let is_mutating_method = matches!(method.as_str(),
                "push" | "pop" | "clear" | "extend" | "insert" | "remove"
                | "sort" | "sort_by" | "reverse" | "truncate" | "retain");
            if is_mutating_method {
                let var_name = ctx.var_name(*id).to_string();
                let args_str = args.iter().map(|a| render_expr(ctx, a))
                    .collect::<Vec<_>>().join(", ");
                if args_str.is_empty() {
                    return format!("{}.make_mut().{}()", var_name, method);
                } else {
                    return format!("{}.make_mut().{}({})", var_name, method, args_str);
                }
            }
        }
    }
    let callee = {
        let obj_str = render_expr(ctx, object);
        // Wrap in parens if the object expression needs it for method call precedence
        let needs_parens = matches!(&object.kind,
            IrExprKind::UnOp { .. } | IrExprKind::BinOp { .. }
            | IrExprKind::If { .. } | IrExprKind::Match { .. }
        ) || matches!(&object.kind, IrExprKind::LitFloat { value } if *value < 0.0)
          || matches!(&object.kind, IrExprKind::LitInt { value } if *value < 0);
        // A copy of a String-typed value builds the Almide String (ADR-0013).
        let method = if method.as_str() == "to_string" && args.is_empty() && matches!(object.ty, Ty::String) { "to_almide" } else { method.as_str() };
        if needs_parens {
            format!("({}).{}", obj_str, method)
        } else {
            format!("{}.{}", obj_str, method)
        }
    };
    render_call_expr(ctx, &callee, args)
}

/// `CallTarget::Computed` case of `render_generic_call`, extracted verbatim.
fn render_generic_call_computed(ctx: &RenderContext, callee_expr: &IrExpr, args: &[IrExpr]) -> String {
    // Pipe terminus case: `expr |> (lambda)` lowers to `(lambda)(expr)`.
    // The lambda is the computed callee. Here — and ONLY here — we
    // annotate the lambda's params so rustc can infer types.
    // (Lambda elsewhere, e.g. as arg to `.filter(...)`, must stay
    // unannotated because iterator adapters want `&T` not `T`.)
    let callee = if let IrExprKind::Lambda { params, body, .. } = &callee_expr.kind {
        let params_str = params.iter()
            .map(|(id, ty)| {
                let name = ctx.var_name(*id).to_string();
                if ty.has_unresolved_deep() {
                    name
                } else {
                    let ty_str = super::types::render_type(ctx, ty);
                    format!("{}: {}", name, ty_str)
                }
            })
            .collect::<Vec<_>>()
            .join(", ");
        let body_str = render_expr(ctx, body);
        format!("(move |{}| {})", params_str, body_str)
    } else {
        // Parenthesize ANY computed callee: a `Member` (h.run)("x"), a
        // `??`/`match`/`if` that yields a closure — `match … {}(x)` is
        // invalid Rust ("expected ;"), `(match … {})(x)` is correct — and a
        // bare `(f)(x)` is harmless.
        format!("({})", render_expr(ctx, callee_expr))
    };
    render_call_expr(ctx, &callee, args)
}

fn render_generic_call(ctx: &RenderContext, target: &CallTarget, args: &[IrExpr], result_ty: &almide_lang::types::Ty) -> String {
    match target {
        CallTarget::Named { name } => render_generic_call_named(ctx, *name, args, result_ty),
        CallTarget::Method { object, method } => render_generic_call_method(ctx, object, *method, args),
        CallTarget::Computed { callee } => render_generic_call_computed(ctx, callee, args),
        CallTarget::Module { .. } => unreachable!(),
    }
}

/// Render a method call as a full expression for UFCS and module.func patterns.
/// Returns Some(full_expr) if the method call was handled, None for normal obj.method calls.
///
/// Dispatch strategy (type-driven):
///   1. join fallback (StdlibLowering miss)
///   2. Dot-qualified → module/convention
///   3. User-defined type (Ty::Named) → ALWAYS UFCS free function
///   4. Builtin type + native Rust method → None (emit obj.method())
///   5. Builtin type + non-native method → UFCS (user fn on builtin type)
fn render_method_call_full(ctx: &RenderContext, object: &IrExpr, method: &str, args: &[IrExpr]) -> Option<String> {
    // 1. join fallback: route to almide_rt_list_join when StdlibLowering missed it
    if method == "join" && args.len() == 1 {
        let obj_str = render_expr(ctx, object);
        let sep_str = render_expr(ctx, &args[0]);
        return Some(format!("almide_rt_list_join(&{}, &*{})", obj_str, sep_str));
    }

    // 2. Dot-qualified: handled after type-based dispatch (below)

    // 3. User-defined types: ALWAYS UFCS — Rust structs have no methods.
    //    Derive monomorphized name from type args when generic.
    if let Ty::Named(_type_name, type_args) = &object.ty {
        if !method.contains('.') {
            let obj_str = render_expr_owned(ctx, object);
            let mut all_args = vec![obj_str];
            all_args.extend(args.iter().map(|a| render_expr_owned(ctx, a)));
            let func_name = if type_args.is_empty() {
                method.to_string()
            } else {
                almide_ir::mono_instance_name(method, &almide_ir::mono_name::mangle_ty_list(type_args))
            };
            return Some(format!("{}({})", func_name, all_args.join(", ")));
        }
    }

    // 4+5. Builtin types: distinguish native Rust methods from user UFCS.
    //    Native methods exist on the Rust type and should remain as obj.method().
    //    Non-native methods are user-defined UFCS → func(obj, args).
    let is_native_rust_method = matches!(method,
        // Universal traits (Clone, Display)
        "clone" | "to_string"
        // Vec<T>
        | "len" | "push" | "pop" | "insert" | "remove" | "contains"
        | "iter" | "into_iter" | "collect" | "is_empty" | "get"
        // HashMap<K,V>
        | "keys" | "values" | "contains_key" | "entry" | "or_insert"
        // String
        | "split" | "trim" | "starts_with" | "ends_with" | "replace" | "chars"
        | "to_owned" | "as_str"
        // Option<T> / Result<T,E>
        | "is_some" | "is_none" | "unwrap" | "unwrap_or" | "expect"
        | "ok" | "err" | "and_then" | "map_err" | "unwrap_or_else"
        | "ok_or" | "flatten" | "as_ref" | "as_deref"
        // Iterator adapters (from collect/filter chains)
        | "map" | "filter"
        // f64 math
        | "abs" | "powi" | "powf" | "sqrt" | "floor" | "ceil" | "round"
        | "sin" | "cos" | "tan" | "asin" | "acos" | "atan" | "atan2"
        | "exp" | "ln" | "log2" | "log10" | "is_nan" | "is_infinite"
    );

    if !method.contains('.') && !is_native_rust_method {
        // 5. Non-native method on builtin type → UFCS
        let obj_str = render_expr(ctx, object);
        let mut all_args = vec![obj_str];
        all_args.extend(args.iter().map(|a| render_expr(ctx, a)));
        return Some(format!("{}({})", method, all_args.join(", ")));
    }
    // Module.func or Convention method UFCS
    if let Some(dot_pos) = method.find('.') {
        let obj_str = render_expr(ctx, object);
        let mut all_args = vec![obj_str];
        all_args.extend(args.iter().map(|a| render_expr(ctx, a)));
        let module = &method[..dot_pos];
        let func = &method[dot_pos+1..];
        // Convention methods (Type.method): a type-side first char (uppercase,
        // or caseless — #1456) → emit as Type_method(args)
        let is_convention = almide_base::names::is_type_side_name(module);
        if is_convention {
            let callee = format!("{}_{}", module, func);
            return Some(format!("{}({})", callee, all_args.join(", ")));
        }
        return Some(ctx.templates.render_with("module_call", None, &[], &[("module", module), ("func", func), ("args", all_args.join(", ").as_str())])
            .unwrap_or_else(|| format!("{}.{}()", module, func)));
    }
    None
}

/// Render an enum constructor call with optional Box wrapping for recursive types.
/// For a `Result<Ok, Err>` type, render the `(ok, err)` turbofish arguments used
/// to pin a `Ok(..)` / `Err(..)` constructor's phantom type parameters. The error
/// type defaults to `String` when still unresolved (`Unknown` or an inference
/// typevar), exactly as the `render_type` Result arm does for type positions
/// (dv_13). Returns `None` for a non-Result type, leaving the bare constructor.
fn result_turbofish_args(ctx: &RenderContext, ty: &Ty) -> Option<(String, String)> {
    match ty {
        Ty::Applied(TypeConstructorId::Result, args) if args.len() == 2 => {
            // The ok side can be unresolved too — an `err(..)` whose ok
            // payload nothing anchors (a bare match subject, almide#1428);
            // the checker defaults that side to Unit, and an inference var
            // that still leaks here pins to the same `()`.
            let ok_s = match &args[0] {
                Ty::Unknown => "()".to_string(),
                Ty::TypeVar(n) if n.starts_with('?') => "()".to_string(),
                _ => render_type(ctx, &args[0]),
            };
            let err_s = match &args[1] {
                Ty::Unknown => "AlmideString".to_string(),
                Ty::TypeVar(n) if n.starts_with('?') => "AlmideString".to_string(),
                _ => render_type(ctx, &args[1]),
            };
            Some((ok_s, err_s))
        }
        _ => None,
    }
}

fn render_enum_constructor(ctx: &RenderContext, ctor_name: &str, enum_name: &str, args: &[IrExpr]) -> String {
    let boxed_args: Vec<String> = args.iter().enumerate().map(|(i, a)| {
        let rendered = render_expr(ctx, a);
        let needs_box = ctx.ann.recursive_enums.contains(enum_name)
            && (ty_contains_name(&a.ty, enum_name)
                || ctx.ann.boxed_case_fields.contains(&(enum_name.to_string(), ctor_name.to_string(), format!("{}", i))));
        // Unwrap AlmideRcCow for var bindings used as variant constructor args.
        let is_rc_cow_var = matches!(&a.kind, IrExprKind::Var { id } if ctx.ann.is_rc_cow(id));
        let rendered = if is_rc_cow_var {
            format!("{}.into_inner()", rendered)
        } else { rendered };
        // A closure payload field is `Rc<dyn Fn>`; the box-by-default pass already
        // boxed the closure value (a direct lambda → `RcWrap`, a capture-clone
        // `{ let __cap; lambda }` → boxes the tail, a `Var` is already `Rc`), so no
        // ctor-side boxing — wrapping again here double-boxed `Block`-shaped args.
        if needs_box && ctx.ann.region_enums.contains(enum_name) {
            // A region twin's recursive field is an arena handle (#1991).
            format!("almide_rgn_alloc({})", rendered)
        } else if needs_box {
            format!("AlmideBox::new({})", rendered)
        } else {
            rendered
        }
    }).collect();
    let args_str = boxed_args.join(", ");
    if args.is_empty() {
        ctx.templates.render_with("ctor_unit", None, &[], &[("enum_name", enum_name), ("ctor_name", ctor_name), ("args", args_str.as_str())])
            .unwrap_or_else(|| format!("{}::{}", enum_name, ctor_name))
    } else {
        ctx.templates.render_with("ctor_call", None, &[], &[("enum_name", enum_name), ("ctor_name", ctor_name), ("args", args_str.as_str())])
            .unwrap_or_else(|| format!("{}::{}({})", enum_name, ctor_name, args_str))
    }
}

/// Wrap a rendered branch with `.to_string()` when it likely evaluates to
/// `&str` at the Rust level but the surrounding context needs an owned
/// `String`. Used by the If walker to avoid type mismatches between a
/// literal branch (already `String` via `"...".to_string()`) and a bare
/// `Var` branch whose param was emitted as `&str`.
///
/// Applied only when:
///   - the expression is a bare `Var` of `Ty::String`, or
///   - the expression is a block whose tail is such a Var.
///
/// Rust's `.to_string()` is idempotent on owned `String` (it clones), so
/// even when the branch is already owned the result is correct, just with
/// one redundant allocation.
/// Is this an ordering comparison (`<`, `<=`, `>`, `>=`) whose operands are
/// strings? Equality has its own `almide_eq!` macro path and is unaffected.
fn is_string_ordering(op: BinOp, left: &IrExpr, right: &IrExpr) -> bool {
    matches!(op, BinOp::Lt | BinOp::Lte | BinOp::Gt | BinOp::Gte)
        && (matches!(left.ty, Ty::String) || matches!(right.ty, Ty::String))
}

fn coerce_to_owned_string(rendered: &str, expr: &IrExpr) -> String {
    let is_bare_string_var = match &expr.kind {
        IrExprKind::Var { .. } => matches!(expr.ty, Ty::String),
        IrExprKind::Block { stmts, expr: tail } if stmts.is_empty() => {
            if let Some(t) = tail {
                matches!(t.kind, IrExprKind::Var { .. }) && matches!(t.ty, Ty::String)
            } else {
                false
            }
        }
        _ => false,
    };
    if is_bare_string_var {
        format!("{}.to_almide()", rendered)
    } else {
        rendered.to_string()
    }
}

// ── Extracted sub-functions (reduce render_expr complexity) ──

/// #617: does this type reach a `Bytes`/`Matrix` anywhere a runtime boundary
/// would hand back RAW values (`Vec<u8>` / `AlmideMatrix`) where the generated
/// code stores the AlmideRcCow value type?
pub(super) fn rc_cow_needs_glue(ty: &Ty) -> bool {
    use almide_lang::types::constructor::TypeConstructorId as TC;
    match ty {
        Ty::Bytes | Ty::Matrix => true,
        Ty::Applied(TC::Matrix, _) => true,
        Ty::Applied(TC::List | TC::Option, args) => args.first().is_some_and(rc_cow_needs_glue),
        Ty::Applied(TC::Result, args) => args.iter().any(rc_cow_needs_glue),
        Ty::Tuple(ts) => ts.iter().any(rc_cow_needs_glue),
        _ => false,
    }
}

/// #617: conversion glue from a RAW runtime result to the AlmideRcCow-typed value the
/// generated code stores — `Bytes`/`Matrix` map to `AlmideRcCow<…>` (rust.toml
/// `type_bytes`/`type_matrix`), while the runtime keeps its raw signatures.
/// Immutable/mutable ARG borrows need no glue (`&AlmideRcCow<T>` / `&mut AlmideRcCow<T>`
/// deref-coerce; the `&mut` path IS the `make_mut` copy-on-write that preserves
/// value semantics). Identity when no Bytes/Matrix is reachable in `ty`.
pub(super) fn rc_cow_result_glue(expr_str: String, ty: &Ty) -> String {
    use almide_lang::types::constructor::TypeConstructorId as TC;
    if !rc_cow_needs_glue(ty) {
        return expr_str;
    }
    match ty {
        // The value type is named: inferred, `AlmideRcCow::from(x)` leaves
        // `x`'s type to the surrounding call, and a generic runtime result
        // (`almide_rt_option_unwrap_or_else(…)`) then has nothing to fix it
        // (E0282, found by the inspection's parity campaign).
        Ty::Bytes => format!("AlmideRcCow::<AlmideList<u8>>::from({expr_str})"),
        Ty::Matrix => format!("AlmideRcCow::<AlmideMatrix>::from({expr_str})"),
        Ty::Applied(TC::Matrix, _) => {
            format!("AlmideRcCow::from({expr_str})")
        }
        Ty::Applied(TC::List, args) => {
            let inner = rc_cow_result_glue("__e".to_string(), &args[0]);
            format!("{expr_str}.into_iter().map(|__e| {inner}).collect::<AlmideList<_>>()")
        }
        Ty::Applied(TC::Option, args) => {
            let inner = rc_cow_result_glue("__e".to_string(), &args[0]);
            format!("{expr_str}.map(|__e| {inner})")
        }
        Ty::Applied(TC::Result, args) => {
            let mut out = expr_str;
            if rc_cow_needs_glue(&args[0]) {
                let ok_g = rc_cow_result_glue("__e".to_string(), &args[0]);
                out = format!("{out}.map(|__e| {ok_g})");
            }
            if args.len() > 1 && rc_cow_needs_glue(&args[1]) {
                let err_g = rc_cow_result_glue("__e".to_string(), &args[1]);
                out = format!("{out}.map_err(|__e| {err_g})");
            }
            out
        }
        Ty::Tuple(ts) => {
            let names: Vec<String> = (0..ts.len()).map(|i| format!("__t{i}")).collect();
            let parts: Vec<String> = ts
                .iter()
                .zip(&names)
                .map(|(t, n)| rc_cow_result_glue(n.clone(), t))
                .collect();
            format!(
                "{{ let ({}) = {expr_str}; ({}) }}",
                super::helpers::tuple_elems_join(&names),
                super::helpers::tuple_elems_join(&parts)
            )
        }
        _ => expr_str,
    }
}

/// #617: the reverse boundary — a runtime fn whose signature takes a CONCRETE
/// container of raw elements (`&[AlmideMatrix]`), where deref coercion cannot
/// see through the AlmideRcCow ELEMENTS. Element-cloned at the call site; the only
/// such runtime family today is `matrix.concat_cols_many`.
fn rc_cow_arg_needs_raw_elems(symbol: &str) -> bool {
    symbol == "almide_rt_matrix_concat_cols_many"
}

/// #617: the inverse of [`rc_cow_result_glue`] — convert an AlmideRcCow-shaped value
/// expression back to the RAW shape a shared STATIC stores (an `Rc` inside a
/// static is not `Sync`, and fan threads read globals, so top-lets keep the raw
/// `Vec<u8>` / `AlmideMatrix` layout; locals re-wrap at the read boundary).
pub(super) fn rc_cow_unglue(expr_str: String, ty: &Ty) -> String {
    use almide_lang::types::constructor::TypeConstructorId as TC;
    if !rc_cow_needs_glue(ty) {
        return expr_str;
    }
    match ty {
        Ty::Bytes | Ty::Matrix | Ty::Applied(TC::Matrix, _) => {
            format!("AlmideRcCow::into_inner({expr_str})")
        }
        Ty::Applied(TC::List, args) => {
            let inner = rc_cow_unglue("__e".to_string(), &args[0]);
            format!("{expr_str}.into_iter().map(|__e| {inner}).collect::<AlmideList<_>>()")
        }
        Ty::Applied(TC::Option, args) => {
            let inner = rc_cow_unglue("__e".to_string(), &args[0]);
            format!("{expr_str}.map(|__e| {inner})")
        }
        Ty::Applied(TC::Result, args) => {
            let mut out = expr_str;
            if rc_cow_needs_glue(&args[0]) {
                let ok_g = rc_cow_unglue("__e".to_string(), &args[0]);
                out = format!("{out}.map(|__e| {ok_g})");
            }
            if args.len() > 1 && rc_cow_needs_glue(&args[1]) {
                let err_g = rc_cow_unglue("__e".to_string(), &args[1]);
                out = format!("{out}.map_err(|__e| {err_g})");
            }
            out
        }
        Ty::Tuple(ts) => {
            let names: Vec<String> = (0..ts.len()).map(|i| format!("__t{i}")).collect();
            let parts: Vec<String> = ts
                .iter()
                .zip(&names)
                .map(|(t, n)| rc_cow_unglue(n.clone(), t))
                .collect();
            format!(
                "{{ let ({}) = {expr_str}; ({}) }}",
                super::helpers::tuple_elems_join(&names),
                super::helpers::tuple_elems_join(&parts)
            )
        }
        _ => expr_str,
    }
}

/// #617: render a type for a shared STATIC — the AlmideRcCow value shape textually
/// reverted to the raw storage shape (AlmideRcCow only ever wraps these two types,
/// so the rewrite is total and unambiguous).
pub(super) fn rc_cow_raw_type(ty_str: &str) -> String {
    ty_str
        .replace("AlmideRcCow<AlmideList<u8>>", "AlmideList<u8>")
        .replace("AlmideRcCow<AlmideMatrix>", "AlmideMatrix")
}

/// #617: TRUE iff `symbol` names a NATIVE runtime fn (raw `Vec<u8>` /
/// `AlmideMatrix` signatures) rather than a USER-module fn that received the
/// same `almide_rt_<m>_` prefixing (whose generated signature already carries
/// the mapped AlmideRcCow types — gluing it would double-wrap, the nn E0283).
/// Decided against the runtime-module registry, the one source of truth for
/// what ships raw native signatures.
///
/// Three runtime modules — `http`, `json`, `regex` — declare their intrinsics
/// under the older `almide_<module>_…` spelling with no `rt_` segment
/// (`almide_http_get_bytes`). That spelling is the runtime's own too, and a
/// user-module fn never receives it (the normalizer only ever prefixes
/// `almide_rt_`), so it is judged against the same registry (#2497: the
/// `Result[Bytes, String]` of the since-removed `http.get_bytes` reached a `let` binding raw —
/// `let mut b: AlmideRcCow<Vec<u8>> = (almide_http_get_bytes(u))?;`, rustc
/// E0308 after a green `check`, while every `almide_rt_` sibling glued).
///
/// A symbol some bundled fn declares `@intrinsic` is a runtime fn by its
/// declaration, whatever its spelling coincides with: `almide_regex_find` is
/// the runtime leaf even though `regex.find` (whose name the spelling decodes
/// to) has an Almide body (#4217).
fn rc_cow_symbol_is_native_runtime(symbol: &str) -> bool {
    if almide_ir::mut_args::is_bundled_intrinsic_symbol(symbol) {
        return true;
    }
    let Some(rest) = symbol.strip_prefix("almide_") else {
        return false;
    };
    let rest = match rest.strip_prefix("rt_") {
        Some(r) => r,
        None if LEGACY_RUNTIME_SYMBOL_MODULES.iter().any(|m| {
            rest.strip_prefix(m).is_some_and(|r| r.starts_with('_'))
        }) => rest,
        None => return false,
    };
    crate::generated::rust_runtime::RUST_RUNTIME_MODULES.iter().any(|(m, _)| {
        rest.strip_prefix(m).and_then(|r| r.strip_prefix('_')).is_some_and(|func| {
            // A bundled stdlib fn with an Almide body (`bytes.get_i8`) renders
            // as a generated fn in the runtime spelling, but its params are the
            // mapped `&AlmideRcCow<Vec<u8>>` of user code: a Bytes global must
            // reach it glued, exactly as it reaches a user fn.
            !almide_ir::mut_args::stdlib_fn_has_almide_body(m, func)
        })
    })
}

/// The runtime modules whose intrinsic symbols are spelled `almide_<module>_…`
/// rather than `almide_rt_<module>_…` (see `rc_cow_symbol_is_native_runtime`).
/// Closed set: `grep -ho '@intrinsic("almide_[a-z]*_' stdlib/*.almd | grep -v rt_`.
const LEGACY_RUNTIME_SYMBOL_MODULES: &[&str] = &["http", "json", "regex"];

/// Inline numeric casts. Extracted from `render_runtime_call` (cog>30
/// decomposition): `Some` mirrors the original's early `return`, `None`
/// falls through to the next check.
fn try_render_numeric_cast(ctx: &RenderContext, symbol: &almide_base::intern::Sym, args: &[IrExpr]) -> Option<String> {
    match symbol.as_str() {
        "almide_rt_float_from_int" | "almide_rt_int_to_float" if args.len() == 1 => {
            Some(format!("({} as f64)", render_expr(ctx, &args[0])))
        }
        "almide_rt_float_to_int" if args.len() == 1 => {
            Some(format!("({} as i64)", render_expr(ctx, &args[0])))
        }
        _ => None,
    }
}

/// A `&mut` argument's place in a cell ([`global_mut_place`]).
enum GlobalPlace {
    /// A `var` global in a `RefCell<Rc<T>>`, and the field path below it
    /// (`.a.xs`, empty for the global itself).
    Block { static_name: String, suffix: String },
    /// A scalar in a `Cell`, whose value is read and set whole: there is no
    /// block to borrow or take. A `var` global (`TopLetStorage::Cell`), or a
    /// local a closure shares (`Rc<Cell<T>>`).
    Scalar { name: String, global: bool },
    /// A heap local a closure shares (`AlmideSharedMut<T>`), and the field path
    /// below it. A place only for a call that may run the closure
    /// ([`may_run_closures`]); any other borrows the cell for the call
    /// (`try_render_borrow_shared_mut`), which copies nothing.
    Shared { name: String, suffix: String },
}

impl GlobalPlace {
    fn scalar_read(name: &str, global: bool) -> String {
        if global { format!("{name}.with(|__almide_gc| __almide_gc.get())") } else { format!("{name}.get()") }
    }
    fn scalar_set(name: &str, global: bool, value: &str) -> String {
        if global { format!("{name}.with(|__almide_gc| __almide_gc.set({value}));") } else { format!("{name}.set({value});") }
    }
}

/// A `&mut` argument whose place is rooted at a `var` global (#2946): the
/// global's static and the field path below it — `&mut g` → `G` and no path,
/// `&mut g.a.xs` → `G` and `.a.xs`. Such a place has no Rust spelling
/// outside the global's cell: rendered as an ordinary expression it became
/// `&mut G.with(|c| (**c.borrow()).clone()).xs`, a write onto a discarded
/// clone (native lost the write, wasm kept it) — or, for a scalar global,
/// `&mut G.with(|c| c.get())`, a write onto a copy (#5300). A scalar local a
/// closure shares has the same trouble (`&mut x.get()`) and is a place here
/// too. A heap one is when the callee may run that closure (`runs_closures`),
/// and lends its cell otherwise (`try_render_borrow_shared_mut`). `allow_clone` admits the
/// `Clone` spelling an in-place runtime mutator's `args[0]` may carry.
fn global_mut_place(ctx: &RenderContext, arg: &IrExpr, allow_clone: bool, runs_closures: bool) -> Option<GlobalPlace> {
    use almide_ir::top_let_storage::TopLetStorage as Tls;
    let inner = match &arg.kind {
        IrExprKind::Borrow { expr, mutable: true, .. } => expr,
        IrExprKind::Clone { expr } if allow_clone => expr,
        _ => return None,
    };
    let mut path: Vec<String> = Vec::new();
    let suffix = |path: &[String]| path.iter().rev().map(|f| format!(".{f}")).collect::<String>();
    let mut cur: &IrExpr = inner;
    loop {
        match &cur.kind {
            IrExprKind::Member { object, field } => {
                path.push(ctx.field_ident(field.as_str()).to_string());
                cur = object;
            }
            IrExprKind::TupleIndex { object, index } => {
                path.push(index.to_string());
                cur = object;
            }
            // Clone insertion spells a tuple projection's object as
            // `Clone(Var t)` (`t.clone().0`); the place is still `t.0`.
            IrExprKind::Clone { expr } if !path.is_empty() => cur = expr,
            IrExprKind::Var { id } if ctx.ann.is_shared_mut(id) => {
                let name = ctx.var_name(*id).to_string();
                return if almide_ir::top_let_storage::capture_copy_cell(&ctx.var_table.get(*id).ty) {
                    path.is_empty().then_some(GlobalPlace::Scalar { name, global: false })
                } else {
                    runs_closures.then(|| GlobalPlace::Shared { name, suffix: suffix(&path) })
                };
            }
            IrExprKind::Var { id } => {
                let info = ctx.ann.global(*id)?;
                let static_name = info.static_name.clone();
                return match info.storage {
                    Tls::RcRefCell => Some(GlobalPlace::Block { static_name, suffix: suffix(&path) }),
                    Tls::Cell => Some(GlobalPlace::Scalar { name: static_name, global: true }),
                    Tls::Const | Tls::Lazy { .. } => None,
                };
            }
            _ => return None,
        }
    }
}

/// Render a call one of whose `&mut` arguments is a global place
/// ([`global_mut_place`]) INSIDE the global's cell, so the mutation lands on
/// the stored value — the call-level twin of the field-assign template
/// (`G.with(|c| Rc::make_mut(&mut *c.borrow_mut()).f = v)`):
///
/// `G.with(|__almide_gc0| f(&mut std::rc::Rc::make_mut(&mut *__almide_gc0.borrow_mut()).xs, a))`
///
/// A root place passes `Rc::make_mut(…)` itself (already `&mut T`). Every
/// other argument renders through `render_arg`; `BorrowInsertion`'s hoist
/// (`HoistCx::must_hoist`) has already moved out any sibling that reads the
/// global or runs user code, so none re-borrows the cell while it is held.
/// The closure parameter is `__almide_gc<k>`, never a name a user binding can take.
/// `None` when no argument is a global place.
///
/// That form holds `borrow_mut` for the whole call, so it is only taken when
/// the callee cannot run user code: a native runtime mutator none of whose
/// arguments is a closure. Any other callee — a user fn, or a call handed a
/// closure — may read or write the same global from inside the call and
/// would re-borrow the held cell (`already mutably borrowed`, #2960). Such a
/// call, and any call with a scalar place (a `Cell` lends none), copies each place out, calls on the copy, and writes it back
/// ([`render_call_with_copied_global_places`]). So does a heap local handed to a
/// callee that may run the closure sharing it.
fn render_call_through_global_places(
    ctx: &RenderContext,
    callee: &str,
    args: &[IrExpr],
    allow_clone_at_0: bool,
    kind: GlobalPlaceCallee,
    render_arg: &dyn Fn(&IrExpr) -> String,
) -> Option<String> {
    let places: Vec<Option<GlobalPlace>> = args.iter().enumerate()
        .map(|(i, a)| global_mut_place(ctx, a, allow_clone_at_0 && i == 0, false))
        .collect();
    let closure_arg = args.iter().any(|a| matches!(a.ty, almide_lang::types::Ty::Fn { .. }));
    let shares = |a: &IrExpr| matches!(global_mut_place(ctx, a, false, true), Some(GlobalPlace::Shared { .. }));
    if args.iter().any(shares) && may_run_closures(ctx, args, closure_arg, kind) {
        let places: Vec<Option<GlobalPlace>> = args.iter().enumerate()
            .map(|(i, a)| global_mut_place(ctx, a, allow_clone_at_0 && i == 0, true))
            .collect();
        return Some(render_call_with_copied_global_places(callee, args, &places, render_arg));
    }
    if places.iter().all(Option::is_none) { return None; }
    match kind {
        GlobalPlaceCallee::User => return Some(render_call_with_copied_global_places(callee, args, &places, render_arg)),
        _ if closure_arg || places.iter().flatten().any(|p| matches!(p, GlobalPlace::Scalar { .. })) => return Some(render_call_with_copied_global_places(callee, args, &places, render_arg)),
        GlobalPlaceCallee::Stdlib => {
            return Some(match render_call_with_taken_global_places(callee, args, &places, render_arg) {
                Some(taken) => taken,
                None => render_call_with_copied_global_places(callee, args, &places, render_arg),
            });
        }
        GlobalPlaceCallee::Runtime => {}
    }
    let mut cells: Vec<String> = Vec::new();
    let rendered: Vec<String> = args.iter().zip(&places).map(|(a, place)| match place {
        Some(GlobalPlace::Block { static_name, suffix }) => {
            let k = cells.len();
            cells.push(static_name.clone());
            let target = format!("std::rc::Rc::make_mut(&mut *__almide_gc{k}.borrow_mut())");
            if suffix.is_empty() { target } else { format!("&mut {target}{suffix}") }
        }
        Some(GlobalPlace::Scalar { .. } | GlobalPlace::Shared { .. }) => unreachable!("a call with such a place took the copying form"),
        None => render_arg(a),
    }).collect();
    let mut out = format!("{}({})", callee, rendered.join(", "));
    for (k, static_name) in cells.iter().enumerate().rev() {
        out = format!("{static_name}.with(|__almide_gc{k}| {out})");
    }
    Some(out)
}

/// May the callee run a closure of this program, and so reach a local one
/// shares? A fn names no local, so it can only be handed the closure: by an
/// argument whose type has room for one (the `mut` one's own included), or
/// through a module `var` that has. A native runtime fn reads no module `var`
/// and calls only an argument that is itself a closure.
fn may_run_closures(ctx: &RenderContext, args: &[IrExpr], closure_arg: bool, kind: GlobalPlaceCallee) -> bool {
    closure_arg
        || kind == GlobalPlaceCallee::User
            && (ctx.ann.var_global_holds_fn || args.iter().any(|a| super::may_hold_closure(ctx, &a.ty)))
}

/// Who a call with a global `&mut` place reaches ([`render_call_through_global_places`]).
#[derive(Clone, Copy, PartialEq)]
enum GlobalPlaceCallee {
    /// A native runtime fn (raw signature, runs no user code): the call runs
    /// inside the global's cell.
    Runtime,
    /// A bundled stdlib fn with an Almide body whose arguments cannot carry
    /// user code in: it names no user global and runs no user fn, so it
    /// cannot observe the global while the call holds its block.
    Stdlib,
    /// Anything that may run user code: copy in, write back.
    User,
}

/// Who a call of the runtime spelling `symbol` reaches. A user-module fn
/// normalized into it runs user code. A bundled stdlib fn with an Almide body
/// does not, unless an argument can carry it in (#4550): it takes the global's
/// block for the call.
fn runtime_symbol_callee(symbol: &str, args: &[IrExpr]) -> GlobalPlaceCallee {
    if rc_cow_symbol_is_native_runtime(symbol) {
        GlobalPlaceCallee::Runtime
    } else if stdlib_symbol_has_almide_body(symbol) && args.iter().all(|a| inert_arg_ty(&a.ty)) {
        GlobalPlaceCallee::Stdlib
    } else {
        GlobalPlaceCallee::User
    }
}

/// Does `symbol` (the runtime spelling `almide_rt_<module>_<fn>`) name a
/// bundled stdlib fn with an Almide body? Decided by the declaration.
fn stdlib_symbol_has_almide_body(symbol: &str) -> bool {
    let Some(rest) = symbol.strip_prefix("almide_rt_") else { return false };
    almide_lang::stdlib_info::BUNDLED_MODULES.iter().any(|m| {
        rest.strip_prefix(m)
            .and_then(|r| r.strip_prefix('_'))
            .is_some_and(|func| almide_ir::mut_args::stdlib_fn_has_almide_body(m, func))
    })
}

/// A type no user fn can hide in: scalars, text, bytes and the builtin
/// containers of such — never a function, a record, a variant or a type
/// variable (a user type's protocol impl could run user code).
fn inert_arg_ty(t: &Ty) -> bool {
    match t {
        Ty::Applied(_, args) | Ty::Tuple(args) => args.iter().all(inert_arg_ty),
        Ty::Fn { .. } | Ty::Named(..) | Ty::Record { .. } | Ty::OpenRecord { .. } | Ty::Variant { .. } => false,
        Ty::TypeVar(_) | Ty::Union(_) | Ty::Unknown | Ty::Never => false,
        _ => true,
    }
}

/// The TAKE form of a call with global `&mut` places, for a callee that
/// cannot observe the global ([`GlobalPlaceCallee::Stdlib`], #4550). The
/// copy-in form cloned the whole block per call: `bytes.put_f32_le(buf, …)`
/// on a module-level buffer copied every byte of it for a 4-byte write. Here
/// the place's value moves out of its cell (left empty for the call, which
/// cannot read it), the callee writes it in place, and it moves back:
///
/// `({ let mut __almide_gp0 = AlmideRcCow::<Vec<u8>>::from_rc(G.with(|__almide_gc| std::mem::replace(&mut *__almide_gc.borrow_mut(), almide_empty_bytes_rc())));
///     let __almide_gr = f(&mut __almide_gp0, a);
///     G.with(|__almide_gc| *__almide_gc.borrow_mut() = (__almide_gp0).into_rc());
///     __almide_gr })`
///
/// for a Bytes global (its `Rc` is the callee's `AlmideRcCow`, so it moves
/// whole and nothing is allocated); a list place moves its `Vec` out with
/// `std::mem::take(Rc::make_mut(..))` instead.
///
/// `Rc::make_mut` keeps value semantics: a snapshot sharing the block
/// (`let snap = g`) still makes the take copy it first. Only a place whose
/// value has an empty default (Bytes, a list) is taken, and one global at
/// most once; `None` otherwise, and the caller copies. A sibling argument
/// that reads the global never sees it empty: `BorrowInsertion`'s hoist
/// (`HoistCx::must_hoist`) has already moved it in front of the whole call,
/// as for the two forms below.
fn render_call_with_taken_global_places(
    callee: &str,
    args: &[IrExpr],
    places: &[Option<GlobalPlace>],
    render_arg: &dyn Fn(&IrExpr) -> String,
) -> Option<String> {
    use almide_lang::types::constructor::TypeConstructorId as TC;
    let mut taken: Vec<&str> = Vec::new();
    for (a, place) in args.iter().zip(places) {
        let static_name = match place {
            Some(GlobalPlace::Block { static_name, .. }) => static_name,
            Some(GlobalPlace::Scalar { .. } | GlobalPlace::Shared { .. }) => return None,
            None => continue,
        };
        let ty = match &a.kind {
            IrExprKind::Borrow { expr: inner, .. } | IrExprKind::Clone { expr: inner } => &inner.ty,
            _ => &a.ty,
        };
        if !matches!(ty, Ty::Bytes | Ty::Applied(TC::List, _)) || taken.contains(&static_name.as_str()) {
            return None;
        }
        taken.push(static_name);
    }
    let mut take_out: Vec<String> = Vec::new();
    let mut put_back: Vec<String> = Vec::new();
    let rendered: Vec<String> = args.iter().zip(places).map(|(a, place)| match place {
        Some(GlobalPlace::Scalar { .. } | GlobalPlace::Shared { .. }) => unreachable!("returned above"),
        Some(GlobalPlace::Block { static_name, suffix }) => {
            let k = take_out.len();
            let ty = match &a.kind {
                IrExprKind::Borrow { expr: inner, .. } | IrExprKind::Clone { expr: inner } => &inner.ty,
                _ => &a.ty,
            };
            let cell = "std::rc::Rc::make_mut(&mut *__almide_gc.borrow_mut())";
            // A root Bytes place moves its cell's `Rc` itself (the callee's
            // `AlmideRcCow` is that `Rc`), leaving the shared empty
            // placeholder: nothing is allocated for the call.
            let (read, back) = if suffix.is_empty() && matches!(ty, Ty::Bytes) {
                (
                    format!("AlmideRcCow::<AlmideList<u8>>::from_rc({static_name}.with(|__almide_gc| std::mem::replace(&mut *__almide_gc.borrow_mut(), almide_empty_bytes_rc())))"),
                    format!("{static_name}.with(|__almide_gc| *__almide_gc.borrow_mut() = (__almide_gp{k}).into_rc());"),
                )
            } else if suffix.is_empty() {
                (
                    rc_cow_result_glue(format!("{static_name}.with(|__almide_gc| std::mem::take({cell}))"), ty),
                    format!("{static_name}.with(|__almide_gc| *{cell} = (__almide_gp{k}).into());"),
                )
            } else {
                (
                    format!("{static_name}.with(|__almide_gc| std::mem::take(&mut {cell}{suffix}))"),
                    format!("{static_name}.with(|__almide_gc| {cell}{suffix} = __almide_gp{k});"),
                )
            };
            take_out.push(format!("let mut __almide_gp{k} = {read};"));
            put_back.push(back);
            format!("&mut __almide_gp{k}")
        }
        None => render_arg(a),
    }).collect();
    Some(format!(
        "({{ {} let __almide_gr = {}({}); {} __almide_gr }})",
        take_out.join(" "),
        callee,
        rendered.join(", "),
        put_back.join(" "),
    ))
}

/// The copy-in / write-back form of a call with global `&mut` places (#2960),
/// the native twin of the C-132 lowering wasm and the interpreter use: each
/// place is copied out of its cell, the callee mutates the copy, and the copy
/// is stored back into the place when the call returns. No cell borrow is
/// held while the callee runs, so the callee may read or write the global
/// freely; what it observes is the one semantics all three legs share —
/// the global still holds its PRE-call value during the call, and the
/// write-back overwrites whatever the callee stored into that same place
/// (other fields the callee wrote are kept).
///
/// A heap local shared with a closure the callee may run has the same form
/// over its own cell (`(*x.borrow()).clone()`, `*x.borrow_mut() = ..`).
///
/// `({ let mut __almide_gp0 = G.with(|__almide_gc| (**__almide_gc.borrow()).xs.clone());
///     let __almide_gr = f(&mut __almide_gp0, a);
///     G.with(|__almide_gc| std::rc::Rc::make_mut(&mut *__almide_gc.borrow_mut()).xs = __almide_gp0);
///     __almide_gr })`
///
/// Sibling arguments are rendered in the call itself, after the copies:
/// `BorrowInsertion`'s hoist has already moved any that read the global or
/// run user code in front of the whole call.
fn render_call_with_copied_global_places(
    callee: &str,
    args: &[IrExpr],
    places: &[Option<GlobalPlace>],
    render_arg: &dyn Fn(&IrExpr) -> String,
) -> String {
    let mut copy_in: Vec<String> = Vec::new();
    let mut write_back: Vec<String> = Vec::new();
    let rendered: Vec<String> = args.iter().zip(places).map(|(a, place)| match place {
        // A scalar's `Cell` is read and set whole (#5300).
        Some(GlobalPlace::Scalar { name, global }) => {
            let k = copy_in.len();
            copy_in.push(format!("let mut __almide_gp{k} = {};", GlobalPlace::scalar_read(name, *global)));
            write_back.push(GlobalPlace::scalar_set(name, *global, &format!("__almide_gp{k}")));
            format!("&mut __almide_gp{k}")
        }
        // The cell holds the callee's own type, so neither way needs glue.
        Some(GlobalPlace::Shared { name, suffix }) => {
            let k = copy_in.len();
            copy_in.push(format!("let mut __almide_gp{k} = (*{name}.borrow()){suffix}.clone();"));
            write_back.push(format!("(*{name}.borrow_mut()){suffix} = __almide_gp{k};"));
            format!("&mut __almide_gp{k}")
        }
        Some(GlobalPlace::Block { static_name, suffix }) => {
            let k = copy_in.len();
            // The global stores the RAW Bytes/Matrix shape (#617); the callee's
            // `&mut` param is the mapped `AlmideRcCow` one (a runtime callee's raw
            // `&mut Vec<u8>` deref-coerces from it), and the write-back `.into()`
            // turns it raw again.
            let ty = match &a.kind {
                IrExprKind::Borrow { expr: inner, .. } => &inner.ty,
                _ => &a.ty,
            };
            let read = format!("{static_name}.with(|__almide_gc| (**__almide_gc.borrow()){suffix}.clone())");
            let read = if suffix.is_empty() { rc_cow_result_glue(read, ty) } else { read };
            copy_in.push(format!("let mut __almide_gp{k} = {read};"));
            write_back.push(if suffix.is_empty() {
                format!("{static_name}.with(|__almide_gc| *__almide_gc.borrow_mut() = std::rc::Rc::new((__almide_gp{k}).into()));")
            } else {
                format!("{static_name}.with(|__almide_gc| std::rc::Rc::make_mut(&mut *__almide_gc.borrow_mut()){suffix} = __almide_gp{k});")
            });
            format!("&mut __almide_gp{k}")
        }
        None => render_arg(a),
    }).collect();
    format!(
        "({{ {} let __almide_gr = {}({}); {} __almide_gr }})",
        copy_in.join(" "),
        callee,
        rendered.join(", "),
        write_back.join(" "),
    )
}

/// Mutating stdlib calls on an `AlmideRcCow` var route through `.make_mut()`
/// so the mutation hits the shared backing store, not a clone. The mutator
/// set is the one source of truth in `pass_licm::is_inplace_mutator`.
/// A global target (and any global-rooted `&mut` place, #2946) is rendered by
/// [`render_call_through_global_places`] before this is reached.
/// Extracted from `render_runtime_call`: `Some` mirrors the original's
/// early `return`, `None` falls through to the default owned-args render.
fn try_render_mutating_runtime_call(ctx: &RenderContext, symbol: &almide_base::intern::Sym, args: &[IrExpr]) -> Option<String> {
    if args.is_empty() { return None; }
    if !crate::pass_licm::is_inplace_mutator(symbol.as_str()) { return None; }
    let (IrExprKind::Borrow { expr: inner, .. } | IrExprKind::Clone { expr: inner }) = &args[0].kind else { return None; };
    let IrExprKind::Var { id } = &inner.kind else { return None; };
    let name = ctx.var_name(*id).to_string();
    match ctx.ann.get_var_storage(id) {
        VarStorage::RcCow => {
            let rest_args = args[1..].iter().map(|a| render_expr(ctx, a))
                .collect::<Vec<_>>().join(", ");
            let call_args = if rest_args.is_empty() {
                format!("{}.make_mut()", name)
            } else {
                format!("{}.make_mut(), {}", name, rest_args)
            };
            Some(format!("{}({})", symbol.as_str(), call_args))
        }
        _ => None,
    }
}

/// Default: render all args as owned. Extracted from `render_runtime_call`.
fn render_runtime_call_args_owned(ctx: &RenderContext, symbol: &almide_base::intern::Sym, args: &[IrExpr]) -> String {
    args
        .iter()
        .map(|a| render_runtime_call_arg_owned(ctx, symbol, a))
        .collect::<Vec<_>>()
        .join(", ")
}

/// A call that reached the walker as `module.func`, `symbol` being its Rust
/// name. A package module's fn is user code: its Bytes/Matrix params are the
/// mapped `&AlmideRcCow<…>`, so a module variable reaches it glued (#5211), and
/// a module variable its `mut` param writes goes through the variable's cell
/// (#5300), both as for a fn of the caller's own file. A stdlib fn is judged by
/// its symbol.
fn render_module_call(ctx: &RenderContext, module: &str, symbol: &str, args: &[IrExpr]) -> String {
    let stdlib = almide_lang::stdlib_info::is_stdlib_module(module);
    let sym = almide_base::intern::sym(symbol);
    let render_arg = |a: &IrExpr| if stdlib { render_runtime_call_arg_owned(ctx, &sym, a) } else { render_user_call_arg(ctx, a) };
    let callee = if stdlib { runtime_symbol_callee(symbol, args) } else { GlobalPlaceCallee::User };
    let allow_clone = stdlib && crate::pass_licm::is_inplace_mutator(symbol);
    render_call_through_global_places(ctx, symbol, args, allow_clone, callee, &render_arg)
        .unwrap_or_else(|| format!("{symbol}({})", args.iter().map(render_arg).collect::<Vec<_>>().join(", ")))
}

/// One argument of [`render_runtime_call_args_owned`].
fn render_runtime_call_arg_owned(ctx: &RenderContext, symbol: &almide_base::intern::Sym, a: &IrExpr) -> String {
    // A user-module fn normalized into the RuntimeCall spelling
    // (`almide_rt_<module>_<fn>`) takes the mapped `&AlmideRcCow<Vec<u8>>`,
    // as a user callee does: a Bytes global reaches it glued (#2937).
    if !rc_cow_symbol_is_native_runtime(symbol.as_str()) {
        return render_user_call_arg(ctx, a);
    }
    // #3318: `&xs[i]` of a Bytes/Matrix element read out of a captured cell
    // stays a snapshot `&almide_index!(..)` — a block whose `AlmideRcCow` tail
    // rustc checks against the raw param type it expects (E0308), where a
    // reference would have deref-coerced. `&*` takes the raw value out
    // first. (A global's elements are stored raw already.)
    if let IrExprKind::Borrow { expr: inner, as_str: false, mutable: false } = &a.kind
        && let IrExprKind::IndexAccess { object, .. } = &inner.kind
        && let IrExprKind::Var { id } = &object.kind
        && ctx.ann.global(*id).is_none()
        && matches!(inner.ty, Ty::Bytes | Ty::Matrix | Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Matrix, _))
    {
        return format!("(&*{})", render_expr(ctx, inner));
    }
    // A Bytes/Matrix result of an ALMIDE-BODIED stdlib fn unwrapped in place
    // (`bytes.len(unix.shm_read(f, 0, 2)!)`): the callee returns the mapped
    // `AlmideRcCow`, and `&(call)?` hands the `?` match the raw param type as
    // its expectation (E0308 on the arm). `*` checks its operand with no
    // expectation, so `&*` deref-coerces exactly as a reference would.
    if let IrExprKind::Borrow { expr: inner, as_str: false, mutable: false } = &a.kind
        && let IrExprKind::Unwrap { expr: call } | IrExprKind::Try { expr: call } = &inner.kind
        && let IrExprKind::RuntimeCall { symbol: callee, .. } = &call.kind
        && !rc_cow_symbol_is_native_runtime(callee.as_str())
        && matches!(inner.ty, Ty::Bytes | Ty::Matrix | Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Matrix, _))
    {
        return format!("(&*{})", render_expr(ctx, inner));
    }
    // #617: a concrete container-of-raw runtime param cannot deref-coerce
    // through AlmideRcCow ELEMENTS — clone them out at this (rare) boundary. The
    // closure param is EXPLICITLY typed: the producer side may itself be
    // result glue ending in `collect::<Vec<_>>()`, whose `_` only resolves
    // from this consumer. The param is a slice, so the collected Vec is
    // borrowed here whatever the argument's own shape: a local arrives as
    // a `Borrow` (whose `&` would otherwise bind to the chain by accident), a
    // fn parameter does not (#3638).
    if rc_cow_arg_needs_raw_elems(symbol.as_str()) && rc_cow_needs_glue(&a.ty) {
        let src = match &a.kind {
            IrExprKind::Borrow { expr: inner, as_str: false, .. } => inner.as_ref(),
            _ => a,
        };
        let s = render_expr(ctx, src);
        let elem = match &a.ty {
            Ty::Applied(almide_lang::types::constructor::TypeConstructorId::List, es)
                if es.len() == 1 =>
            {
                render_type(ctx, &es[0])
            }
            _ => "_".to_string(),
        };
        format!("&({s}).iter().map(|__e: &{elem}| (**__e).clone()).collect::<AlmideList<_>>()")
    } else {
        render_expr_owned(ctx, a)
    }
}

fn render_runtime_call(ctx: &RenderContext, symbol: &almide_base::intern::Sym, args: &[IrExpr]) -> String {
    if let Some(rendered) = try_render_numeric_cast(ctx, symbol, args) {
        return rendered;
    }
    let allow_clone = crate::pass_licm::is_inplace_mutator(symbol.as_str());
    if let Some(rendered) = render_call_through_global_places(ctx, symbol.as_str(), args, allow_clone,
        runtime_symbol_callee(symbol.as_str(), args), &|a| render_runtime_call_arg_owned(ctx, symbol, a))
    {
        return rendered;
    }
    if let Some(rendered) = try_render_mutating_runtime_call(ctx, symbol, args) {
        return rendered;
    }
    // A prelude MACRO (`almide_index_ref!`, `almide_list_get_ref!`) takes
    // its operands as PLACES: they render as written, never owned out of
    // an `AlmideRcCow` binding.
    if symbol.as_str().ends_with('!') {
        let args_str = args.iter().map(|a| render_expr(ctx, a)).collect::<Vec<_>>().join(", ");
        return format!("{}({})", symbol.as_str(), args_str);
    }
    // The slot-hinted field lookup's hint is a `usize` in the runtime's
    // signature (#1679); the IR carries it as an `Int`, whose `i64` suffix
    // would not type. The literal renders bare.
    if symbol.as_str() == "almide_rt_value_field_ref_at" {
        let rendered: Vec<String> = args.iter().enumerate().map(|(i, a)| match &a.kind {
            IrExprKind::LitInt { value } if i == 2 => value.to_string(),
            _ => render_expr_owned(ctx, a),
        }).collect();
        return format!("{}({})", symbol.as_str(), rendered.join(", "));
    }
    let args_str = render_runtime_call_args_owned(ctx, symbol, args);
    format!("{}({})", symbol.as_str(), args_str)
}

/// A COMPOUND interpolation part — one whose value has no `Display` and must be
/// rendered via `AlmideRepr` to its Almide-literal form. Scalars (numbers,
/// `Bool`, `Unit`) and bare `String` keep their plain `{}` Display path so the
/// emitted code for existing programs is byte-identical.
///
/// Scope: the types backed by an `AlmideRepr` impl on BOTH targets, recursively
/// composed — the structural containers (`List`, `Map`, `Set`, `Option`,
/// `Result`, `Tuple`) plus user-defined records and variants. A record/variant
/// is identified by name via `ctx.repr_named_types` (the set of types that got a
/// generated `AlmideRepr` impl); an anonymous record (`Ty::Record`/`OpenRecord`)
/// is always repr-backed. Closure-bearing types are excluded from the set, so a
/// value with an `Fn` field stays on the Display path (it has no repr).
/// Render a key/value type for an empty-map turbofish, erasing unresolved
/// named typevars to `_` exactly like the empty-list `inner_type` path.
fn render_map_type_arg(ctx: &RenderContext, ty: &Ty) -> String {
    let ty = if ty_has_named_typevar(ty) { erase_named_typevars(ty.clone()) } else { ty.clone() };
    render_type(ctx, &ty)
}

/// The opaque-newtype layers around `ty` (`mod type Id = Int` is the struct
/// `Id(i64)`): how many there are and the type under the last one. The wasm
/// leg and the interp erase a newtype to its payload, so its string form is
/// the payload's (#2860). Bounded, so a malformed self-wrapping alias cannot
/// spin the renderer.
fn peel_newtypes(ctx: &RenderContext, ty: &Ty) -> (usize, Ty) {
    let mut depth = 0;
    let mut cur = ty.clone();
    while depth < 64 {
        let Ty::Named(name, _) = &cur else { break };
        let Some(target) = ctx.newtype_ctors.get(name) else { break };
        cur = target.clone();
        depth += 1;
    }
    (depth, cur)
}

fn ty_needs_repr(ctx: &RenderContext, ty: &Ty) -> bool {
    use TypeConstructorId::{List, Map, Set, Option as OptionId, Result as ResultId};
    match ty {
        // Backed container constructors → repr.
        Ty::Applied(id, _) => matches!(id, List | Map | Set | OptionId | ResultId),
        // Tuples → repr.
        Ty::Tuple(..) => true,
        // Anonymous records get an inline literal repr.
        Ty::Record { .. } | Ty::OpenRecord { .. } => true,
        // Named records/variants → repr only when a generated impl exists —
        // or the runtime's own, for a runtime-owned twin (`FileStat`,
        // `ProcessStatus`) the program references under the
        // reserved spelling: its impl lives in the runtime, so the route
        // holds with or without the bundled decl (#1829).
        //
        // Asked under the MODULE-QUALIFIED spelling too (#2496): a value
        // typed `fs.FileStat` and both these tables are keyed by the bare
        // name `render_type` emits — so the qualified spelling fell to the
        // `Display` path and rustc met the runtime type with no `Display`
        // (E0277), while the bare spelling of the same value printed fine.
        // An opaque newtype renders as its WRAPPED type (#2496, #2860): a
        // repr-backed target takes the newtype's delegating `AlmideRepr`
        // impl, anything else the Display path through `.0`
        // (`render_string_interp`).
        Ty::Named(..) if peel_newtypes(ctx, ty).0 > 0 => ty_needs_repr(ctx, &peel_newtypes(ctx, ty).1),
        Ty::Named(name, _) => {
            let bare = name.as_str().rsplit('.').next().unwrap_or(name.as_str());
            ctx.repr_named_types.contains(name)
                || ctx.repr_named_types.contains(&almide_base::intern::sym(bare))
                || (ctx.ann.runtime_owned_types.contains_key(bare)
                    && super::runtime_owned::has_runtime_repr(bare))
        }
        // Everything else (scalars, String, Bool, Unit, Fn, Unknown, …) stays on
        // the Display path.
        _ => false,
    }
}

#[cfg(test)]
mod runtime_symbol_declaration_tests {
    use almide_lang::ast::Decl;

    /// #4217: a symbol a bundled fn declares `@intrinsic` is a runtime fn by
    /// that declaration. `almide_regex_find` decodes to `regex.find`, which
    /// has an Almide body — classifying by the spelling called the runtime
    /// leaf user code, and a `Bytes` result of such a leaf got no glue.
    #[test]
    fn a_declared_intrinsic_is_native_whatever_its_spelling_decodes_to() {
        assert!(
            almide_ir::mut_args::stdlib_fn_has_almide_body("regex", "find"),
            "the precondition moved: regex.find no longer has an Almide body"
        );
        assert!(almide_ir::mut_args::is_bundled_intrinsic_symbol("almide_regex_find"));
        assert!(super::rc_cow_symbol_is_native_runtime("almide_regex_find"));
    }

    /// #4217 (duplicate definition): a runtime symbol equal to the mangled
    /// name `almide_rt_<module>_<fn>` of a non-generic Almide-bodied bundled
    /// fn is defined twice in the generated crate (E0428) — once by the
    /// runtime, once by the rendered body. Read from the declarations, so a
    /// new leaf that collides is refused here rather than by rustc.
    #[test]
    fn no_intrinsic_symbol_is_the_mangled_name_of_an_almide_bodied_fn() {
        let mut collisions = Vec::new();
        for &module in almide_lang::stdlib_info::BUNDLED_MODULES {
            let Some(program) = almide_lang::stdlib_info::bundled_source(module).and_then(almide_lang::parse_cached) else {
                continue;
            };
            let ident = almide_base::names::module_ident(module);
            for d in &program.decls {
                let Decl::Fn { name, attrs, generics, .. } = d else { continue };
                let intrinsic = attrs.iter().any(|a| a.name.as_str() == "intrinsic");
                let generic = generics.as_ref().is_some_and(|g| !g.is_empty());
                if intrinsic || generic {
                    continue;
                }
                let mangled = format!("almide_rt_{}_{}", ident, name.as_str());
                if almide_ir::mut_args::is_bundled_intrinsic_symbol(&mangled) {
                    collisions.push(format!("{module}.{}", name.as_str()));
                }
            }
        }
        assert!(
            collisions.is_empty(),
            "an @intrinsic symbol equals the mangled name of these Almide-bodied fns: {collisions:?} — name the leaf `almide_rt_<module>___<leaf>`"
        );
    }
}

include!("expressions_control.rs");
