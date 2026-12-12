//! InstanceFactoryPass: ADR-0020 §5.5's app factory, spelled in the IR.
//!
//! Target: Rust only. Runs on the final IR, after `ThreadShareMarks`.
//!
//! A native server runs its handler for the requests in flight at once, each
//! worker thread with an app instance of its own (C-474): an app is an `Rc`
//! and crosses no thread, so a worker EVALUATES THE SERVED EXPRESSION AGAIN.
//! That expression is instance-closed (E095): it reads top-level items only,
//! so a closure that evaluates it captures nothing and is `Send`. This pass
//! writes that closure where the expression stands and hands it to the
//! runtime through the hooks the stdlib declares on the serving parameter,
//! `@instance_factory(<param>, "<stem>")`:
//!
//! - **the expression at a serve call** (`http.serve(p, app!)`) becomes
//!   `<stem>_here(<app>, || Ok(<app again>))`: the factory of that call;
//! - **the expression handed to another fn** (`serve_on(8080, app!)`, whose
//!   parameter reaches a serve call, E095's wrapper rule) becomes
//!   `<stem>_offered(<app>, || Ok(<app again>))`: the factory waits under the
//!   app itself, an `Rc` the callee passes on unchanged;
//! - **a serve call whose app is a variable** (the wrapper's own parameter)
//!   becomes `<stem>_selected(&<app>)`: the factory offered with that very
//!   app, found by `Rc::ptr_eq`, is that call's.
//!
//! The call around any of them becomes `{ let _scope = <stem>_factory_mark();
//! <call> }`, so what its arguments registered is forgotten when it returns.
//!
//! Nothing here decides WHICH parameters reach a serve call — the frontend's
//! slot inference does, and a program that passes it hands every serve call
//! either a closed expression or a parameter that came from one. An offer is
//! made for every closed argument whose type is a serving parameter's type
//! and is taken only by a serve call handed that same `Rc`, so an offer for
//! an argument that is never served costs one allocation and decides nothing;
//! a serve call that finds no factory runs its one app, one request at a
//! time. A program with no serve call is left as it is.
//!
//! After `ThreadShareMarks` and every pass that reads or respells a variable
//! occurrence: `<app again>` is a second copy of an expression those passes
//! settled once, and it must stay the same spelling. It adds no read of a
//! local (the expression has none), so the ownership spelling is untouched.

use std::collections::HashSet;
use almide_base::intern::{sym, Sym};
use almide_ir::*;
use almide_ir::visit::{walk_expr, IrVisitor};
use almide_ir::visit_mut::{walk_expr_mut, IrMutVisitor};
use almide_lang::types::Ty;
use super::pass::{NanoPass, PassResult, Target};

#[derive(Debug)]
pub(crate) struct InstanceFactoryPass;

