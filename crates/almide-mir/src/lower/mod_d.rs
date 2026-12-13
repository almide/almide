/// A sized-int WIDENING conversion call (`int.__to_int64(x)` over any sized int)
/// whose runtime is the IDENTITY on the canonical-i64 slot value: every integer width
/// lives sign-/zero-extended in one i64 (the `Ty` docs + `extern_wasm_abi` pin this),
/// and the Rust runtime is `n as i64` over that already-canonical value (`u64 as i64`
/// is the same bit-reinterpret the slot already holds). Returns the operand expr when
/// the shape applies — the lowering forwards the operand's value with NO call, and
/// `count_ir_calls` skips the node by the SAME predicate (mir == ir by construction).
pub fn identity_int_widening_call(e: &IrExpr) -> Option<&IrExpr> {
    let IrExprKind::Call {
        target: CallTarget::Module { module, func, .. },
        args,
        ..
    } = &e.kind
    else {
        return None;
    };
    is_identity_int_widening(module.as_str(), func.as_str(), args).then(|| &args[0])
}

/// The (module, func, args) core of [`identity_int_widening_call`], for the
/// producers that hold an UNPACKED Module call (`lower_pure_module_value_call`)
/// — one predicate, so the elision and the caps counter cannot drift apart.
pub fn is_identity_int_widening(module: &str, func: &str, args: &[IrExpr]) -> bool {
    if args.len() != 1 || module != "int" || func != "__to_int64" {
        return false;
    }
    matches!(
        args[0].ty,
        Ty::Int
            | Ty::Int8
            | Ty::Int16
            | Ty::Int32
            | Ty::Int64
            | Ty::UInt8
            | Ty::UInt16
            | Ty::UInt32
            | Ty::UInt64
    )
}

/// A `float.__from_int(x)` call over an `Int` — the sitofp floor (#806 step 2):
/// the lowering emits ONE `PrimKind::F64FromInt` (a `f64.convert_i64_s` in the
/// render, `as f64` natively) instead of the self-host runtime CALL, and
/// `count_ir_calls` skips the node by this SAME predicate (`mir == ir` by
/// construction). Returns the operand expr when the shape applies.
pub fn float_from_int_prim_call(e: &IrExpr) -> Option<&IrExpr> {
    let IrExprKind::Call {
        target: CallTarget::Module { module, func, .. },
        args,
        ..
    } = &e.kind
    else {
        return None;
    };
    is_float_from_int_prim(module.as_str(), func.as_str(), args).then(|| &args[0])
}

/// The (module, func, args) core of [`float_from_int_prim_call`] — same
/// single-predicate discipline as [`is_identity_int_widening`].
pub fn is_float_from_int_prim(module: &str, func: &str, args: &[IrExpr]) -> bool {
    module == "float" && func == "__from_int" && args.len() == 1 && matches!(args[0].ty, Ty::Int)
}

fn extern_wasm_target(func: &IrFunction) -> Option<(String, String)> {
    func.extern_attrs.iter().find_map(|a| {
        if a.target.as_str() == "wasm" {
            Some((
                a.module.as_str().to_string(),
                a.function.as_str().to_string(),
            ))
        } else {
            None
        }
    })
}

