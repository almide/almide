use std::collections::{HashMap, HashSet};
use almide_ir::*;
use almide_ir::record_shape::RecordShapeIndex;
use almide_lang::types::Ty;
use super::RenderContext;
use super::types::render_type;
use super::helpers::{template_or, render_type_field_fn};

fn render_type_decl_generics(ctx: &RenderContext, td: &IrTypeDecl) -> String {
    if ctx.ann.phantom_param_structs.contains(td.name.as_str()) {
        return String::new();
    }
    let Some(generics) = &td.generics else { return String::new() };
    if generics.is_empty() {
        return String::new();
    }
    let bound = if ctx.ann.static_generics { ": 'static" } else { "" };
    let params = generics.iter().map(|g| format!("{}{bound}", g.name)).collect::<Vec<_>>().join(", ");
    format!("<{}>", params)
}

pub(super) fn render_generic_bound(ctx: &RenderContext, template: &str, name: &str) -> Option<String> {
    let bound = ctx.templates.render_with(template, None, &[], &[("name", name)])?;
    Some(if ctx.ann.static_generics { format!("{bound} + 'static") } else { bound })
}

pub(super) fn keyed_by_a_parameter(program: &IrProgram) -> bool {
    use almide_lang::types::TypeConstructorId::{Map, Set};
    fn keyed(ty: &Ty, param: &str) -> bool {
        matches!(ty, Ty::Applied(Map | Set, args) if args.first().is_some_and(|key| ty_mentions_param(key, param)))
            || ty.children().iter().any(|child| keyed(child, param))
    }
    program.type_decls.iter().chain(program.modules.iter().flat_map(|m| m.type_decls.iter())).any(|td| {
        let held: Vec<&Ty> = match &td.kind {
            IrTypeDeclKind::Record { fields } => fields.iter().map(|f| &f.ty).collect(),
            IrTypeDeclKind::Variant { cases, .. } => cases.iter().flat_map(|c| match &c.kind {
                IrVariantKind::Unit => Vec::new(),
                IrVariantKind::Tuple { fields } => fields.iter().collect(),
                IrVariantKind::Record { fields } => fields.iter().map(|f| &f.ty).collect(),
            }).collect(),
            IrTypeDeclKind::Alias { target } => vec![target],
        };
        td.generics.iter().flatten().any(|g| held.iter().any(|ty| keyed(ty, g.name.as_str())))
    })
}

fn render_type_decl_alias(ctx: &RenderContext, td: &IrTypeDecl, target: &Ty) -> Option<String> {
    if matches!(target, Ty::Fn { .. }) {
        return None;
    }
    if matches!(td.visibility, IrVisibility::Mod | IrVisibility::Private) {
        let type_s = render_type(ctx, target);
        let derives_conv = |c: &str| td.deriving.as_ref().is_some_and(|d| d.iter().any(|s| s.as_str() == c));
        let derives = match (derives_conv("Eq"), derives_conv("Ord")) {
            (true, true) => "Clone, Debug, PartialEq, Eq, PartialOrd, Ord",
            (true, false) => "Clone, Debug, PartialEq",
            (false, _) => "Clone",
        };
        let decl = format!(
            "#[derive({derives})]\npub struct {}({});",
            td.name, type_s
        );
        if !ty_has_fn_with(target, &ctx.ann.fn_blocked_types) && !ty_has_raw_ptr(target) {
            return Some(format!(
                "{decl}\nimpl AlmideRepr for {} {{ fn almide_repr(&self) -> String {{ self.0.almide_repr() }} }}",
                td.name
            ));
        }
        return Some(decl);
    }
    if ctx.type_aliases.contains_key(&td.name) {
        return None;
    }
    let type_s = render_type(ctx, target);
    Some(ctx.templates.render_with("type_alias", None, &[], &[("name", td.name.as_str()), ("type", type_s.as_str())])
        .unwrap_or_else(|| format!("type {} = {};", td.name, render_type(ctx, target))))
}

