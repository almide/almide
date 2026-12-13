use std::collections::HashSet;

use almide_ir::{CallTarget, IrExpr, IrExprKind, IrFunction, IrProgram, IrStmt, IrStmtKind, VarId};
use wasm_encoder::{BlockType, MemArg};

use crate::emitter::Emitter;
use crate::*;

const SCALAR_MODULES: &[&str] = &["int", "float", "math", "bool"];

const SAVE_BYTES: u32 = 4 + HEADS_BYTES + 4;
const SAVED_LARGE: u32 = SAVED_HEADS + HEADS_BYTES;
const LARGE_HEAD: i32 = crate::runtime_large::LARGE_HEAD as i32;
const HEADS_BYTES: u32 = 4 * FREELIST_CLASSES;
const SAVED_HEADS: u32 = almide_layout::PAYLOAD + 4;

fn abs(offset: u32) -> MemArg {
    MemArg { offset: offset as u64, align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None }
}

fn class_slot(k: u32) -> i32 {
    (FREELIST_BASE + 4 * k) as i32
}

fn resolve_named(table: &FnTable, cur_module: Option<&str>, name: &str) -> Option<usize> {
    cur_module
        .and_then(|m| table.by_name.get(&format!("{m}.{name}")))
        .or_else(|| table.by_name.get(name))
        .copied()
}

pub(crate) fn region_pure_fns(
    ir: &IrProgram,
    program_fns: &[(&IrFunction, Option<String>, u32)],
    table: &FnTable,
) -> HashSet<usize> {
    let globals: HashSet<VarId> = ir.top_lets.iter().map(|t| t.var).collect();
    let mut ctors: HashSet<String> = HashSet::new();
    for decl in ir.type_decls.iter().chain(ir.modules.iter().flat_map(|m| m.type_decls.iter())) {
        if let almide_ir::IrTypeDeclKind::Variant { cases, .. } = &decl.kind {
            ctors.extend(cases.iter().map(|c| c.name.as_str().to_string()));
        }
    }
    let mut pure: HashSet<usize> = program_fns
        .iter()
        .enumerate()
        .filter(|(i, (f, _, _))| {
            !f.is_effect
                && !f.is_test
                && f.name.as_str() != "main"
                && table.infos[*i].refuse.is_none()
                && f.params.iter().all(|p| !p.is_mut)
        })
        .map(|(i, _)| i)
        .collect();
    loop {
        let before = pure.len();
        let snapshot = pure.clone();
        pure.retain(|&i| {
            let (f, qual, _) = &program_fns[i];
            let cur_module = crate::emit::fn_module(qual.as_deref(), f);
            let cx = PureCx { table, cur_module, pure: &snapshot, globals: &globals, ctors: &ctors };
            expr_pure(&f.body, &cx)
        });
        if pure.len() == before {
            if almide_base::env::flag("ALMIDE_REGION_DEBUG") {
                let mut names: Vec<&str> = pure.iter().map(|&i| program_fns[i].0.name.as_str()).collect();
                names.sort_unstable();
                eprintln!("[region] pure fns: {}", names.join(" "));
            }
            return pure;
        }
    }
}

struct PureCx<'a> {
    table: &'a FnTable,
    cur_module: Option<&'a str>,
    pure: &'a HashSet<usize>,
    globals: &'a HashSet<VarId>,
    ctors: &'a HashSet<String>,
}

fn all_pure(es: &[IrExpr], cx: &PureCx) -> bool {
    es.iter().all(|e| expr_pure(e, cx))
}

fn stmts_pure(ss: &[IrStmt], cx: &PureCx) -> bool {
    ss.iter().all(|s| match &s.kind {
        IrStmtKind::Bind { value, .. } | IrStmtKind::BindDestructure { value, .. } => {
            expr_pure(value, cx)
        }
        IrStmtKind::Assign { var, value } => !cx.globals.contains(var) && expr_pure(value, cx),
        IrStmtKind::Expr { expr } => expr_pure(expr, cx),
        IrStmtKind::Comment { .. } => true,
        _ => false,
    })
}