fn try_lower_extern_wasm(func: &IrFunction) -> Result<Option<MirFunction>, LowerError> {
    let native = crate::lower::owned_tco_slots().then(|| crate::native_foreign::selected(func)).flatten();
    let (target, module, name) = if let Some((kind, attr)) = native {
        crate::native_foreign::check_decl(func, kind)?;
        (crate::ImportTarget::Native { kind, is_effect: func.is_effect }, attr.module.to_string(), attr.function.to_string())
    } else if crate::native_test_harness::active() {
        return Ok(None);
    } else if let Some((module, name)) = extern_wasm_target(func) {
        (crate::ImportTarget::Wasm, module, name)
    } else {
        return Ok(None);
    };
    let mut ctx = LowerCtx {
        fn_name: func.name.as_str().to_string(),
        ..Default::default()
    };
    let params = ctx.bind_params(&func.params)?;
    let mut args: Vec<crate::CallArg> = Vec::new();
    let mut abi: Vec<crate::WasmAbi> = Vec::new();
    let native_lane = |t: &Ty| matches!(target, crate::ImportTarget::Native { .. }) && matches!(t, Ty::Unit | Ty::RawPtr);
    for (p, ip) in params.iter().zip(func.params.iter()) {
        let value_abi = if native_lane(&ip.ty) {
            Some(crate::WasmAbi::I64)
        } else { extern_wasm_abi(&ip.ty) };
        let a = value_abi.ok_or_else(|| {
            LowerError::Unsupported(format!(
                "@extern(wasm) param type {:?} has no flat wasm valtype (not lowered to an import)",
                ip.ty
            ))
        })?;
        abi.push(a);
        args.push(if p.repr.is_heap() {
            crate::CallArg::Handle(p.value)
        } else {
            crate::CallArg::Scalar(p.value)
        });
    }
    let (dst, result, result_abi, ret) = if matches!(func.ret_ty, Ty::Unit) {
        (None, None, None, None)
    } else {
        let rabi = native_lane(&func.ret_ty).then_some(crate::WasmAbi::I64).or_else(|| extern_wasm_abi(&func.ret_ty)).ok_or_else(|| {
            LowerError::Unsupported(format!(
                "@extern(wasm) return type {:?} has no flat wasm valtype (not lowered to an import)",
                func.ret_ty
            ))
        })?;
        let repr = repr_of(&func.ret_ty)?;
        let d = ctx.fresh_value();
        (Some(d), Some(repr), Some(rabi), Some(d))
    };
    ctx.ops.push(Op::CallImport {
        target,
        dst,
        module,
        name,
        args,
        abi,
        result,
        result_abi,
    });
    Ok(Some(MirFunction {
        name: func.name.as_str().to_string(),
        params,
        ops: ctx.ops,
        ret,
        declared_caps: crate::native_foreign::import_caps(target),
        heap_slot_masks: Default::default(),
        owned_params: Default::default(),
        call_moves: Default::default(), inout_params: Default::default(),
        aggregate_blocks: Default::default(), slot_origins: Default::default(),
    }))
}

/// Lower one function to MIR. Parameters are seeded first (the v1 borrow-by-
/// default calling convention — see [`LowerCtx::bind_params`]), then the body.
/// STRICT VALUE MODE (flight-evidence-gaps F2 — retiring the deferred-Const):
/// when set, every lowering site that would fall back to `Op::Const` (the
/// deferred ZERO whose only legitimate consumer is the caps-counting
/// classifier) REFUSES instead — a walled function can never print a silently
/// wrong value (the `prim.handle(<literal>)` → address-0 class). Set by the
/// render/output entrypoints (render_program); the classifier and the in-process
/// unit tests keep the permissive caps-counting behavior.
///
/// THREAD-LOCAL, for the same reason [`mod_p2::NEVER_ERR_LIFTED_FNS`] is:
/// lowering runs single-threaded per program, so per-thread state carries the
/// mode faithfully on the real render path. A process-global `AtomicBool` did
/// not: `cargo test` runs a crate's unit tests as many threads in ONE process,
/// so a test that enabled strict mode leaked it into every test that ran after
/// it on any thread. `lower::tests::scalar_loop_with_break_walls` asserts a
/// break/continue wall and intermittently saw a STRICT-mode wall instead —
/// order-dependent, invisible when the test ran alone, and the doc-comment above
/// claimed the opposite ("the in-process unit tests keep the permissive
/// behavior") while nothing enforced it.
pub fn set_strict_values(on: bool) {
    STRICT_VALUES.with(|s| s.set(on));
}

