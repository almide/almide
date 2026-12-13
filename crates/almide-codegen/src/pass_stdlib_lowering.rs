use std::cell::RefCell;
use std::collections::{HashSet, HashMap};
use almide_base::intern::Sym;
use almide_ir::*;
use almide_lang::types::Ty;
use super::pass::{NanoPass, PassResult, Target};

#[derive(Debug)]
pub struct StdlibLoweringPass;

#[derive(Debug, Clone)]
struct InlineRustSpec {
    template: String,
    param_names: Vec<Sym>,
    defaults: Vec<Option<IrExpr>>,
}

thread_local! {
    static BUNDLED_FNS: RefCell<HashSet<(Sym, Sym)>> = RefCell::new(HashSet::new());

    static INLINE_RUST: RefCell<HashMap<(Sym, Sym), InlineRustSpec>> = RefCell::new(HashMap::new());
}

fn is_bundled_only(module: Sym, func: Sym) -> bool {
    BUNDLED_FNS.with(|s| s.borrow().contains(&(module, func)))
}

fn inline_rust_spec(module: Sym, func: Sym) -> Option<InlineRustSpec> {
    INLINE_RUST.with(|s| s.borrow().get(&(module, func)).cloned())
}

fn replace_ident_token(text: &str, from: &str, to: &str) -> String {
    let bytes = text.as_bytes();
    let is_ident = |b: u8| b == b'_' || b.is_ascii_alphanumeric();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i..].starts_with(from.as_bytes()) {
            let before_ok = i == 0 || (!is_ident(bytes[i - 1]) && bytes[i - 1] != b'.');
            let after = i + from.len();
            let after_ok = after >= bytes.len() || !is_ident(bytes[after]);
            if before_ok && after_ok {
                out.push_str(to);
                i = after;
                continue;
            }
        }
        let ch_len = text[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
        out.push_str(&text[i..i + ch_len]);
        i += ch_len;
    }
    out
}

fn strip_arg_decorations(expr: IrExpr) -> IrExpr {
    match expr.kind {
        IrExprKind::Clone { expr: inner } => *inner,
        IrExprKind::Borrow { expr: inner, .. } => *inner,
        IrExprKind::ToVec { expr: inner } => *inner,
        IrExprKind::RcWrap { expr: inner, .. } => *inner,
        IrExprKind::BoxNew { expr: inner } => *inner,
        _ => expr,
    }
}

fn template_wants_reference(template: &str, name: &str) -> bool {
    let needle = format!("{{{}}}", name);
    let Some(idx) = template.find(&needle) else { return false };
    let prefix = &template[..idx];
    let trimmed = prefix.trim_end();
    trimmed.ends_with('&')
        || trimmed.ends_with("&mut")
        || trimmed.ends_with("&*")
        || trimmed.ends_with("&mut *")
}

fn find_inline_rust_template(f: &IrFunction) -> Option<String> {
    use almide_lang::ast::AttrValue;
    let attr = f.attrs.iter().find(|a| a.name.as_str() == "inline_rust")?;
    let first = attr.args.first()?;
    match &first.value {
        AttrValue::String { value } => Some(value.clone()),
        _ => None,
    }
}

fn parse_bundled_inline_rust(module: &str) -> Vec<(Sym, InlineRustSpec)> {
    use almide_lang::ast::{AttrValue, Decl};
    let Some(source) = almide_lang::stdlib_info::bundled_source(module) else {
        return Vec::new();
    };
    let Some(program) = almide_lang::parse_cached(source) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for decl in &program.decls {
        let Decl::Fn { name, params, attrs, .. } = decl else { continue };
        let Some(attr) = attrs.iter().find(|a| a.name.as_str() == "inline_rust") else {
            continue;
        };
        let Some(first) = attr.args.first() else { continue };
        let template = match &first.value {
            AttrValue::String { value } => value.clone(),
            _ => continue,
        };
        let param_names = params.iter().map(|p| p.name).collect();
        let defaults = params.iter()
            .map(|p| p.default.as_deref().and_then(ast_expr_to_ir_literal))
            .collect();
        out.push((*name, InlineRustSpec { template, param_names, defaults }));
    }
    out
}

