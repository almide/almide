use almide_lang::types::{Ty, TypeConstructorId};
use super::RenderContext;
use super::helpers::template_or;

fn render_type_named(ctx: &RenderContext, name: &almide_base::intern::Sym, args: &[Ty]) -> String {
    if name == "Set" && args.len() == 1 {
        let inner = render_type(ctx, &args[0]);
        return ctx.templates.render_with("type_set", None, &[], &[("inner", &inner)])
            .unwrap_or_else(|| format!("Set<{}>", inner));
    }
    if args.is_empty() {
        if let Some(target) = ctx.type_aliases.get(name) {
            return render_type(ctx, target);
        }
    }
    if args.is_empty() {
        if ctx.generic_types.contains(name) {
            return "_".to_string();
        }
        let bare = name.rsplit('.').next().unwrap_or(name);
        if almide_lang::time_units::TIME_MODULES.iter().any(|(_, t)| *t == bare) {
            return render_type(ctx, &Ty::Int);
        }
        if let Some(reserved) = ctx.ann.runtime_owned_types.get(bare) {
            return reserved.clone();
        }
        bare.to_string()
    } else {
        let bare = name.rsplit('.').next().unwrap_or(name);
        if ctx.ann.phantom_param_structs.contains(name.as_str())
            || ctx.ann.phantom_param_structs.contains(bare)
        {
            return bare.to_string();
        }
        let args_str = args.iter().map(|a| render_type(ctx, a)).collect::<Vec<_>>().join(", ");
        format!("{}<{}>", bare, args_str)
    }
}

fn render_type_record(ctx: &RenderContext, fields: &[(almide_base::intern::Sym, Ty)]) -> String {
    let mut names: Vec<String> = fields.iter().map(|(n, _)| n.to_string()).collect();
    names.sort();
    if let Some((shape, bound)) = ctx.ann.named_records.lookup(fields) {
        return render_declared_record_instance(ctx, &shape.label, &bound);
    }
    if let Some(n) = ctx.ann.anon_records.get(&names) {
        let mut sorted_fields: Vec<_> = fields.iter().collect();
        sorted_fields.sort_by(|a, b| a.0.cmp(&b.0));
        let args: Vec<String> = sorted_fields.iter().map(|(_, t)| render_type(ctx, t)).collect();
        if args.is_empty() {
            n.clone()
        } else {
            format!("{}<{}>", n, args.join(", "))
        }
    } else {
        names.join("_")
    }
}

fn render_declared_record_instance(ctx: &RenderContext, name: &str, bound: &[Option<Ty>]) -> String {
    if !ctx.generic_types.contains(&almide_base::intern::sym(name)) {
        return name.to_string();
    }
    if ctx.ann.phantom_param_structs.contains(name) {
        return name.to_string();
    }
    let args: Option<Vec<String>> = bound.iter()
        .map(|t| t.as_ref().filter(|t| !t.contains_unknown()).map(|t| render_type(ctx, t)))
        .collect();
    match args {
        Some(args) if !args.is_empty() => format!("{}<{}>", name, args.join(", ")),
        _ => "_".to_string(),
    }
}

fn primitive_type_name(ty: &Ty) -> Option<&'static str> {
    Some(match ty {
        Ty::Int8 => "i8",
        Ty::Int16 => "i16",
        Ty::Int32 => "i32",
        Ty::Int64 => "i64",
        Ty::UInt8 => "u8",
        Ty::UInt16 => "u16",
        Ty::UInt32 => "u32",
        Ty::UInt64 => "u64",
        Ty::Float32 => "f32",
        Ty::Float64 => "f64",
        Ty::RawPtr => "*mut u8",
        _ => return None,
    })
}

fn templated_scalar_type(ty: &Ty) -> Option<(&'static str, &'static str)> {
    Some(match ty {
        Ty::Int => ("type_int", "i64"),
        Ty::Float => ("type_float", "f64"),
        Ty::String => ("type_string", "AlmideString"),
        Ty::Bool => ("type_bool", "bool"),
        Ty::Unit | Ty::Never => ("type_unit", "()"),
        Ty::Bytes => ("type_bytes", "AlmideRcCow<AlmideList<u8>>"),
        Ty::Matrix => ("type_matrix", "AlmideRcCow<AlmideMatrix>"),
        _ => return None,
    })
}