/// Enable strict mode for a scope and restore the previous value on drop.
///
/// Prefer this over the bare setter. Thread-locality alone is not enough: it
/// isolates the PARALLEL test runner (libtest gives each test its own thread),
/// but `--test-threads=1` runs every test on the same thread, where an
/// unrestored setter leaks exactly as the process-global did. It also matters
/// outside tests — a long-lived process that compiles more than one program
/// (the playground, the language server) would otherwise have the first strict
/// render pin the mode for everything after it.
#[must_use = "the guard restores the previous mode when dropped; binding it to `_` restores immediately"]
pub struct StrictValuesGuard(bool);

impl StrictValuesGuard {
    pub fn set(on: bool) -> Self {
        let prev = strict_values();
        set_strict_values(on);
        Self(prev)
    }
}

impl Drop for StrictValuesGuard {
    fn drop(&mut self) {
        set_strict_values(self.0);
    }
}

pub(crate) fn owned_tco_slots() -> bool {
    OWNED_TCO_SLOTS.with(|c| c.get())
}

/// Enable [`owned_tco_slots`] for a scope (restored on drop, as
/// [`StrictValuesGuard`]).
#[must_use = "the guard restores the previous mode when dropped; binding it to `_` restores immediately"]
pub struct OwnedTcoSlotsGuard(bool);

impl OwnedTcoSlotsGuard {
    pub fn set(on: bool) -> Self {
        let prev = owned_tco_slots();
        OWNED_TCO_SLOTS.with(|c| c.set(on));
        Self(prev)
    }
}

impl Drop for OwnedTcoSlotsGuard {
    fn drop(&mut self) {
        OWNED_TCO_SLOTS.with(|c| c.set(self.0));
    }
}

thread_local! {
    static OWNED_TCO_SLOTS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static STRICT_VALUES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static DESUGAR_VAR_CURSOR: std::cell::Cell<u32> = const { std::cell::Cell::new(DESUGAR_VAR_BAND) };
}

pub(crate) const DESUGAR_VAR_BAND: u32 = 0x4000_0000;

pub(crate) fn reset_desugar_var_band() {
    DESUGAR_VAR_CURSOR.with(|c| c.set(DESUGAR_VAR_BAND));
}

pub(crate) fn bang_return_probe() -> bool {
    static PROBE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *PROBE.get_or_init(|| almide_base::env::flag("ALMIDE_BANG_RETURN"))
}

pub(crate) fn desugar_var_seed() -> u32 {
    DESUGAR_VAR_CURSOR.with(|c| {
        let seed = c.get();
        debug_assert!(seed < u32::MAX / 2, "desugar var band exhausted");
        c.set(seed + 4096);
        seed
    })
}

pub(crate) fn strict_values() -> bool {
    STRICT_VALUES.with(|s| s.get())
}

pub(crate) fn strict_const_wall(what: &str) -> LowerError {
    LowerError::Unsupported(format!(
        "scalar {what} outside the value subset cannot be faithfully computed in this          brick (the permissive caps-counting path defers it to Const 0; STRICT value          mode refuses instead of risking a silently wrong value)"
    ))
}

pub fn lower_function(
    func: &IrFunction,
    globals: &HashMap<VarId, Ty>,
) -> Result<MirFunction, LowerError> {
    let mut all = lower_function_all(func, globals)?;
    Ok(all.remove(0))
}

/// Lower a function to its MIR plus any lambda-lifted auxiliary functions (index 0 is the
/// main function). The closures machinery lifts `let f = (x) => …` bodies into fresh
/// functions accumulated in `LowerCtx::lifted`; this returns them so the program assembler
/// can table + verify them. With no lifting wired the result is just `[main]`.
pub fn lower_function_all(
    func: &IrFunction,
    globals: &HashMap<VarId, Ty>,
) -> Result<Vec<MirFunction>, LowerError> {
    lower_function_all_with_types(func, globals, &RecordLayouts::new())
}