fn ast_expr_to_ir_literal(expr: &almide_lang::ast::Expr) -> Option<IrExpr> {
    use almide_lang::ast::ExprKind;
    match &expr.kind {
        ExprKind::Int { value, .. } => {
            let n = value.as_i64()?;
            Some(IrExpr {
                kind: IrExprKind::LitInt { value: n },
                ty: Ty::Int,
                span: None, def_id: None,
            })
        }
        ExprKind::Float { value, .. } => Some(IrExpr {
            kind: IrExprKind::LitFloat { value: *value },
            ty: Ty::Float,
            span: None, def_id: None,
        }),
        ExprKind::String { value, .. } => Some(IrExpr {
            kind: IrExprKind::LitStr { value: value.clone() },
            ty: Ty::String,
            span: None, def_id: None,
        }),
        ExprKind::Bool { value } => Some(IrExpr {
            kind: IrExprKind::LitBool { value: *value },
            ty: Ty::Bool,
            span: None, def_id: None,
        }),
        ExprKind::Ident { name } if name.as_str() == "none" => Some(IrExpr {
            kind: IrExprKind::OptionNone,
            ty: Ty::option(Ty::Unknown),
            span: None, def_id: None,
        }),
        _ => None,
    }
}

impl NanoPass for StdlibLoweringPass {
    fn name(&self) -> &str { "StdlibLowering" }
    fn targets(&self) -> Option<Vec<Target>> { Some(vec![Target::Rust]) }

    fn depends_on(&self) -> Vec<&'static str> { vec!["EffectInference"] }
    fn run_before(&self) -> Vec<&'static str> { vec!["ResultPropagation", "BuiltinLowering"] }
    fn run(&self, mut program: IrProgram, _target: Target) -> PassResult {
        seed_bundled_fns(&program);
        seed_inline_rust_table(&program);
        rewrite_all_bodies(&mut program);
        resolve_module_ufcs(&mut program);
        rewrite_versioned_module_names(&mut program);
        prefix_intra_module_named_calls(&mut program);
        PassResult { program, changed: true }
    }
}

fn seed_bundled_fns(program: &IrProgram) {
    let bundled_fns: HashSet<(Sym, Sym)> = program.modules.iter()
        .filter(|m| almide_lang::stdlib_info::is_bundled_module(m.name.as_str()))
        .flat_map(|m| {
            let mname = m.name;
            m.functions.iter().map(move |f| (mname, f.name))
        })
        .collect();
    BUNDLED_FNS.with(|s| *s.borrow_mut() = bundled_fns);
}

fn seed_inline_rust_table(program: &IrProgram) {
    let mut inline_rust: HashMap<(Sym, Sym), InlineRustSpec> = HashMap::new();
    for m in &program.modules {
        let mname = m.name;
        let own_types: Vec<(String, &str)> = if almide_lang::stdlib_info::is_bundled_module(mname.as_str()) {
            Vec::new()
        } else {
            m.type_decls.iter().filter_map(|td| {
                let full = td.name.as_str();
                full.rsplit_once('.').map(|(_, base)| (base.to_string(), full))
            }).collect()
        };
        for f in &m.functions {
            let Some(mut template) = find_inline_rust_template(f) else { continue };
            for (base, full) in &own_types {
                template = replace_ident_token(&template, base, full);
            }
            let param_names = f.params.iter().map(|p| p.name).collect();
            let defaults = f.params.iter()
                .map(|p| p.default.as_ref().map(|d| (**d).clone()))
                .collect();
            inline_rust.insert((mname, f.name), InlineRustSpec { template, param_names, defaults });
        }
    }
    let loaded_bundled_modules: std::collections::HashSet<Sym> = program.modules.iter()
        .map(|m| m.name)
        .collect();
    for name in almide_lang::stdlib_info::BUNDLED_MODULES {
        let mname = almide_base::intern::sym(name);
        if loaded_bundled_modules.contains(&mname) {
            continue;
        }
        for (fname, spec) in parse_bundled_inline_rust(name) {
            inline_rust.entry((mname, fname)).or_insert(spec);
        }
    }
    INLINE_RUST.with(|s| *s.borrow_mut() = inline_rust);
}