fn render_type_applied(ctx: &RenderContext, id: &TypeConstructorId, args: &[Ty]) -> String {
    match (id, args) {
        (TypeConstructorId::Matrix, _) => template_or(ctx, "type_matrix", &[], "AlmideRcCow<AlmideMatrix>"),
        (TypeConstructorId::Option, [inner]) => {
            let inner_s = render_type(ctx, inner);
            ctx.templates.render_with("type_option", None, &[], &[("inner", inner_s.as_str())])
                .unwrap_or_else(|| format!("Option<{}>", inner_s))
        }
        (TypeConstructorId::Result, [ok, err]) => {
            let ok_s = render_type(ctx, ok);
            let err_s = match err {
                Ty::Unknown => "AlmideString".to_string(),
                Ty::TypeVar(n) if n.starts_with('?') => "AlmideString".to_string(),
                _ => render_type(ctx, err),
            };
            ctx.templates.render_with("type_result", None, &[], &[("ok", ok_s.as_str()), ("err", err_s.as_str())])
                .unwrap_or_else(|| format!("Result<{}, {}>", ok_s, err_s))
        }
        (TypeConstructorId::List, [inner]) => {
            let inner_s = render_type(ctx, inner);
            ctx.templates.render_with("type_list", None, &[], &[("inner", inner_s.as_str())])
                .unwrap_or_else(|| format!("AlmideList<{}>", inner_s))
        }
        (TypeConstructorId::Map, [k, v]) => {
            let key_s = render_type(ctx, k);
            let value_s = render_type(ctx, v);
            ctx.templates.render_with("type_map", None, &[], &[("key", key_s.as_str()), ("value", value_s.as_str())])
                .unwrap_or_else(|| format!("std::collections::HashMap<{}, {}>", key_s, value_s))
        }
        (TypeConstructorId::Set, [inner]) => {
            let inner_s = render_type(ctx, inner);
            ctx.templates.render_with("type_set", None, &[], &[("inner", inner_s.as_str())])
                .unwrap_or_else(|| format!("std::collections::HashSet<{}>", inner_s))
        }
        (TypeConstructorId::UserDefined(n), _) if args.is_empty() => n.as_str().to_string(),
        (TypeConstructorId::UserDefined(n), _) => {
            let args_str = args.iter().map(|a| render_type(ctx, a)).collect::<Vec<_>>().join(", ");
            format!("{}<{}>", n.as_str(), args_str)
        }
        _ => id.to_string(),
    }
}

pub fn render_type(ctx: &RenderContext, ty: &Ty) -> String {
    if let Some(prim) = primitive_type_name(ty) {
        return prim.to_string();
    }
    if let Some((key, fallback)) = templated_scalar_type(ty) {
        return template_or(ctx, key, &[], fallback);
    }
    match ty {
        Ty::Applied(id, args) => render_type_applied(ctx, id, args),
        Ty::Named(name, args) => render_type_named(ctx, name, args),
        Ty::Record { fields } | Ty::OpenRecord { fields } => render_type_record(ctx, fields),
        Ty::Fn { .. } => super::helpers::render_type_field_fn(ctx, ty),
        Ty::Tuple(elems) => {
            let parts = super::helpers::tuple_elems_join(
                &elems.iter().map(|t| render_type(ctx, t)).collect::<Vec<_>>(),
            );
            ctx.templates.render_with("type_tuple", None, &[], &[("elements", parts.as_str())])
                .unwrap_or_else(|| "tuple".into())
        }
        Ty::TypeVar(n) if n.starts_with('?') => template_or(ctx, "typevar_infer", &[], "_"),
        Ty::TypeVar(n) => n.to_string(),
        Ty::Unknown | Ty::Union(_) => template_or(ctx, "unknown_type", &[], "_"),
        Ty::Variant { name, .. } => ctx.ann.runtime_owned_types.get(name.as_str())
            .cloned()
            .unwrap_or_else(|| name.to_string()),
        #[allow(unreachable_patterns)]
        _ => format!("{}", ty.display()),
    }
}