fn stdlib_call_by_signature(module: &str, func: &str, args: &[IrExpr], ret: &almide_types::types::Ty) -> bool {
    use almide_types::types::Ty;
    let scalar = |t: &Ty| {
        matches!(
            t,
            Ty::Int | Ty::Int8 | Ty::Int16 | Ty::Int32 | Ty::Int64 | Ty::UInt8 | Ty::UInt16 | Ty::UInt32 | Ty::UInt64
                | Ty::Float | Ty::Float32 | Ty::Float64 | Ty::Bool | Ty::Unit
        )
    };
    almide_lang::stdlib_info::is_any_stdlib(module)
        && !almide_ir::effect::stdlib_fn_is_effect(module, func)
        && !almide_lang::stdlib_info::is_ordered_stdlib_fn(module, func)
        && !almide_lang::stdlib_info::is_memory_unsafe_stdlib_fn(module, func)
        && !almide_lang::stdlib_info::is_signals_process_stdlib_fn(module, func)
        && scalar(ret)
        && args.iter().all(|a| scalar(&a.ty))
}

fn module_call_pure(target: &CallTarget, args: &[IrExpr], ret: &almide_types::types::Ty) -> bool {
    match target {
        CallTarget::Module { module, func, .. } => {
            SCALAR_MODULES.contains(&module.as_str()) || stdlib_call_by_signature(module.as_str(), func.as_str(), args, ret)
        }
        _ => false,
    }
}

fn call_pure(target: &CallTarget, args: &[IrExpr], ret: &almide_types::types::Ty, cx: &PureCx) -> bool {
    if !all_pure(args, cx) {
        return false;
    }
    match target {
        CallTarget::Named { name } => {
            let name = name.as_str();
            cx.ctors.contains(name)
                || resolve_named(cx.table, cx.cur_module, name).is_some_and(|i| cx.pure.contains(&i))
        }
        CallTarget::Module { .. } => module_call_pure(target, args, ret),
        _ => false,
    }
}

fn expr_pure(e: &IrExpr, cx: &PureCx) -> bool {
    use IrExprKind as K;
    match &e.kind {
        K::LitInt { .. } | K::LitFloat { .. } | K::LitStr { .. } | K::LitBool { .. } | K::Unit => true,
        K::OptionNone | K::Break | K::Continue => true,
        K::Var { id } => !cx.globals.contains(id),
        K::BinOp { left, right, .. } => expr_pure(left, cx) && expr_pure(right, cx),
        K::UnOp { operand, .. } => expr_pure(operand, cx),
        K::If { cond, then, else_ } => {
            expr_pure(cond, cx) && expr_pure(then, cx) && expr_pure(else_, cx)
        }
        K::Match { subject, arms } => {
            expr_pure(subject, cx)
                && arms.iter().all(|a| {
                    a.guard.as_ref().is_none_or(|g| expr_pure(g, cx)) && expr_pure(&a.body, cx)
                })
        }
        K::Block { stmts, expr } => {
            stmts_pure(stmts, cx) && expr.as_deref().is_none_or(|t| expr_pure(t, cx))
        }
        K::While { cond, body } => expr_pure(cond, cx) && stmts_pure(body, cx),
        K::ForIn { iterable, body, .. } => {
            matches!(iterable.kind, K::Range { .. }) && expr_pure(iterable, cx) && stmts_pure(body, cx)
        }
        K::Range { start, end, .. } => expr_pure(start, cx) && expr_pure(end, cx),
        K::Call { target, args, .. } => call_pure(target, args, &e.ty, cx),
        K::Tuple { elements } => all_pure(elements, cx),
        K::Record { fields, .. } => fields.iter().all(|(_, fe)| expr_pure(fe, cx)),
        K::Member { object, .. } | K::TupleIndex { object, .. } => expr_pure(object, cx),
        K::OptionSome { expr }
        | K::ResultOk { expr }
        | K::ResultErr { expr }
        | K::Unwrap { expr } => expr_pure(expr, cx),
        K::UnwrapOr { expr, fallback } => expr_pure(expr, cx) && expr_pure(fallback, cx),
        _ => false,
    }
}