fn rewrite_all_bodies(program: &mut IrProgram) {
    for func in &mut program.functions {
        func.body = rewrite_expr(std::mem::take(&mut func.body));
    }
    for tl in &mut program.top_lets {
        tl.value = rewrite_expr(std::mem::take(&mut tl.value));
    }
    for module in &mut program.modules {
        for func in &mut module.functions {
            func.body = rewrite_expr(std::mem::take(&mut func.body));
        }
        for tl in &mut module.top_lets {
            tl.value = rewrite_expr(std::mem::take(&mut tl.value));
        }
    }
}

fn resolve_module_ufcs(program: &mut IrProgram) {
    for module in &mut program.modules {
        let sibling_names: Vec<String> = module.functions.iter()
            .map(|f| f.name.to_string())
            .collect();
        for func in &mut module.functions {
            func.body = resolve_unresolved_ufcs(std::mem::take(&mut func.body), &sibling_names);
        }
        for tl in &mut module.top_lets {
            tl.value = resolve_unresolved_ufcs(std::mem::take(&mut tl.value), &sibling_names);
        }
    }
}

fn rewrite_versioned_module_names(program: &mut IrProgram) {
    let version_map: std::collections::HashMap<String, String> = program.modules.iter()
        .filter_map(|m| m.versioned_name.map(|v| (m.name.to_string(), v.to_string())))
        .collect();
    if version_map.is_empty() {
        return;
    }
    for func in &mut program.functions {
        func.body = rewrite_module_names(std::mem::take(&mut func.body), &version_map);
    }
    for tl in &mut program.top_lets {
        tl.value = rewrite_module_names(std::mem::take(&mut tl.value), &version_map);
    }
    for module in &mut program.modules {
        for func in &mut module.functions {
            func.body = rewrite_module_names(std::mem::take(&mut func.body), &version_map);
        }
        for tl in &mut module.top_lets {
            tl.value = rewrite_module_names(std::mem::take(&mut tl.value), &version_map);
        }
    }
}

fn prefix_intra_module_named_calls(program: &mut IrProgram) {
    let mut minted = Vec::new();
    for module in &mut program.modules {
        let module_sym = module.name;
        let sibling_names: Vec<String> = module.functions.iter()
            .map(|f| f.name.to_string())
            .collect();
        let mod_name = module.versioned_name
            .map(|v| v.to_string())
            .unwrap_or_else(|| module.name.to_string());
        for func in &mut module.functions {
            func.body = prefix_intra_module_calls(std::mem::take(&mut func.body), &mod_name, &sibling_names, module_sym, &mut minted);
        }
        for tl in &mut module.top_lets {
            tl.value = prefix_intra_module_calls(std::mem::take(&mut tl.value), &mod_name, &sibling_names, module_sym, &mut minted);
        }
    }
    program.codegen_annotations.minted_call_symbols.extend(minted);
}