pub(crate) fn subst_var_ir(e: &almide_ir::IrExpr, from: VarId, to: VarId) -> almide_ir::IrExpr {
    fn walk(e: almide_ir::IrExpr, from: VarId, to: VarId) -> almide_ir::IrExpr {
        let mut e = e.map_children(&mut |c| walk(c, from, to));
        if let almide_ir::IrExprKind::Var { id } = &mut e.kind {
            if *id == from {
                *id = to;
            }
        }
        e
    }
    walk(e.clone(), from, to)
}

pub(crate) fn canonical_record_key<'a>(layouts: &'a RecordLayouts, name: &str) -> Option<&'a str> {
    if let Some((k, _)) = layouts.get_key_value(name) {
        return Some(k.as_str());
    }
    let key = almide_lang::stdlib_info::stdlib_owned_type_key(name);
    if key != name {
        if let Some((k, _)) = layouts.get_key_value(key) {
            return Some(k.as_str());
        }
    }
    let suffix = format!(".{name}");
    let mut found: Option<&'a str> = None;
    for k in layouts.keys() {
        if k.ends_with(&suffix) && !bare_is_stdlib_own_identity(name, k) {
            if found.is_some() {
                return None;
            }
            found = Some(k.as_str());
        }
    }
    found
}

fn bare_is_stdlib_own_identity(bare: &str, qualified: &str) -> bool {
    almide_lang::stdlib_info::stdlib_type_vs_user_shadow(bare, qualified)
}

/// Build the [`RecordLayouts`] registry from a program's type declarations — the
/// VALUE-MODEL field structure the lowering consults to materialize records and
/// resolve `r.x`. Each `type R = { … }` becomes `R → (generic params, fields)`;
/// variant / alias decls carry no flat record layout and are skipped (a record
/// VARIANT is a separate, tagged shape — out of this brick). Call once per
/// program and pass the result into [`lower_function_all_with_types`].
pub fn build_record_layouts(type_decls: &[almide_ir::IrTypeDecl]) -> RecordLayouts {
    let mut out = RecordLayouts::new();
    for decl in type_decls {
        if let almide_ir::IrTypeDeclKind::Record { fields } = &decl.kind {
            let generics = decl
                .generics
                .as_ref()
                .map(|gs| gs.iter().map(|g| g.name).collect())
                .unwrap_or_default();
            let field_tys = fields.iter().map(|f| (f.name, f.ty.clone())).collect();
            out.insert(decl.name.as_str().to_string(), (generics, field_tys));
        }
    }
    out
}

/// Build the [`VariantLayouts`] registry from a program's type declarations — the
/// VALUE-MODEL tag + per-constructor field structure the ADT bricks consult to construct,
/// `match`, and drop a custom variant. Each `type V = A(..) | B { .. } | C` becomes
/// `V → VariantLayout { tag-indexed cases, slot_count }`; record / alias decls carry no
/// variant layout and are skipped. The tag is the declaration index and tuple-constructor
/// fields are named `_0`, `_1`, … — both matching v0's `emit_wasm` registration, so the
/// backends agree on tag and field identity. Call once per program and pass the result
/// into [`lower_function_all_with_layouts`].
/// Does `e` contain ANY call node (Named/Module/Method/Computed Call, RuntimeCall,
/// TailCall)? Used to gate synthesized-expr admissions (a default-field fill) whose calls
/// the counted IR would not see (the caps `mir == ir` invariant).
pub fn expr_contains_call(e: &almide_ir::IrExpr) -> bool {
    use almide_ir::visit::{walk_expr, IrVisitor};
    struct C(bool);
    impl IrVisitor for C {
        fn visit_expr(&mut self, e: &almide_ir::IrExpr) {
            if matches!(
                e.kind,
                almide_ir::IrExprKind::Call { .. }
                    | almide_ir::IrExprKind::RuntimeCall { .. }
                    | almide_ir::IrExprKind::TailCall { .. }
            ) {
                self.0 = true;
            }
            walk_expr(self, e);
        }
    }
    let mut c = C(false);
    almide_ir::visit::IrVisitor::visit_expr(&mut c, e);
    c.0
}