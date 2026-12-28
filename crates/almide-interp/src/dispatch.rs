use std::rc::Rc;

use almide_base::intern::Sym;
use almide_ir::{CallTarget, IrExpr, IrExprKind};
use almide_lang::types::Ty;

use crate::env::Scope;
use crate::value::{Closure, Value, VariantPayload};
use crate::{Flow, Interpreter};

macro_rules! val {
    ($flow:expr) => {
        match $flow {
            Flow::Value(v) => v,
            other => return other,
        }
    };
}

macro_rules! val_opt {
    ($flow:expr) => {
        match $flow {
            Flow::Value(v) => v,
            other => return Some(other),
        }
    };
}

impl<'a> Interpreter<'a> {
    pub(crate) fn eval_call(
        &mut self,
        target: &CallTarget,
        args: &[IrExpr],
        scope: &Scope,
    ) -> Flow {
        match target {
            CallTarget::Named { name } => self.eval_named_call(*name, args, scope),
            CallTarget::Module { module, func, .. } => {
                self.eval_module_call(*module, *func, args, scope)
            }
            CallTarget::Method { object, method } => {
                let recv = val!(self.eval_expr(object, scope));
                let module = infer_module_for(&recv);
                let mut evaled = vec![recv];
                for a in args {
                    evaled.push(val!(self.eval_expr(a, scope)));
                }
                self.container_arg_tys = Some(std::iter::once(object.ty.clone()).chain(args.iter().map(|a| a.ty.clone())).collect());
                self.dispatch_module_resolved(module, *method, evaled)
            }
            CallTarget::Computed { callee } => {
                let f = val!(self.eval_expr(callee, scope));
                let mut evaled = Vec::with_capacity(args.len());
                for a in args {
                    evaled.push(val!(self.eval_expr(a, scope)));
                }
                match f {
                    Value::Closure(clo) => self.apply_closure(&clo, evaled),
                    other => Flow::Abort(format!(
                        "internal: call of non-closure {}",
                        other.type_name()
                    )),
                }
            }
        }
    }

    fn eval_named_call(&mut self, name: Sym, args: &[IrExpr], scope: &Scope) -> Flow {
        let n = name.as_str();

        if let Some(flow) = self.eval_builtin_call(n, args, scope) {
            return flow;
        }

        if let Some(flow) = self.eval_named_ctor_or_sibling(name, args, scope) {
            return flow;
        }

        if let Some(func) = self.resolve_named_fn(name) {
            if crate::stdlib_pool::is_pool_body(func)
                && let Some((m, f)) = crate::stdlib_pool::module_of_impl(name)
            {
                if is_hof(m.as_str(), f.as_str()) {
                    return self.eval_hof(m, f, args, scope);
                }
                if !func.params.iter().any(|p| p.is_mut) {
                    let mut evaled = Vec::with_capacity(args.len());
                    for a in args {
                        evaled.push(val!(self.eval_expr(a, scope)));
                    }
                    self.container_arg_tys = Some(args.iter().map(|a| a.ty.clone()).collect());
                    return self.eval_named_stdlib_impl(func, m, f, evaled);
                }
            }
            return self.eval_lowered_fn_call(func, args, scope);
        }

        {
            let qualified_suffix = |f: &str| {
                n.contains('.') && f.strip_suffix(n).is_some_and(|p| p.ends_with('.'))
            };
            let mut hits = self
                .module_fns
                .iter()
                .filter(|((_, f), _)| *f == name || qualified_suffix(f.as_str()))
                .map(|(_, func)| *func);
            if let (Some(func), None) = (hits.next(), hits.next()) {
                return self.eval_lowered_fn_call(func, args, scope);
            }
        }

        if let Some(module) = self.dropped_stub_module(name) {
            return self.eval_module_call(module, name, args, scope);
        }
        Flow::Unsupported(format!("named call `{}`", n))
    }

