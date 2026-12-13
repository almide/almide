fn is_self_host_result_call(subject: &IrExpr) -> bool {
    match &subject.kind {
        IrExprKind::Call { target: CallTarget::Module { module, func, .. }, .. } => {
            crate::lower::is_self_host_materialized_result_fn(module.as_str(), func.as_str())
                && crate::lower::result_family(&subject.ty) == crate::lower::ResultFamily::Scalar
        }
        _ => false,
    }
}

fn is_self_host_result_str_call(subject: &IrExpr) -> bool {
    match &subject.kind {
        IrExprKind::Call { target: CallTarget::Module { module, func, .. }, .. } => {
            crate::lower::is_self_host_materialized_result_fn(module.as_str(), func.as_str())
                && crate::lower::result_family(&subject.ty) == crate::lower::ResultFamily::HeapOk
        }
        _ => false,
    }
}
