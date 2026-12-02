// `@caller_package("<sibling>")` (ADR-0040 D2): a call of a stdlib fn so
// declared becomes a call of `<sibling>`, a `local` fn of the same module,
// with the CALLING package's name as a new first argument. `kv.store("n")`
// is the case: the store's id carries the package whose source holds the
// call, so no package reaches another's store by naming it. Only this
// rewrite writes a call of the sibling (it is `local`, E420 for any source),
// and the checker refuses a `@caller_package` fn that is named as a value or
// piped into (E123), so every use of one passes here. The declaration is
// read from the environment's entry for the fn the call resolved to
// (`TypeEnv::caller_package_fns`), never from a module's name. `include!`d
// by calls.rs (the 800-line file budget); it shares that module's scope.

/// Rewrite `m.f(args…)` to `m.<sibling>(<calling package>, args…)` when
/// `m.f` is declared `@caller_package("<sibling>")`. The package is
/// visibility's (`TypeEnv::package_of`): the empty text for the program's own
/// modules.
fn scope_to_caller_package(ctx: &mut LowerCtx, target: &mut CallTarget, ir_args: &mut Vec<IrExpr>, span: Option<ast::Span>) {
    // Nearly every program loads no such fn: decide that before building a key.
    if ctx.env.caller_package_fns.is_empty() {
        return;
    }
    let CallTarget::Module { module, func, def_id } = target else { return };
    let Some(sibling) = ctx.env.caller_package_fns.get(&sym(&format!("{module}.{func}"))).copied() else { return };
    let owner = ctx.env.package_of(ctx.current_module.as_ref().map(|m| m.as_str()));
    ir_args.insert(0, ctx.mk(IrExprKind::LitStr { value: owner }, Ty::String, span));
    *def_id = ctx.def_map.get(&sym(&format!("{module}.{sibling}"))).copied();
    *func = sibling;
}