    fn eval_named_ctor_or_sibling(&mut self, name: Sym, args: &[IrExpr], scope: &Scope) -> Option<Flow> {
        if let Some((ty_name, kind)) = self.variant_ctor(name) {
            return Some(self.eval_variant_ctor_call(ty_name, name, kind, args, scope));
        }
        if args.len() == 1 && self.newtype_ctors.contains(&name) {
            return Some(self.eval_expr(&args[0], scope));
        }
        if let Some(module) = self.own_module_intrinsic(name) {
            return Some(self.eval_module_call(module, name, args, scope));
        }
        let func = self.own_module_sibling(name)?;
        Some(self.eval_lowered_fn_call(func, args, scope))
    }

    pub(crate) fn resolve_named_fn(&self, name: Sym) -> Option<&'a almide_ir::IrFunction> {
        if self.cur_pool.get()
            && let Some(f) = crate::stdlib_pool::body(name)
        {
            return Some(f);
        }
        self.fns.get(&name).copied()
    }

    pub(crate) fn own_module_intrinsic(&self, name: Sym) -> Option<Sym> {
        if let Some(module) = self.cur_bundled.get() {
            return crate::stdlib_pool::bundled_stub(module, name).then_some(module);
        }
        let module = self.program.modules.get(self.cur_space.get().checked_sub(1)? as usize)?.name;
        let def = self.module_fns.get(&(module, name))?;
        (matches!(def.body.kind, IrExprKind::Hole) && crate::stdlib_pool::declared_stub(module, name)).then_some(module)
    }

    fn dropped_stub_module(&self, name: Sym) -> Option<Sym> {
        let space = (self.cur_space.get() as usize).checked_sub(1)?;
        let owner = self.program.modules.get(space)?.name;
        let dropped = !self.module_fns.contains_key(&(owner, name));
        (dropped && crate::stdlib_pool::declared_stub(owner, name)).then_some(owner)
    }

    pub(crate) fn own_module_sibling(&self, name: Sym) -> Option<&'a almide_ir::IrFunction> {
        if let Some(module) = self.cur_bundled.get() {
            return self.bundled_fn(module, name);
        }
        let space = self.cur_space.get();
        let owner = self.program.modules.get(space.checked_sub(1)? as usize)?.name;
        self.module_fns.get(&(owner, name)).copied()
    }

    fn eval_variant_ctor_call(
        &mut self,
        ty_name: Sym,
        ctor: Sym,
        kind: CtorKind,
        args: &[IrExpr],
        scope: &Scope,
    ) -> Flow {
        let payload = match kind {
            CtorKind::Unit => VariantPayload::Unit,
            CtorKind::Tuple => {
                let mut evaled = Vec::with_capacity(args.len());
                for a in args {
                    evaled.push(val!(self.eval_expr(a, scope)));
                }
                VariantPayload::Tuple(evaled)
            }
            CtorKind::Record => {
                return Flow::Unsupported(format!("record-variant ctor call {}", ctor));
            }
        };
        Flow::val(Value::Variant { ty: Some(ty_name), ctor, payload })
    }

    fn eval_lowered_fn_call(
        &mut self,
        func: &'a almide_ir::IrFunction,
        args: &[IrExpr],
        scope: &Scope,
    ) -> Flow {
        let writebacks = match self.mut_param_lvalues(func, args) {
            Ok(wb) => wb,
            Err(flow) => return flow,
        };
        let places: Vec<usize> = writebacks.iter().map(|(i, _)| *i).collect();
        let mut slots: Vec<Option<Value>> = (0..args.len()).map(|_| None).collect();
        for (i, a) in args.iter().enumerate().filter(|(i, _)| !places.contains(i)) {
            slots[i] = Some(val!(self.eval_expr(a, scope)));
        }
        for (i, a) in args.iter().enumerate().filter(|(i, _)| places.contains(i)) {
            slots[i] = Some(val!(self.eval_expr(a, scope)));
        }
        let evaled: Vec<Value> = slots.into_iter().map(|v| v.expect("every operand evaluated")).collect();
        self.run_lowered_fn_call(func, writebacks, evaled, scope)
    }

    fn finish_lowered_fn_call(
        &mut self,
        func: &'a almide_ir::IrFunction,
        args: &[IrExpr],
        evaled: Vec<Value>,
        scope: &Scope,
    ) -> Flow {
        match self.mut_param_lvalues(func, args) {
            Ok(writebacks) => self.run_lowered_fn_call(func, writebacks, evaled, scope),
            Err(flow) => flow,
        }
    }

    fn run_lowered_fn_call(
        &mut self,
        func: &'a almide_ir::IrFunction,
        writebacks: Vec<(usize, MutLvalue)>,
        evaled: Vec<Value>,
        scope: &Scope,
    ) -> Flow {
        let root = self.root_scope();
        let is_pool = crate::stdlib_pool::is_pool_body(func);
        let (flow, frame) = self.call_function_keeping_frame(func, evaled, &root);
        if !matches!(flow, Flow::Value(_)) {
            return flow;
        }
        for (idx, lv) in writebacks {
            let Some(final_v) = frame.get(func.params[idx].var) else { continue };
            if let Err(e) = self.write_mut_lvalue(lv, final_v, scope) {
                return e;
            }
        }
        if is_pool {
            self.sync_at_pool_boundary(func, flow)
        } else {
            flow
        }
    }

    fn mut_param_lvalues(
        &self,
        func: &almide_ir::IrFunction,
        args: &[IrExpr],
    ) -> Result<Vec<(usize, MutLvalue)>, Flow> {
        let mut out = Vec::new();
        for (i, (param, arg)) in func.params.iter().zip(args.iter()).enumerate() {
            if !param.is_mut {
                continue;
            }
            let unsupported = || {
                Flow::Unsupported(format!(
                    "mut-parameter argument through an index lvalue \
                     (`{}` param {i}) — not yet copied out (#1022)",
                    func.name.as_str()
                ))
            };
            match &arg.kind {
                almide_ir::IrExprKind::Var { .. }
                | almide_ir::IrExprKind::Member { .. }
                | almide_ir::IrExprKind::TupleIndex { .. } => match mut_lvalue_path(arg) {
                    Some(lv) => out.push((i, lv)),
                    None => return Err(unsupported()),
                },
                almide_ir::IrExprKind::IndexAccess { .. } | almide_ir::IrExprKind::MapAccess { .. } => {
                    return Err(unsupported())
                }
                _ => {}
            }
        }
        Ok(out)
    }

    fn write_mut_lvalue(&mut self, lv: MutLvalue, v: Value, scope: &Scope) -> Result<(), Flow> {
        let MutLvalue(id, path) = lv;
        let new = if path.is_empty() {
            v
        } else {
            let cur = scope.get(id).ok_or_else(|| {
                Flow::Abort("internal: mut-param copy-out to an unbound record".into())
            })?;
            replace_at_path(cur, &path, v)?
        };
        if scope.assign(id, new) {
            Ok(())
        } else {
            Err(Flow::Abort("internal: mut-param copy-out to an unbound var".into()))
        }
    }

    pub(crate) fn eval_builtin_call(&mut self, n: &str, args: &[IrExpr], scope: &Scope) -> Option<Flow> {
        match n {
            "println" | "print" | "eprintln" | "eprint" => self.eval_builtin_print(n, args, scope),
            _ => self.eval_builtin_assert(n, args, scope),
        }
    }

    fn eval_builtin_print(&mut self, n: &str, args: &[IrExpr], scope: &Scope) -> Option<Flow> {
        match n {
            "println" | "print" => {
                let mut evaled = Vec::with_capacity(args.len());
                for a in args {
                    evaled.push(val_opt!(self.eval_expr(a, scope)));
                }
                let line = match evaled.first() {
                    Some(v) => v.display_bare(),
                    None => String::new(),
                };
                self.stdout.push_str(&line);
                if n == "println" {
                    self.stdout.push('\n');
                }
                Some(Flow::val(Value::Unit))
            }
            "eprintln" | "eprint" => {
                let mut evaled = Vec::with_capacity(args.len());
                for a in args {
                    evaled.push(val_opt!(self.eval_expr(a, scope)));
                }
                let line = evaled.first().map(|v| v.display_bare()).unwrap_or_default();
                self.stderr.push_str(&line);
                if n == "eprintln" {
                    self.stderr.push('\n');
                }
                Some(Flow::val(Value::Unit))
            }
            _ => None,
        }
    }

    fn eval_builtin_assert(&mut self, n: &str, args: &[IrExpr], scope: &Scope) -> Option<Flow> {
        match n {
            "assert" => {
                let v = val_opt!(self.eval_expr(&args[0], scope));
                Some(match v {
                    Value::Bool(true) => Flow::val(Value::Unit),
                    Value::Bool(false) => Flow::Abort("assertion failed".into()),
                    other => Flow::Abort(format!(
                        "internal: assert on {}",
                        other.type_name()
                    )),
                })
            }
            "assert_eq" | "assert_ne" => {
                let a = val_opt!(self.eval_expr(&args[0], scope));
                let b = val_opt!(self.eval_expr(&args[1], scope));
                let eq = a == b;
                let ok = if n == "assert_eq" { eq } else { !eq };
                Some(if ok {
                    Flow::val(Value::Unit)
                } else {
                    Flow::Abort(format!(
                        "assertion failed: {} {} {}",
                        a.almide_repr(),
                        if n == "assert_eq" { "==" } else { "!=" },
                        b.almide_repr()
                    ))
                })
            }
            "panic" => {
                let msg = match args.first() {
                    Some(a) => val_opt!(self.eval_expr(a, scope)).display_bare(),
                    None => "explicit panic".to_string(),
                };
                self.panicked.set(true);
                Some(Flow::Abort(msg))
            }
            _ => None,
        }
    }

    pub(crate) fn fn_ref_value(&mut self, name: Sym, hop: bool) -> Flow {
        if let Some(func) = self.fns.get(&name).copied() {
            let params = func.params.iter().map(|p| p.var).collect();
            let clo = Closure {
                params,
                body: Rc::new(func.body.clone()),
                captured: self.space_scope(self.fn_space_of(func)).clone(),
                ret_ty: Some(func.ret_ty.clone()),
                hop,
                in_user: self.is_user_fn(func),
            };
            return Flow::val(Value::Closure(Rc::new(clo)));
        }
        Flow::Unsupported(format!("fn-ref `{}`", name))
    }

    pub(crate) fn root_scope(&self) -> Scope {
        self.globals.clone()
    }
}