impl NanoPass for InstanceFactoryPass {
    fn name(&self) -> &str { "InstanceFactory" }
    fn targets(&self) -> Option<Vec<Target>> { Some(vec![Target::Rust]) }
    /// The passes that settle a variable occurrence's spelling and the runtime
    /// call's form, and the one that wraps a thread-crossing node (a wrapped
    /// node is found inside its block, never re-wrapped).
    fn depends_on(&self) -> Vec<&'static str> {
        vec![
            "NormalizeRuntimeCalls", "SharedCellBorrow", "VarStorage", "RangeCountingVars", "TopLetStorage",
            "BorrowLowering", "SliceBinders", "StrMapKey", "ThreadShareMarks",
        ]
    }

    /// The passes keyed on a node of the final IR (a loop head's address, a
    /// match arm, a boxed read): each must see both copies of a served
    /// expression, so each runs after they exist.
    fn run_before(&self) -> Vec<&'static str> {
        vec!["BoxTakeLowering", "StrViewRebind", "LoopAppenders"]
    }

    fn run(&self, mut program: IrProgram, _target: Target) -> PassResult {
        let slots = declared_slots();
        let mut found = Served { slots, apps: Vec::new() };
        for body in bodies(&program) {
            found.visit_expr(body);
        }
        // No serve call: nothing in the program is a served expression.
        if found.apps.is_empty() {
            return PassResult { program, changed: false };
        }
        let top_lets: HashSet<VarId> = program.top_lets.iter().map(|t| t.var)
            .chain(program.modules.iter().flat_map(|m| m.top_lets.iter().map(|t| t.var)))
            .collect();
        let fns: HashSet<Sym> = program.functions.iter().map(|f| f.name)
            .chain(program.modules.iter().flat_map(|m| m.functions.iter().map(|f| f.name)))
            .collect();
        let mut v = Writer { slots, apps: &found.apps, top_lets: &top_lets, fns: &fns, changed: false };
        let mut all: Vec<&mut IrExpr> = Vec::new();
        all.extend(program.functions.iter_mut().map(|f| &mut f.body));
        all.extend(program.top_lets.iter_mut().map(|t| &mut t.value));
        for module in &mut program.modules {
            all.extend(module.functions.iter_mut().map(|f| &mut f.body));
            all.extend(module.top_lets.iter_mut().map(|t| &mut t.value));
        }
        for body in all {
            v.visit_expr_mut(body);
        }
        let changed = v.changed;
        PassResult { program, changed }
    }
}

fn bodies(program: &IrProgram) -> impl Iterator<Item = &IrExpr> {
    program.functions.iter().map(|f| &f.body)
        .chain(program.top_lets.iter().map(|t| &t.value))
        .chain(program.modules.iter().flat_map(|m| m.functions.iter().map(|f| &f.body).chain(m.top_lets.iter().map(|t| &t.value))))
}

/// One `@instance_factory(<param>, "<stem>")` of the bundled stdlib.
#[derive(Debug)]
struct Slot {
    module: String,
    func: String,
    /// The runtime symbol its `@intrinsic` names: the `RuntimeCall` spelling.
    symbol: String,
    /// The serving parameter's position.
    param: usize,
    /// The stem of the runtime's hooks.
    stem: String,
}

/// Every declared slot, read from the bundled stdlib's own declarations.
fn declared_slots() -> &'static [Slot] {
    static SLOTS: std::sync::OnceLock<Vec<Slot>> = std::sync::OnceLock::new();
    SLOTS.get_or_init(|| {
        use almide_lang::ast::{AttrValue, Decl};
        let mut out = Vec::new();
        for &module in almide_lang::stdlib_info::BUNDLED_MODULES {
            let Some(src) = almide_lang::stdlib_info::bundled_source(module) else { continue };
            let Some(program) = almide_lang::parse_cached(src) else { continue };
            for d in &program.decls {
                let Decl::Fn { name, params, attrs, .. } = d else { continue };
                let Some(attr) = attrs.iter().find(|a| a.name.as_str() == "instance_factory") else { continue };
                let param = attr.args.iter().find_map(|a| match &a.value {
                    AttrValue::Ident { name } => params.iter().position(|p| p.name == *name),
                    _ => None,
                });
                let stem = attr.args.iter().find_map(|a| match &a.value {
                    AttrValue::String { value } => Some(value.clone()),
                    _ => None,
                });
                let symbol = attrs.iter().find(|a| a.name.as_str() == "intrinsic").and_then(|a| match a.args.first().map(|x| &x.value) {
                    Some(AttrValue::String { value }) => Some(value.clone()),
                    _ => None,
                });
                // A slot that names no parameter, no hooks or no runtime fn is
                // a stdlib bug: the gate test below fails on it.
                let (Some(param), Some(stem), Some(symbol)) = (param, stem, symbol) else { continue };
                out.push(Slot { module: module.to_string(), func: name.to_string(), symbol, param, stem });
            }
        }
        out
    })
}