fn scalar_arg(e: &IrExpr, cx: &PureCx) -> bool {
    use IrExprKind as K;
    match &e.kind {
        K::LitInt { .. } | K::LitFloat { .. } | K::LitBool { .. } | K::Unit => true,
        K::Var { id } => !cx.globals.contains(id),
        K::BinOp { left, right, .. } => scalar_arg(left, cx) && scalar_arg(right, cx),
        K::UnOp { operand, .. } => scalar_arg(operand, cx),
        K::Call { target, args, .. } => {
            args.iter().all(|a| scalar_arg(a, cx))
                && match target {
                    CallTarget::Named { name } => resolve_named(cx.table, cx.cur_module, name.as_str())
                        .is_some_and(|i| cx.pure.contains(&i)),
                    CallTarget::Module { .. } => module_call_pure(target, args, &e.ty),
                    _ => false,
                }
        }
        _ => false,
    }
}

fn scalar_slot(t: Option<SliceTy>) -> bool {
    matches!(t, None | Some(SliceTy::Unit) | Some(SliceTy::Scalar(Scalar::Int | Scalar::Float | Scalar::Bool)))
}

impl<'a> Emitter<'a> {
    pub(crate) fn region_window_opens(
        &self,
        g: usize,
        ret: Option<SliceTy>,
        args: &[IrExpr],
        params: &[SliceTy],
    ) -> bool {
        let pure = self.work.region_pure.borrow();
        if almide_base::env::flag("ALMIDE_REGION_OFF") || pure.is_empty() || !pure.contains(&g) || !scalar_slot(ret) {
            return false;
        }
        let cx = PureCx {
            table: self.table,
            cur_module: self.cur_module,
            pure: &pure,
            globals: &self.region_globals(),
            ctors: &HashSet::new(),
        };
        let mut heap_args = 0usize;
        for (a, &p) in args.iter().zip(params) {
            if scalar_slot(Some(p)) {
                if !scalar_arg(a, &cx) {
                    return false;
                }
                continue;
            }
            heap_args += 1;
            let IrExprKind::Call { target: CallTarget::Named { name }, args: fargs, .. } = &a.kind
            else {
                return false;
            };
            let Some(f) = resolve_named(self.table, self.cur_module, name.as_str()) else {
                return false;
            };
            if !pure.contains(&f) || !fargs.iter().all(|x| scalar_arg(x, &cx)) {
                return false;
            }
            let fparams = &self.table.infos[f].params;
            if !fparams.iter().all(|&p| scalar_slot(Some(p))) {
                return false;
            }
        }
        if heap_args == 1 && almide_base::env::flag("ALMIDE_REGION_DEBUG") {
            eprintln!("[region] window at call #{g}");
        }
        heap_args == 1
    }

    fn region_globals(&self) -> HashSet<VarId> {
        self.globals.keys().map(|g| g.1).collect()
    }

    pub(crate) fn scoped_entry_window(&self, g: usize, name: &str, ret: Option<SliceTy>) -> Result<(), EmitError> {
        let pure = self.work.region_pure.borrow().contains(&g);
        if pure && scalar_slot(ret) {
            if almide_base::env::flag("ALMIDE_REGION_DEBUG") {
                eprintln!("[region] declared window at call #{g} ({name})");
            }
            return Ok(());
        }
        Err(EmitError::OwnershipLowering(OwnDefect {
            headline: "a `scoped` block the checker admitted is outside the emitter's region vocabulary".to_string(),
            function: name.to_string(),
            value: if pure { format!("return slot {ret:?}") } else { "the entry's body".to_string() },
            expected: "a region-pure entry returning a scalar (the checker's admitted fragment)".to_string(),
            emitted: if pure { "a heap-typed return".to_string() } else { "a body the region-pure fixpoint dropped".to_string() },
        }))
    }