include!("dispatch_module.rs");
include!("dispatch_sync.rs");
include!("dispatch_heap.rs");
include!("dispatch_body.rs");
include!("dispatch_vfs.rs");

fn mut_lvalue_path(arg: &IrExpr) -> Option<MutLvalue> {
    let mut steps = Vec::new();
    let mut cur = arg;
    loop {
        match &cur.kind {
            almide_ir::IrExprKind::Var { id } => {
                steps.reverse();
                return Some(MutLvalue(*id, steps));
            }
            almide_ir::IrExprKind::Member { object, field } => {
                steps.push(LvalueStep::Field(*field));
                cur = object;
            }
            almide_ir::IrExprKind::TupleIndex { object, index } => {
                steps.push(LvalueStep::Slot(*index));
                cur = object;
            }
            _ => return None,
        }
    }
}

fn replace_at_path(cur: Value, path: &[LvalueStep], v: Value) -> Result<Value, Flow> {
    let Some((step, rest)) = path.split_first() else { return Ok(v) };
    match (cur, *step) {
        (Value::Record { name, fields }, LvalueStep::Field(field)) => {
            let mut new = (*fields).clone();
            match new.iter_mut().find(|(k, _)| *k == field) {
                Some(slot) => {
                    let inner = std::mem::replace(&mut slot.1, Value::Unit);
                    slot.1 = replace_at_path(inner, rest, v)?;
                }
                None if rest.is_empty() => new.push((field, v)),
                None => return Err(Flow::Abort("internal: mut-param copy-out through a missing field".into())),
            }
            Ok(Value::Record { name, fields: std::rc::Rc::new(new) })
        }
        (Value::Tuple(items), LvalueStep::Slot(k)) if k < items.len() => {
            let mut new = (*items).clone();
            let inner = std::mem::replace(&mut new[k], Value::Unit);
            new[k] = replace_at_path(inner, rest, v)?;
            Ok(Value::Tuple(std::rc::Rc::new(new)))
        }
        _ => Err(Flow::Abort("internal: mut-param copy-out on a non-record, non-tuple step".into())),
    }
}