/// The slot `e` calls, when `e` is a serve call: both spellings a runtime
/// call reaches the walker in (`RuntimeCall`, `Call { Module }`).
fn serve_slot<'s>(e: &IrExpr, slots: &'s [Slot]) -> Option<&'s Slot> {
    match &e.kind {
        IrExprKind::RuntimeCall { symbol, .. } => slots.iter().find(|s| s.symbol == symbol.as_str()),
        IrExprKind::Call { target: CallTarget::Module { module, func, .. }, .. } => {
            slots.iter().find(|s| s.module == module.as_str() && s.func == func.as_str())
        }
        _ => None,
    }
}

fn call_args(e: &IrExpr) -> Option<&[IrExpr]> {
    match &e.kind {
        IrExprKind::RuntimeCall { args, .. } | IrExprKind::Call { args, .. } => Some(args),
        _ => None,
    }
}

fn call_args_mut(e: &mut IrExpr) -> Option<&mut Vec<IrExpr>> {
    match &mut e.kind {
        IrExprKind::RuntimeCall { args, .. } | IrExprKind::Call { args, .. } => Some(args),
        _ => None,
    }
}

/// The serve calls of a program: each serving argument's type, with the
/// hooks of the slot it stands in.
struct Served<'s> {
    slots: &'s [Slot],
    apps: Vec<(Ty, &'s str)>,
}

impl IrVisitor for Served<'_> {
    fn visit_expr(&mut self, e: &IrExpr) {
        if let Some(slot) = serve_slot(e, self.slots)
            && let Some(app) = call_args(e).and_then(|args| args.get(slot.param))
            && !self.apps.iter().any(|(ty, stem)| *ty == app.ty && *stem == slot.stem)
        {
            self.apps.push((app.ty.clone(), &slot.stem));
        }
        walk_expr(self, e);
    }
}

struct Writer<'a> {
    slots: &'a [Slot],
    apps: &'a [(Ty, &'a str)],
    top_lets: &'a HashSet<VarId>,
    fns: &'a HashSet<Sym>,
    changed: bool,
}

impl Writer<'_> {
    /// Instance-closed, as the IR spells it: every variable `e` reads from
    /// outside itself is a top-level `let`.
    fn closed(&self, e: &IrExpr) -> bool {
        almide_ir::free_vars::free_vars(e, &HashSet::new()).iter().all(|id| self.top_lets.contains(id))
    }

    /// A call of a fn that may serve its parameter: the program's own fns and
    /// a computed callee (a local lambda). A bundled module's fn serves only
    /// through a declared slot, which `serve_slot` answers first.
    fn may_forward(&self, e: &IrExpr) -> bool {
        match &e.kind {
            IrExprKind::Call { target: CallTarget::Named { name }, .. } => self.fns.contains(name),
            IrExprKind::Call { target: CallTarget::Module { module, .. }, .. } => {
                !almide_lang::stdlib_info::BUNDLED_MODULES.contains(&module.as_str())
            }
            IrExprKind::Call { target: CallTarget::Computed { .. }, .. } => true,
            _ => false,
        }
    }
}

/// A variable occurrence, as a by-value argument spells it.
fn is_variable(e: &IrExpr) -> bool {
    match &e.kind {
        IrExprKind::Var { .. } => true,
        IrExprKind::Clone { expr } | IrExprKind::Deref { expr } | IrExprKind::Borrow { expr, .. } => is_variable(expr),
        _ => false,
    }
}

/// `<stem>_<hook>(<app>, || Ok(<app again>))`.
fn with_factory(app: IrExpr, stem: &str, hook: &str) -> IrExpr {
    let ty = app.ty.clone();
    let again = app.clone();
    let template = format!("{stem}_{hook}({{__almide_app}}, || Ok({{__almide_app_again}}))");
    let args = vec![(sym("__almide_app"), app), (sym("__almide_app_again"), again)];
    IrExpr { kind: IrExprKind::InlineRust { template, args }, ty, ..Default::default() }
}