pub fn render_type_decl(ctx: &RenderContext, td: &IrTypeDecl) -> String {
    let decl_attrs: Vec<&str> = if ctx.repr_c { vec!["repr_c"] } else { vec![] };
    let generics_str = render_type_decl_generics(ctx, td);

    let decl = match &td.kind {
        IrTypeDeclKind::Record { .. } => render_type_decl_record(ctx, td, &generics_str, &decl_attrs),
        IrTypeDeclKind::Variant { .. } => render_type_decl_variant(ctx, td, &generics_str, &decl_attrs),
        IrTypeDeclKind::Alias { target } => match render_type_decl_alias(ctx, td, target) {
            Some(s) => s,
            None => return String::new(),
        },
    };

    if let Some(impl_s) = render_repr_impl(ctx, td) {
        format!("{decl}\n{impl_s}")
    } else {
        decl
    }
}

fn render_type_decl_record(ctx: &RenderContext, td: &IrTypeDecl, generics_str: &str, decl_attrs: &[&str]) -> String {
    let IrTypeDeclKind::Record { fields } = &td.kind else { unreachable!() };
    let has_fn_fields = fields.iter().any(|f| ty_has_fn_with(&f.ty, &ctx.ann.fn_blocked_types));
    let has_non_eq_fields = fields.iter().any(|f| ty_blocks_eq_with(&f.ty, &ctx.ann.eq_blocked_types));
    let fields_str = fields.iter()
        .map(|f| {
            let type_s = render_type_field_fn(ctx, &f.ty);
            let type_s = if ctx.ann.boxed_record_fields.contains(&(td.name.to_string(), f.name.to_string())) {
                format!("AlmideBox<{}>", type_s)
            } else {
                type_s
            };
            let fname = ctx.field_ident(f.name.as_str());
            ctx.templates.render_with("struct_field", None, &[], &[("name", fname.as_str()), ("type", type_s.as_str())])
                .unwrap_or_else(|| format!("    pub {}: {},", fname, type_s))
        })
        .collect::<Vec<_>>()
        .join("\n");
    let full_name = format!("{}{}", td.name, generics_str);
    let has_hash = td.deriving.as_ref().map_or(false, |d| d.iter().any(|s| s.as_str() == "Hash"));
    let has_ord = td.deriving.as_ref().map_or(false, |d| d.iter().any(|s| s.as_str() == "Ord"));
    let mut attrs = decl_attrs.to_vec();
    if has_fn_fields { attrs.push("has_fn_fields"); }
    if has_non_eq_fields { attrs.push("has_non_eq_fields"); }
    if has_ord && has_hash && !has_fn_fields && !has_non_eq_fields { attrs.push("has_ord_hash"); }
    else if has_ord && !has_fn_fields && !has_non_eq_fields { attrs.push("has_ord"); }
    else if has_hash && !has_fn_fields && !has_non_eq_fields { attrs.push("has_hash"); }
    let repr_prefix = if ctx.repr_c { "#[repr(C)]\n" } else { "" };
    let fallback = if has_fn_fields {
        format!("#[derive(Clone)]\npub struct {} {{\n{}\n}}", full_name, fields_str)
    } else if has_non_eq_fields {
        format!("{}#[derive(Clone, Debug)]\npub struct {} {{\n{}\n}}", repr_prefix, full_name, fields_str)
    } else {
        format!("{}pub struct {} {{\n{}\n}}", repr_prefix, full_name, fields_str)
    };
    ctx.templates.render_with("struct_decl", None, &attrs, &[("name", full_name.as_str()), ("fields", fields_str.as_str())])
        .unwrap_or(fallback)
}