#[derive(Clone)]
pub(crate) struct MutLvalue(almide_ir::VarId, Vec<LvalueStep>);

#[derive(Clone, Copy)]
pub(crate) enum LvalueStep {
    Field(Sym),
    Slot(usize),
}

#[derive(Clone, Copy)]
pub(crate) enum CtorKind {
    Unit,
    Tuple,
    Record,
}

impl<'a> Interpreter<'a> {
    pub(crate) fn variant_ctor(&self, name: Sym) -> Option<(Sym, CtorKind)> {
        self.variant_ctors.get(&name).copied()
    }
}

fn infer_module_for(v: &Value) -> Sym {
    let m = match v {
        Value::Str(_) => "string",
        Value::Int(_) => "int",
        Value::Float(_) => "float",
        Value::List(_) | Value::Range { .. } => "list",
        Value::Map(_) => "map",
        Value::Set(_) => "set",
        Value::Option(_) => "option",
        Value::Result(_) => "result",
        _ => "value",
    };
    almide_base::intern::sym(m)
}

pub(crate) fn is_hof(module: &str, func: &str) -> bool {
    almide_lang::fallible_hofs::is_fallible_carrier(module, func) || matches!(
        (module, func),
        ("list", "map")
            | ("list", "filter")
            | ("list", "find")
            | ("list", "any")
            | ("list", "all")
            | ("list", "count")
            | ("list", "flat_map")
            | ("list", "filter_map")
            | ("list", "fold")
            | ("list", "reduce")
            | ("list", "sort_by")
            | ("list", "take_while")
            | ("list", "drop_while")
            | ("list", "partition")
            | ("list", "group_by")
            | ("list", "find_index")
            | ("list", "find_map")
            | ("list", "update")
            | ("list", "scan")
            | ("list", "zip_with")
            | ("list", "unique_by")
            | ("list", "each")
            | ("list", "__fallible_map")
            | ("list", "__fallible_filter")
            | ("list", "__fallible_filter_map")
            | ("list", "__fallible_flat_map")
            | ("list", "__fallible_find")
            | ("list", "__fallible_find_map")
            | ("list", "__fallible_fold")
            | ("list", "__fallible_each")
            | ("fs", "__fallible_fold_lines")
            | ("fs", "for_each_line")
            | ("fs", "__fallible_for_each_line")
            | ("map", "map")
            | ("map", "filter")
            | ("map", "fold")
            | ("map", "any")
            | ("map", "all")
            | ("map", "count")
            | ("map", "find")
            | ("map", "update")
            | ("map", "upsert")
            | ("set", "filter")
            | ("set", "map")
            | ("set", "fold")
            | ("set", "any")
            | ("set", "all")
            | ("option", "map")
            | ("option", "flat_map")
            | ("option", "unwrap_or_else")
            | ("option", "filter")
            | ("option", "or_else")
            | ("result", "map")
            | ("result", "map_err")
            | ("result", "flat_map")
            | ("result", "unwrap_or_else")
            | ("result", "or_else")
            | ("result", "filter")
            | ("bytes", "map")
    )
}