/// `<stem>_selected(&<app>)`.
fn selected(app: IrExpr, stem: &str) -> IrExpr {
    let ty = app.ty.clone();
    let template = format!("{stem}_selected(&{{__almide_app}})");
    IrExpr { kind: IrExprKind::InlineRust { template, args: vec![(sym("__almide_app"), app)] }, ty, ..Default::default() }
}

/// `{ let _scope = <stem>_factory_mark(); <call> }`, in parentheses when the
/// call answers a Result: a `?` after a statement that begins with `{` is not
/// read as that block's.
fn scoped(call: IrExpr, stem: &str) -> IrExpr {
    let ty = call.ty.clone();
    let span = call.span;
    let block = format!("{{ let __almide_app_scope = {stem}_factory_mark(); {{__almide_serving}} }}");
    let template = if ty.is_result() { format!("({block})") } else { block };
    IrExpr { kind: IrExprKind::InlineRust { template, args: vec![(sym("__almide_serving"), call)] }, ty, span, ..Default::default() }
}

impl IrMutVisitor for Writer<'_> {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        walk_expr_mut(self, e);
        let stem: Option<String> = if let Some(slot) = serve_slot(e, self.slots) {
            let (param, stem) = (slot.param, slot.stem.clone());
            let Some(args) = call_args_mut(e) else { return };
            let Some(app) = args.get_mut(param) else { return };
            if self.closed(app) {
                *app = with_factory(std::mem::take(app), &stem, "here");
                Some(stem)
            } else if is_variable(app) {
                *app = selected(std::mem::take(app), &stem);
                Some(stem)
            } else {
                None
            }
        } else if self.may_forward(e) {
            let mut stem = None;
            let offers: Vec<(usize, String)> = call_args(e).unwrap_or(&[]).iter().enumerate()
                .filter_map(|(i, a)| {
                    let (_, s) = self.apps.iter().find(|(ty, _)| *ty == a.ty)?;
                    self.closed(a).then(|| (i, s.to_string()))
                })
                .collect();
            if let Some(args) = call_args_mut(e) {
                for (i, s) in offers {
                    args[i] = with_factory(std::mem::take(&mut args[i]), &s, "offered");
                    stem = Some(s);
                }
            }
            stem
        } else {
            None
        };
        let Some(stem) = stem else { return };
        *e = scoped(std::mem::take(e), &stem);
        self.changed = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A slot the pass cannot read is a server that silently runs one request
    /// at a time: every `@instance_factory` names a parameter, the hooks'
    /// stem and (through `@intrinsic`) the runtime fn, and the runtime defines
    /// each hook the pass spells.
    #[test]
    fn every_instance_factory_declaration_names_a_parameter_its_hooks_and_a_runtime_fn() {
        use almide_lang::ast::Decl;
        let mut declared = 0;
        for &module in almide_lang::stdlib_info::BUNDLED_MODULES {
            let Some(src) = almide_lang::stdlib_info::bundled_source(module) else { continue };
            let Some(program) = almide_lang::parse_cached(src) else { continue };
            for d in &program.decls {
                let Decl::Fn { name, attrs, .. } = d else { continue };
                if !attrs.iter().any(|a| a.name.as_str() == "instance_factory") { continue }
                declared += 1;
                assert!(
                    declared_slots().iter().any(|s| s.module == module && s.func == name.as_str()),
                    "{module}.{name}: @instance_factory must name a parameter and a hook stem, beside an @intrinsic"
                );
            }
        }
        assert_eq!(declared, declared_slots().len());
        assert!(declared >= 2, "http.serve and http.__serve_with declare the slot");
        for slot in declared_slots() {
            let runtime = crate::generated::rust_runtime::RUST_RUNTIME_MODULES.iter().find(|(name, _)| *name == slot.module).map(|(_, src)| *src).unwrap_or_default();
            for hook in ["here", "offered", "selected", "factory_mark", "factory_scope"] {
                let name = format!("fn {}_{hook}(", slot.stem);
                assert!(runtime.contains(&name), "{}.{}: the runtime defines no `{name}`", slot.module, slot.func);
            }
        }
    }
}