fn render_type_decl_variant(ctx: &RenderContext, td: &IrTypeDecl, generics_str: &str, decl_attrs: &[&str]) -> String {
    let IrTypeDeclKind::Variant { cases, .. } = &td.kind else { unreachable!() };
    let variants_parts: Vec<String> = cases.iter()
        .map(|v| match &v.kind {
            IrVariantKind::Unit => {
                ctx.templates.render_with("enum_variant_unit", None, &[], &[("name", v.name.as_str())])
                    .unwrap_or_else(|| v.name.to_string())
            }
            IrVariantKind::Tuple { fields } => {
                let is_recursive = ctx.ann.recursive_enums.contains(&*td.name);
                let types: Vec<String> = fields.iter().map(|t| {
                    let rendered = render_type_field_fn(ctx, t);
                    if is_recursive && super::ty_contains_any_recursive(t, &ctx.ann.recursive_enums) { format!("{}<{}>", recursive_field_wrapper(ctx, &td.name), rendered) } else { rendered }
                }).collect();
                let fields_str = types.join(", ");
                let params_str = types.iter().enumerate()
                    .map(|(i, t)| {
                        let name = format!("v{}", i);
                        ctx.templates.render_with("fn_param", None, &[], &[("name", name.as_str()), ("type", t.as_str())])
                            .unwrap_or(name)
                    })
                    .collect::<Vec<_>>().join(", ");
                let param_names = (0..types.len()).map(|i| format!("v{}", i))
                    .collect::<Vec<_>>().join(", ");
                let fallback = format!("{}({})", v.name, fields_str);
                ctx.templates.render_with("enum_variant", None, &[], &[("name", v.name.as_str()), ("fields", fields_str.as_str()), ("params", params_str.as_str()), ("param_names", param_names.as_str())])
                    .unwrap_or(fallback)
            }
            IrVariantKind::Record { fields } => {
                let fields_str = fields.iter()
                    .map(|f| {
                        let rendered = render_type_field_fn(ctx, &f.ty);
                        let boxed = if ctx.ann.recursive_enums.contains(&*td.name) && super::ty_contains_any_recursive(&f.ty, &ctx.ann.recursive_enums) {
                            format!("{}<{}>", recursive_field_wrapper(ctx, &td.name), rendered)
                        } else {
                            rendered
                        };
                        let fname = ctx.field_ident(f.name.as_str());
                        ctx.templates.render_with("fn_param", None, &[], &[("name", fname.as_str()), ("type", boxed.as_str())])
                            .unwrap_or_else(|| format!("{}: {}", fname, boxed))
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                let field_names = fields.iter().map(|f| ctx.field_ident(f.name.as_str())).collect::<Vec<_>>().join(", ");
                ctx.templates.render_with("enum_variant_record", None, &[], &[("name", v.name.as_str()), ("fields", fields_str.as_str()), ("field_names", field_names.as_str())])
                    .unwrap_or_else(|| format!("{} {{ {} }}", v.name, fields_str))
            }
        })
        .collect::<Vec<_>>();
    let sep = template_or(ctx, "enum_variant_sep", &[], ",\n");
    let variants_str = variants_parts.join(&sep);
    let full_name = format!("{}{}", td.name, generics_str);
    let has_hash = td.deriving.as_ref().map_or(false, |d| d.iter().any(|s| s.as_str() == "Hash"));
    let has_fn_fields = cases.iter().any(|v| match &v.kind {
        IrVariantKind::Unit => false,
        IrVariantKind::Tuple { fields } => fields.iter().any(|t| ty_has_fn_with(t, &ctx.ann.fn_blocked_types)),
        IrVariantKind::Record { fields } => fields.iter().any(|f| ty_has_fn_with(&f.ty, &ctx.ann.fn_blocked_types)),
    });
    let has_ord = td.deriving.as_ref().map_or(false, |d| d.iter().any(|s| s.as_str() == "Ord"));
    let mut enum_attrs = decl_attrs.to_vec();
    if has_fn_fields { enum_attrs.push("has_fn_fields"); }
    else if has_ord && has_hash { enum_attrs.push("has_ord_hash"); }
    else if has_ord { enum_attrs.push("has_ord"); }
    else if has_hash { enum_attrs.push("has_hash"); }
    let repr_prefix = if ctx.repr_c { "#[repr(C)]\n" } else { "" };
    let fallback = if has_fn_fields {
        format!("#[derive(Clone)]\npub enum {} {{\n{}\n}}", full_name, variants_str)
    } else {
        format!("{}pub enum {} {{\n{}\n}}", repr_prefix, full_name, variants_str)
    };
    let decl = ctx.templates.render_with("enum_decl", None, &enum_attrs, &[("name", full_name.as_str()), ("variants", variants_str.as_str())])
        .unwrap_or(fallback);
    if ctx.ann.region_enums.contains(&*td.name) {
        format!("{decl}\nimpl Copy for {full_name} {{}}")
    } else {
        decl
    }
}

fn recursive_field_wrapper(ctx: &RenderContext, enum_name: &str) -> &'static str {
    if ctx.ann.region_enums.contains(enum_name) { "AlmideRgn" } else { "AlmideBox" }
}

/// Build `impl AlmideRepr for <Type>` for a record or variant type, mirroring
/// the `auto_derive_repr` literal format:
///   record       → `P { x: 1, y: 2 }`     (field declaration order; the
///                  DECLARED name — a module's `m.Cfg` prints `Cfg`, not the
///                  post-flatten `almide_rt_m_Cfg` (#1836, `ann.repr_names`))
///   tuple variant→ `Click(10, 20)`
///   record variant→`Scroll { dy: 5 }`
///   nullary       → `Quit`
/// Each field/payload routes through `almide_repr()`, so strings get quoted,
/// floats use the `Display` form, and nested compounds recurse — identical to
/// how a field renders inside any other container. Returns `None` for types
/// that cannot back a repr (closure fields) or are not records/variants.
/// Whether a type decl gets a generated `AlmideRepr` impl: a record or variant
/// whose fields/payloads are all `AlmideRepr` (no closure field). The interp
/// router (`ty_needs_repr`) and the impl emitter share this predicate so the
/// "this Named type is repr-backed" decision is made in exactly one place.
pub fn type_has_repr_impl(td: &IrTypeDecl, fn_blocked: &HashSet<String>) -> bool {
    match &td.kind {
        IrTypeDeclKind::Record { fields } => !fields.iter().any(|f| ty_has_fn_with(&f.ty, fn_blocked)),
        IrTypeDeclKind::Variant { cases, .. } => !cases.iter().any(|v| match &v.kind {
            IrVariantKind::Unit => false,
            IrVariantKind::Tuple { fields } => fields.iter().any(|t| ty_has_fn_with(t, fn_blocked)),
            IrVariantKind::Record { fields } => fields.iter().any(|f| ty_has_fn_with(&f.ty, fn_blocked)),
        }),
        _ => false,
    }
}

fn render_repr_impl(ctx: &RenderContext, td: &IrTypeDecl) -> Option<String> {
    if !type_has_repr_impl(td, &ctx.ann.fn_blocked_types) { return None; }

    let phantom = ctx.ann.phantom_param_structs.contains(td.name.as_str());
    let (impl_generics, target_args) = match td.generics.as_ref().filter(|g| !g.is_empty() && !phantom) {
        Some(generics) => {
            let impl_bounds = generics.iter().map(|g| {
                let own = render_generic_bound(ctx, "generic_bound_minimal", g.name.as_str())
                    .unwrap_or_else(|| format!("{}: Clone", g.name));
                match own.split_once(':') {
                    Some((name, rest)) => format!("{}: AlmideRepr +{}", name.trim_end(), rest),
                    None => format!("{}: AlmideRepr", g.name),
                }
            }).collect::<Vec<_>>().join(", ");
            let bare = generics.iter().map(|g| g.name.to_string()).collect::<Vec<_>>().join(", ");
            (format!("<{}>", impl_bounds), format!("<{}>", bare))
        }
        None => (String::new(), String::new()),
    };
    let full_name = format!("{}{}", td.name, target_args);

    if ctx.ann.recursive_enums.contains(td.name.as_str()) && !ctx.ann.region_enums.contains(td.name.as_str()) {
        let parts = render_repr_parts_body(ctx, td)?;
        return Some(format!(
            "impl{g} AlmideRepr for {n} {{ fn almide_repr(&self) -> String {{ almide_repr_walk(self) }} }}\n\
             impl{g} AlmideReprNode for {n} {{ fn almide_repr_parts(&self, out: &mut Vec<AlmideReprPart>) {{ {parts} }} }}",
            g = impl_generics, n = full_name, parts = parts
        ));
    }

    let body = match &td.kind {
        IrTypeDeclKind::Record { fields } => {
            let fmt = fields.iter().enumerate()
                .map(|(i, f)| format!("{}{}: {{}}", if i > 0 { ", " } else { "" }, f.name))
                .collect::<Vec<_>>().join("");
            let args = fields.iter()
                .map(|f| format!("self.{}.almide_repr()", ctx.field_ident(f.name.as_str())))
                .collect::<Vec<_>>().join(", ");
            let shown = ctx.ann.repr_names.get(td.name.as_str())
                .map(String::as_str).unwrap_or(td.name.as_str());
            format!("format!(\"{} {{{{ {} }}}}\", {})", shown, fmt, args)
        }
        IrTypeDeclKind::Variant { cases, .. } => {
            let arms = cases.iter().map(|v| render_repr_variant_arm(ctx, &td.name, v))
                .collect::<Vec<_>>().join("\n            ");
            format!("match self {{\n            {}\n        }}", arms)
        }
        _ => return None,
    };

    Some(format!(
        "impl{} AlmideRepr for {} {{ fn almide_repr(&self) -> String {{ {} }} }}",
        impl_generics, full_name, body
    ))
}

fn render_repr_parts_body(ctx: &RenderContext, td: &IrTypeDecl) -> Option<String> {
    let mut g = ReprParts { ctx, n: 0 };
    let lit = |s: &str| format!("out.push(AlmideReprPart::Lit({:?}));", s);
    match &td.kind {
        IrTypeDeclKind::Record { fields } => {
            let shown = ctx.ann.repr_names.get(td.name.as_str())
                .map(String::as_str).unwrap_or(td.name.as_str());
            let mut code = lit(&format!("{} {{ ", shown));
            for (i, f) in fields.iter().enumerate() {
                code.push_str(&lit(&format!("{}{}: ", if i > 0 { ", " } else { "" }, f.name)));
                let fname = ctx.field_ident(f.name.as_str());
                let place = if ctx.ann.boxed_record_fields.contains(&(td.name.to_string(), f.name.to_string())) {
                    format!("(&*self.{})", fname)
                } else {
                    format!("(&self.{})", fname)
                };
                code.push_str(&g.parts(&place, &f.ty));
            }
            code.push_str(&lit(" }"));
            Some(code)
        }
        IrTypeDeclKind::Variant { cases, .. } => {
            let arms = cases.iter().map(|v| {
                let boxed = |field: &str| super::case_field_is_boxed(ctx, Some(&Ty::Named(td.name, Default::default())), v.name.as_str(), field)
                    || ctx.ann.boxed_case_fields.contains(&(td.name.to_string(), v.name.to_string(), field.to_string()));
                match &v.kind {
                    IrVariantKind::Unit => format!("{}::{} => {{ {} }}", td.name, v.name, lit(v.name.as_str())),
                    IrVariantKind::Tuple { fields } => {
                        let binds = (0..fields.len()).map(|i| format!("v{}", i)).collect::<Vec<_>>().join(", ");
                        let mut code = lit(&format!("{}(", v.name));
                        for (i, t) in fields.iter().enumerate() {
                            if i > 0 { code.push_str(&lit(", ")); }
                            let place = if boxed(&i.to_string()) { format!("(&**v{})", i) } else { format!("v{}", i) };
                            code.push_str(&g.parts(&place, t));
                        }
                        code.push_str(&lit(")"));
                        format!("{}::{}({}) => {{ {} }}", td.name, v.name, binds, code)
                    }
                    IrVariantKind::Record { fields } => {
                        let rust_names: Vec<String> = fields.iter().map(|f| ctx.field_ident(f.name.as_str())).collect();
                        let mut code = lit(&format!("{} {{ ", v.name));
                        for (i, f) in fields.iter().enumerate() {
                            code.push_str(&lit(&format!("{}{}: ", if i > 0 { ", " } else { "" }, f.name)));
                            let place = if boxed(f.name.as_str()) { format!("(&**{})", rust_names[i]) } else { rust_names[i].clone() };
                            code.push_str(&g.parts(&place, &f.ty));
                        }
                        code.push_str(&lit(" }"));
                        format!("{}::{} {{ {} }} => {{ {} }}", td.name, v.name, rust_names.join(", "), code)
                    }
                }
            }).collect::<Vec<_>>().join("\n            ");
            Some(format!("match self {{\n            {}\n        }}", arms))
        }
        IrTypeDeclKind::Alias { .. } => None,
    }
}

struct ReprParts<'a, 'c> {
    ctx: &'a RenderContext<'c>,
    n: usize,
}

impl ReprParts<'_, '_> {
    fn fresh(&mut self) -> String {
        self.n += 1;
        format!("__rp{}", self.n)
    }

    fn parts(&mut self, place: &str, ty: &Ty) -> String {
        use almide_lang::types::constructor::TypeConstructorId as TC;
        let lit = |s: &str| format!("out.push(AlmideReprPart::Lit({:?}));", s);
        let rec = &self.ctx.ann.recursive_enums;
        if !super::ty_contains_any_recursive(ty, rec) {
            return format!("out.push(AlmideReprPart::Text(({}).almide_repr()));", place);
        }
        match ty {
            Ty::Named(n, _) if self.ctx.type_aliases.contains_key(n) => {
                let target = self.ctx.type_aliases[n].clone();
                self.parts(place, &target)
            }
            Ty::Named(n, _) if rec.contains(n.as_str()) => format!("out.push(almide_repr_node({}));", place),
            Ty::Applied(TC::Option, args) if args.len() == 1 => {
                let x = self.fresh();
                let inner = self.parts(&x, &args[0]);
                format!("match {place} {{ Some({x}) => {{ {} {inner} {} }} None => {{ {} }} }}", lit("some("), lit(")"), lit("none"))
            }
            Ty::Applied(TC::Result, args) if args.len() == 2 => {
                let (a, b) = (self.fresh(), self.fresh());
                let ok = self.parts(&a, &args[0]);
                let err = self.parts(&b, &args[1]);
                format!("match {place} {{ Ok({a}) => {{ {} {ok} {} }} Err({b}) => {{ {} {err} {} }} }}", lit("ok("), lit(")"), lit("err("), lit(")"))
            }
            Ty::Applied(TC::List, args) if args.len() == 1 => {
                let (i, x) = (self.fresh(), self.fresh());
                let inner = self.parts(&x, &args[0]);
                format!("{} for ({i}, {x}) in ({place}).iter().enumerate() {{ if {i} > 0 {{ {} }} {inner} }} {}", lit("["), lit(", "), lit("]"))
            }
            Ty::Applied(TC::Set, args) if args.len() == 1 => {
                let (i, x) = (self.fresh(), self.fresh());
                let inner = self.parts(&x, &args[0]);
                format!("{} for ({i}, {x}) in ({place}).iter().enumerate() {{ if {i} > 0 {{ {} }} {inner} }} {}", lit("set.from_list(["), lit(", "), lit("])"))
            }
            Ty::Applied(TC::Map, args) if args.len() == 2 => {
                let (m, i, k, v) = (self.fresh(), self.fresh(), self.fresh(), self.fresh());
                let key = self.parts(&k, &args[0]);
                let val = self.parts(&v, &args[1]);
                format!(
                    "{{ let {m} = {place}; if {m}.is_empty() {{ {} }} else {{ {} for ({i}, ({k}, {v})) in {m}.iter().enumerate() {{ if {i} > 0 {{ {} }} {key} {} {val} }} {} }} }}",
                    lit("[:]"), lit("["), lit(", "), lit(": "), lit("]")
                )
            }
            Ty::Tuple(elems) => {
                let t = self.fresh();
                let mut code = format!("{{ let {t} = {place}; {}", lit("("));
                for (k, e) in elems.iter().enumerate() {
                    if k > 0 { code.push_str(&lit(", ")); }
                    code.push_str(&self.parts(&format!("(&{t}.{k})"), e));
                }
                code.push_str(&lit(")"));
                code.push_str(" }");
                code
            }
            _ => format!("out.push(AlmideReprPart::Text(({}).almide_repr()));", place),
        }
    }
}

fn render_repr_variant_arm(ctx: &RenderContext, type_name: &str, v: &IrVariantDecl) -> String {
    match &v.kind {
        IrVariantKind::Unit => {
            format!("{}::{} => \"{}\".to_string(),", type_name, v.name, v.name)
        }
        IrVariantKind::Tuple { fields } => {
            let binds = (0..fields.len()).map(|i| format!("v{}", i)).collect::<Vec<_>>().join(", ");
            let fmt = (0..fields.len()).map(|_| "{}").collect::<Vec<_>>().join(", ");
            let args = (0..fields.len()).map(|i| format!("v{}.almide_repr()", i)).collect::<Vec<_>>().join(", ");
            format!("{}::{}({}) => format!(\"{}({})\", {}),", type_name, v.name, binds, v.name, fmt, args)
        }
        IrVariantKind::Record { fields } => {
            let rust_names: Vec<String> = fields.iter().map(|f| ctx.field_ident(f.name.as_str())).collect();
            let binds = rust_names.join(", ");
            let fmt = fields.iter().enumerate()
                .map(|(i, f)| format!("{}{}: {{}}", if i > 0 { ", " } else { "" }, f.name))
                .collect::<Vec<_>>().join("");
            let args = rust_names.iter().map(|n| format!("{}.almide_repr()", n)).collect::<Vec<_>>().join(", ");
            format!("{}::{} {{ {} }} => format!(\"{} {{{{ {} }}}}\", {}),", type_name, v.name, binds, v.name, fmt, args)
        }
    }
}

pub(crate) fn collect_named_records(program: &IrProgram) -> RecordShapeIndex {
    RecordShapeIndex::build(program, super::runtime_owned::decl_rust_name)
}

/// Map each named record type to its total field count so destructure
/// patterns can decide whether they need a trailing `..`.
pub fn collect_record_field_counts(program: &IrProgram) -> HashMap<String, usize> {
    let mut map = HashMap::new();
    for td in &program.type_decls {
        if let IrTypeDeclKind::Record { fields } = &td.kind {
            map.insert(td.name.to_string(), fields.len());
        }
    }
    for module in &program.modules {
        for td in &module.type_decls {
            if let IrTypeDeclKind::Record { fields } = &td.kind {
                map.insert(td.name.to_string(), fields.len());
            }
        }
    }
    map
}

/// The anon-record keys (sorted field names) that have a closure field, as
/// gathered by the most recent `collect_anon_records`. Call right after it.
pub fn take_anon_fn_keys() -> HashSet<Vec<String>> {
    ANON_FN_KEYS.with(|s| s.borrow().clone())
}

pub fn collect_anon_records(program: &IrProgram, named: &RecordShapeIndex) -> HashMap<Vec<String>, String> {
    ANON_FN_KEYS.with(|s| s.borrow_mut().clear());
    let all_decls: Vec<IrTypeDecl> = program.type_decls.iter()
        .chain(program.modules.iter().flat_map(|m| m.type_decls.iter()))
        .cloned()
        .collect();
    ANON_FN_BLOCKED.with(|s| *s.borrow_mut() = compute_fn_blocked_types(&all_decls));
    let mut seen: HashSet<Vec<String>> = HashSet::new();

    for td in program.type_decls.iter().chain(program.modules.iter().flat_map(|m| m.type_decls.iter())) {
        collect_anon_from_type_decl(td, named, &mut seen);
    }

    collect_anon_from_fns_and_lets(&program.functions, &program.top_lets, named, &mut seen);
    for module in &program.modules {
        collect_anon_from_fns_and_lets(&module.functions, &module.top_lets, named, &mut seen);
    }

    let mut map = HashMap::new();
    for key in seen {
        let name = format!("{}{}", crate::pass_ir_link_flatten::ANON_RECORD_PREFIX, key.join("_"));
        map.insert(key, name);
    }
    map
}

fn collect_anon_from_fns_and_lets(functions: &[IrFunction], top_lets: &[IrTopLet], named: &RecordShapeIndex, seen: &mut HashSet<Vec<String>>) {
    for func in functions {
        for p in &func.params { collect_anon_from_ty(&p.ty, named, seen); }
        collect_anon_from_ty(&func.ret_ty, named, seen);
        collect_anon_from_expr(&func.body, named, seen);
    }
    for tl in top_lets {
        collect_anon_from_ty(&tl.ty, named, seen);
        collect_anon_from_expr(&tl.value, named, seen);
    }
}

fn collect_anon_from_type_decl(td: &IrTypeDecl, named: &RecordShapeIndex, seen: &mut HashSet<Vec<String>>) {
    match &td.kind {
        IrTypeDeclKind::Record { fields } => {
            for f in fields { collect_anon_from_ty(&f.ty, named, seen); }
        }
        IrTypeDeclKind::Variant { cases, .. } => {
            for c in cases { collect_anon_from_variant_case(&c.kind, named, seen); }
        }
        _ => {}
    }
}

fn collect_anon_from_variant_case(kind: &IrVariantKind, named: &RecordShapeIndex, seen: &mut HashSet<Vec<String>>) {
    match kind {
        IrVariantKind::Unit => {}
        IrVariantKind::Tuple { fields } => {
            for t in fields { collect_anon_from_ty(t, named, seen); }
        }
        IrVariantKind::Record { fields } => {
            for f in fields { collect_anon_from_ty(&f.ty, named, seen); }
        }
    }
}

fn collect_anon_from_expr_control(expr: &IrExpr, named: &RecordShapeIndex, seen: &mut HashSet<Vec<String>>) {
    match &expr.kind {
        IrExprKind::Block { .. } => collect_anon_from_block(expr, named, seen),
        IrExprKind::If { cond, then, else_ } => {
            collect_anon_from_expr(cond, named, seen);
            collect_anon_from_expr(then, named, seen);
            collect_anon_from_expr(else_, named, seen);
        }
        IrExprKind::Match { .. } => collect_anon_from_match(expr, named, seen),
        IrExprKind::Call { .. } => collect_anon_from_call(expr, named, seen),
        IrExprKind::ForIn { iterable, body, .. } => collect_anon_from_loop_body(iterable, body, named, seen),
        IrExprKind::While { cond, body } => collect_anon_from_loop_body(cond, body, named, seen),
        IrExprKind::Lambda { body, .. } => collect_anon_from_expr(body, named, seen),
        _ => {}
    }
}

fn collect_anon_from_expr_data(expr: &IrExpr, named: &RecordShapeIndex, seen: &mut HashSet<Vec<String>>) {
    match &expr.kind {
        IrExprKind::BinOp { left, right, .. } => {
            collect_anon_from_expr(left, named, seen);
            collect_anon_from_expr(right, named, seen);
        }
        IrExprKind::UnOp { operand, .. } => collect_anon_from_expr(operand, named, seen),
        IrExprKind::List { elements } | IrExprKind::Tuple { elements }
        | IrExprKind::RustMacro { args: elements, .. } => {
            for e in elements { collect_anon_from_expr(e, named, seen); }
        }
        IrExprKind::Record { fields, .. } | IrExprKind::SpreadRecord { fields, .. } => {
            for (_, v) in fields { collect_anon_from_expr(v, named, seen); }
        }
        IrExprKind::Member { object, .. } | IrExprKind::TupleIndex { object, .. } => {
            collect_anon_from_expr(object, named, seen);
        }
        IrExprKind::ResultOk { expr } | IrExprKind::ResultErr { expr }
        | IrExprKind::OptionSome { expr } | IrExprKind::Try { expr }
        | IrExprKind::Unwrap { expr } | IrExprKind::ToOption { expr }
        | IrExprKind::OptionalChain { expr, .. } => {
            collect_anon_from_expr(expr, named, seen);
        }
        IrExprKind::UnwrapOr { expr, fallback } => {
            collect_anon_from_expr(expr, named, seen);
            collect_anon_from_expr(fallback, named, seen);
        }
        IrExprKind::StringInterp { parts } => {
            for p in parts {
                if let IrStringPart::Expr { expr } = p { collect_anon_from_expr(expr, named, seen); }
            }
        }
        IrExprKind::Clone { expr } | IrExprKind::Deref { expr }
        | IrExprKind::Borrow { expr, .. } | IrExprKind::BoxNew { expr }
        | IrExprKind::ToVec { expr } => {
            collect_anon_from_expr(expr, named, seen);
        }
        _ => {}
    }
}

fn collect_anon_from_expr(expr: &IrExpr, named: &RecordShapeIndex, seen: &mut HashSet<Vec<String>>) {
    collect_anon_from_ty(&expr.ty, named, seen);
    collect_anon_from_expr_control(expr, named, seen);
    collect_anon_from_expr_data(expr, named, seen);
}

fn collect_anon_from_block(expr: &IrExpr, named: &RecordShapeIndex, seen: &mut HashSet<Vec<String>>) {
    let IrExprKind::Block { stmts, expr: e } = &expr.kind else { unreachable!() };
    for s in stmts { collect_anon_from_stmt(s, named, seen); }
    if let Some(e) = e { collect_anon_from_expr(e, named, seen); }
}

fn collect_anon_from_match(expr: &IrExpr, named: &RecordShapeIndex, seen: &mut HashSet<Vec<String>>) {
    let IrExprKind::Match { subject, arms } = &expr.kind else { unreachable!() };
    collect_anon_from_expr(subject, named, seen);
    for arm in arms { collect_anon_from_expr(&arm.body, named, seen); }
}

fn collect_anon_from_call(expr: &IrExpr, named: &RecordShapeIndex, seen: &mut HashSet<Vec<String>>) {
    let IrExprKind::Call { args, target, .. } = &expr.kind else { unreachable!() };
    if let CallTarget::Method { object, .. } | CallTarget::Computed { callee: object } = target {
        collect_anon_from_expr(object, named, seen);
    }
    for a in args { collect_anon_from_expr(a, named, seen); }
}

include!("declarations_types.rs");
