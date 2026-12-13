fn scope_to_caller_package(ctx: &mut LowerCtx, target: &mut CallTarget, ir_args: &mut Vec<IrExpr>, span: Option<ast::Span>) {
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