fn rewrite_expr_call_module(module: Sym, func: Sym, args: Vec<IrExpr>, type_args: Vec<Ty>, ty: Ty, span: Option<almide_base::Span>) -> IrExpr {
    if let Some(spec) = inline_rust_spec(module, func) {
        let mut rewritten_args: Vec<IrExpr> = args.into_iter()
            .map(|a| rewrite_expr(a))
            .collect();
        if rewritten_args.len() < spec.param_names.len() {
            for default in spec.defaults.iter().skip(rewritten_args.len()) {
                if let Some(d) = default {
                    rewritten_args.push(d.clone());
                } else {
                    break;
                }
            }
        }
        let paired: Vec<(Sym, IrExpr)> = spec.param_names.iter()
            .zip(rewritten_args.into_iter())
            .map(|(n, a)| {
                let a = if template_wants_reference(&spec.template, n.as_str()) {
                    strip_arg_decorations(a)
                } else {
                    a
                };
                let a = prepare_lambda(a);
                (*n, a)
            })
            .collect();
        return IrExpr {
            kind: IrExprKind::InlineRust { template: spec.template, args: paired },
            ty,
            span, def_id: None,
        };
    }

    let is_stdlib = almide_lang::stdlib_info::is_stdlib_module(&module);
    let has_inline = inline_rust_spec(module, func).is_some();
    if (!is_stdlib && !has_inline) || is_bundled_only(module, func) {
        let args: Vec<IrExpr> = args.into_iter().map(|a| rewrite_expr(a)).collect();
        return IrExpr {
            kind: IrExprKind::Call {
                target: CallTarget::Module { module, func, def_id: None },
                args,
                type_args,
            },
            ty,
            span, def_id: None,
        };
    }

    let args: Vec<IrExpr> = args.into_iter().map(|a| rewrite_expr(a)).collect();

    if let Some(inlined) = try_inline_intrinsic(&module, &func, &args, &ty, span) {
        return inlined;
    }

    IrExpr {
        kind: IrExprKind::Call {
            target: CallTarget::Module { module, func, def_id: None },
            args,
            type_args,
        },
        ty,
        span, def_id: None,
    }
}

fn rewrite_expr_call_other(target: CallTarget, args: Vec<IrExpr>, type_args: Vec<Ty>, ty: Ty, span: Option<almide_base::Span>) -> IrExpr {
    let args: Vec<IrExpr> = args.into_iter().map(|a| rewrite_expr(a)).collect();
    let target = match target {
        CallTarget::Method { object, method } => {
            let object = Box::new(rewrite_expr(*object));
            if !method.contains('.') {
                if let Some(module) = resolve_module_from_ty(&object.ty, &method) {
                    let mut call_args = vec![*object];
                    call_args.extend(args);
                    let module_call = IrExpr {
                        kind: IrExprKind::Call {
                            target: CallTarget::Module { module: module.to_string().into(), func: method, def_id: None },
                            args: call_args, type_args,
                        },
                        ty: ty.clone(), span, def_id: None,
                    };
                    return rewrite_expr(module_call);
                }
            }
            if method.contains('.') && !method.ends_with(".encode") && !method.ends_with(".decode") {
                let dot_pos = method.find('.').unwrap();
                let (mod_name, func_name) = (&method[..dot_pos], &method[dot_pos+1..]);
                let mod_sym = almide_base::intern::sym(mod_name);
                let func_sym = almide_base::intern::sym(func_name);
                let is_bundled_inline_rust = INLINE_RUST.with(|s| s.borrow().contains_key(&(mod_sym, func_sym)));
                if !is_bundled_inline_rust {
                        return IrExpr { kind: IrExprKind::Call {
                            target: CallTarget::Method { object, method },
                            args, type_args,
                        }, ty, span, def_id: None };
                    }
                let mut call_args = vec![*object];
                call_args.extend(args);
                let module_call = IrExpr {
                    kind: IrExprKind::Call {
                        target: CallTarget::Module { module: mod_name.into(), func: func_name.into(), def_id: None },
                        args: call_args, type_args,
                    },
                    ty: ty.clone(), span, def_id: None,
                };
                return rewrite_expr(module_call);
            }
            CallTarget::Method { object, method }
        }
        CallTarget::Computed { callee } => CallTarget::Computed {
            callee: Box::new(rewrite_expr(*callee)),
        },
        other => other,
    };
    IrExpr { kind: IrExprKind::Call { target, args, type_args }, ty, span, def_id: None }
}

fn rewrite_expr(expr: IrExpr) -> IrExpr {
    let ty = expr.ty.clone();
    let span = expr.span;
    match expr.kind {
        IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, type_args } => {
            rewrite_expr_call_module(module, func, args, type_args, ty, span)
        }
        IrExprKind::Call { target, args, type_args } => {
            rewrite_expr_call_other(target, args, type_args, ty, span)
        }
        kind => IrExpr { kind, ty, span, def_id: None }
            .map_children(&mut |c| rewrite_expr(c)),
    }
}

include!("pass_stdlib_lowering_ufcs.rs");