    pub(crate) fn emit_region_save(&mut self) -> Result<RegionSlot, EmitError> {
        self.work.region_used.set(true);
        let blk = self.hold_i32()?;
        let snap = match self.alloc_counter_base() {
            Some(c) => {
                let snap = self.hold_i64()?;
                let mut i = self.f.instructions();
                i.global_get(c + crate::alloc_count::COUNT)
                    .global_get(c + crate::alloc_count::FREES)
                    .i64_sub()
                    .global_get(c + crate::alloc_count::RECLAIMED)
                    .i64_sub()
                    .local_set(snap);
                Some((snap, c))
            }
            None => None,
        };
        let mut i = self.f.instructions();
        i.i32_const(SAVE_BYTES as i32).call(F_ALLOC).local_set(blk);
        i.local_get(blk).global_get(G_HEAP).i32_store(abs(almide_layout::PAYLOAD));
        i.local_get(blk).i32_const(SAVED_HEADS as i32).i32_add();
        i.i32_const(class_slot(0)).i32_const(HEADS_BYTES as i32).memory_copy(0, 0);
        i.i32_const(class_slot(0)).i32_const(0).i32_const(HEADS_BYTES as i32).memory_fill(0);
        i.local_get(blk).i32_const(LARGE_HEAD).i32_load(abs(0)).i32_store(abs(SAVED_LARGE));
        i.i32_const(LARGE_HEAD).i32_const(0).i32_store(abs(0));
        Ok((blk, snap))
    }

    pub(crate) fn forget_window_temps(&mut self, depth: usize) -> Option<u32> {
        debug_assert!(self.borrowed_temps.len() <= depth + 1, "a window parks at most its heap argument");
        let parked = std::mem::take(&mut self.region_parked);
        let reclaimed = if self.borrowed_temps.len() > depth {
            if parked.is_none() {
                self.witness_decline("region-window-elided-release");
            }
            parked
        } else {
            None
        };
        self.borrowed_temps.truncate(depth);
        reclaimed
    }

    pub(crate) fn emit_region_restore(&mut self, (blk, snap): RegionSlot, reclaimed: Option<u32>) {
        let window = crate::witness::rc::site_id();
        let from = self.f.byte_len();
        {
            let mut i = self.f.instructions();
            i.global_get(G_HEAP).global_get(G_HEAP_HIGH).i32_gt_u().if_(BlockType::Empty);
            i.global_get(G_HEAP).global_set(G_HEAP_HIGH);
            i.end();
            i.i32_const(class_slot(0));
            i.local_get(blk).i32_const(SAVED_HEADS as i32).i32_add();
            i.i32_const(HEADS_BYTES as i32).memory_copy(0, 0);
            i.i32_const(LARGE_HEAD).local_get(blk).i32_load(abs(SAVED_LARGE)).i32_store(abs(0));
            i.local_get(blk).i32_load(abs(almide_layout::PAYLOAD)).global_set(G_HEAP);
            i.local_get(blk).call(F_FREE);
            if let Some((snap, c)) = snap {
                i.global_get(c + crate::alloc_count::COUNT)
                    .global_get(c + crate::alloc_count::FREES)
                    .i64_sub()
                    .local_get(snap)
                    .i64_sub()
                    .global_set(c + crate::alloc_count::RECLAIMED);
            }
        }
        crate::witness::rc::site_window(window, from, self.f.byte_len());
        if let (Some(o), Some(w)) = (reclaimed, self.witness.as_mut()) {
            w.region_reclaimed(o, window);
        }
        if snap.is_some() {
            self.release_i64();
        }
        self.release_i32();
    }
}

pub(crate) type RegionSlot = (u32, Option<(u32, u32)>);

pub(crate) type RegionPure = std::cell::RefCell<HashSet<usize>>;
