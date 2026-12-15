use std::collections::HashMap;

use almide_base::intern::{sym, Sym};
use almide_ir::{IrProgram, IrTypeDecl, IrTypeDeclKind, IrVariantKind};
use almide_lang::types::Ty;

use crate::value::{Value, VariantPayload};
use crate::Interpreter;

fn f32_leaf(f: f64) -> f64 {
    let g = f as f32;
    if !g.is_finite() {
        return g as f64;
    }
    format!("{g}").parse::<f64>().unwrap_or(g as f64)
}

fn u64_leaf(n: i64) -> Option<Value> {
    (n < 0).then(|| Value::Variant {
        ty: Some(sym("UInt64")),
        ctor: sym(&(n as u64).to_string()),
        payload: VariantPayload::Unit,
    })
}

fn subst(ty: &Ty, env: &HashMap<Sym, Ty>) -> Ty {
    match ty {
        Ty::TypeVar(n) if env.contains_key(n) => env[n].clone(),
        Ty::Named(n, a) if a.is_empty() && env.contains_key(n) => env[n].clone(),
        _ => ty.map_children(&|c| subst(c, env)),
    }
}

fn arg(ty: &Ty, i: usize) -> Option<&Ty> {
    match ty {
        Ty::Applied(_, args) => args.get(i),
        _ => None,
    }
}

fn decl_named(program: &IrProgram, name: Sym) -> Option<&IrTypeDecl> {
    program
        .type_decls
        .iter()
        .chain(program.modules.iter().flat_map(|m| m.type_decls.iter()))
        .find(|d| d.name == name)
}

fn instance_env(decl: &IrTypeDecl, args: &[Ty]) -> HashMap<Sym, Ty> {
    match &decl.generics {
        Some(ps) if ps.len() == args.len() => ps.iter().map(|p| p.name).zip(args.iter().cloned()).collect(),
        _ => HashMap::new(),
    }
}

fn mentions(program: &IrProgram, ty: &Ty, depth: u32, is_leaf: &dyn Fn(&Ty) -> bool) -> bool {
    if depth > 8 {
        return false;
    }
    if is_leaf(ty) {
        return true;
    }
    let deeper = |t: &Ty| mentions(program, t, depth + 1, is_leaf);
    match ty {
        Ty::Applied(_, args) => args.iter().any(deeper),
        Ty::Tuple(ts) => ts.iter().any(deeper),
        Ty::Record { fields } | Ty::OpenRecord { fields } => fields.iter().any(|(_, t)| deeper(t)),
        Ty::Named(n, args) => {
            args.iter().any(deeper)
                || match decl_named(program, *n).map(|d| &d.kind) {
                    Some(IrTypeDeclKind::Record { fields }) => fields.iter().any(|f| deeper(&f.ty)),
                    Some(IrTypeDeclKind::Variant { cases, .. }) => cases.iter().any(|c| match &c.kind {
                        IrVariantKind::Unit => false,
                        IrVariantKind::Tuple { fields } => fields.iter().any(deeper),
                        IrVariantKind::Record { fields } => fields.iter().any(|f| deeper(&f.ty)),
                    }),
                    Some(IrTypeDeclKind::Alias { target }) => deeper(target),
                    None => false,
                }
        }
        _ => false,
    }
}

type Leaf<'l> = &'l mut dyn FnMut(&Value, &Ty) -> Option<Value>;

fn display_view(program: &IrProgram, v: &Value, ty: &Ty, leaf: Leaf<'_>) -> Value {
    if let Some(view) = leaf(v, ty) {
        return view;
    }
    match (v, ty) {
        (Value::List(xs), Ty::Applied(..)) | (Value::Set(xs), Ty::Applied(..)) => {
            let Some(t) = arg(ty, 0) else { return v.clone() };
            let out: Vec<Value> = xs.iter().map(|x| display_view(program, x, t, leaf)).collect();
            if matches!(v, Value::Set(_)) {
                Value::Set(out.into())
            } else {
                Value::List(out.into())
            }
        }
        (Value::Option(Some(x)), Ty::Applied(..)) => match arg(ty, 0) {
            Some(t) => Value::Option(Some(Box::new(display_view(program, x, t, leaf)))),
            None => v.clone(),
        },
        (Value::Result(r), Ty::Applied(..)) => match r {
            Ok(x) => match arg(ty, 0) {
                Some(t) => Value::Result(Ok(Box::new(display_view(program, x, t, leaf)))),
                None => v.clone(),
            },
            Err(x) => match arg(ty, 1) {
                Some(t) => Value::Result(Err(Box::new(display_view(program, x, t, leaf)))),
                None => v.clone(),
            },
        },
        (Value::Map(kvs), Ty::Applied(..)) => match (arg(ty, 0), arg(ty, 1)) {
            (Some(kt), Some(vt)) => Value::Map(
                kvs.iter()
                    .map(|(k, x)| (display_view(program, k, kt, leaf), display_view(program, x, vt, leaf)))
                    .collect::<Vec<_>>()
                    .into(),
            ),
            _ => v.clone(),
        },
        (Value::Tuple(xs), Ty::Tuple(ts)) if xs.len() == ts.len() => Value::Tuple(
            xs.iter().zip(ts).map(|(x, t)| display_view(program, x, t, leaf)).collect::<Vec<_>>().into(),
        ),
        (Value::Record { name, fields }, Ty::Record { fields: fts } | Ty::OpenRecord { fields: fts }) => Value::Record {
            name: *name,
            fields: view_fields(program, fields, |n| fts.iter().find(|(f, _)| *f == n).map(|(_, t)| t.clone()), leaf),
        },
        (Value::Record { name, fields }, Ty::Named(n, args)) => match decl_named(program, *n) {
            Some(d @ IrTypeDecl { kind: IrTypeDeclKind::Record { fields: decl }, .. }) => {
                let env = instance_env(d, args);
                Value::Record {
                    name: *name,
                    fields: view_fields(
                        program,
                        fields,
                        |f| decl.iter().find(|d| d.name == f).map(|d| subst(&d.ty, &env)),
                        leaf,
                    ),
                }
            }
            _ => v.clone(),
        },
        (Value::Variant { ty: vty, ctor, payload }, Ty::Named(n, args)) => {
            let Some(d @ IrTypeDecl { kind: IrTypeDeclKind::Variant { cases, .. }, .. }) = decl_named(program, *n)
            else {
                return v.clone();
            };
            let env = instance_env(d, args);
            let Some(case) = cases.iter().find(|c| c.name == *ctor) else { return v.clone() };
            let payload = match (payload, &case.kind) {
                (VariantPayload::Tuple(xs), IrVariantKind::Tuple { fields }) if xs.len() == fields.len() => {
                    VariantPayload::Tuple(
                        xs.iter().zip(fields).map(|(x, t)| display_view(program, x, &subst(t, &env), leaf)).collect(),
                    )
                }
                (VariantPayload::Record(fs), IrVariantKind::Record { fields }) => VariantPayload::Record(
                    fs.iter()
                        .map(|(f, x)| match fields.iter().find(|d| d.name == *f) {
                            Some(d) => (*f, display_view(program, x, &subst(&d.ty, &env), leaf)),
                            None => (*f, x.clone()),
                        })
                        .collect(),
                ),
                (p, _) => p.clone(),
            };
            Value::Variant { ty: *vty, ctor: *ctor, payload }
        }
        _ => v.clone(),
    }
}

fn view_fields(
    program: &IrProgram,
    fields: &std::rc::Rc<Vec<(Sym, Value)>>,
    field_ty: impl Fn(Sym) -> Option<Ty>,
    leaf: Leaf<'_>,
) -> std::rc::Rc<Vec<(Sym, Value)>> {
    fields
        .iter()
        .map(|(n, x)| match field_ty(*n) {
            Some(t) => (*n, display_view(program, x, &t, leaf)),
            None => (*n, x.clone()),
        })
        .collect::<Vec<_>>()
        .into()
}

fn sized_leaf(v: &Value, ty: &Ty) -> Option<Value> {
    match (v, ty) {
        (Value::Float(f), Ty::Float32) => Some(Value::Float(f32_leaf(*f))),
        (Value::Int(n), Ty::UInt64) => Some(u64_leaf(*n).unwrap_or_else(|| v.clone())),
        _ => None,
    }
}

fn declared_repr_of(program: &IrProgram, ty: &Ty) -> Option<String> {
    let Ty::Named(n, args) = ty else { return None };
    if !args.is_empty() || decl_named(program, *n).is_some() {
        return None;
    }
    almide_lang::stdlib_info::runtime_backed_repr_surface(n.as_str())
}

impl Interpreter<'_> {
    pub(crate) fn mentions_sized_display(&self, ty: &Ty, depth: u32) -> bool {
        mentions(self.program, ty, depth, &|t| matches!(t, Ty::Float32 | Ty::UInt64))
    }

    pub(crate) fn sized_display_view(&self, v: &Value, ty: &Ty) -> Value {
        display_view(self.program, v, ty, &mut sized_leaf)
    }

    pub(crate) fn mentions_declared_repr(&self, ty: &Ty) -> bool {
        let program = self.program;
        mentions(program, ty, 0, &|t| declared_repr_of(program, t).is_some())
    }

    pub(crate) fn declared_repr_view(&mut self, v: &Value, ty: &Ty) -> Result<Value, crate::Flow> {
        let program = self.program;
        let mut failed: Option<crate::Flow> = None;
        let mut leaf = |x: &Value, t: &Ty| -> Option<Value> {
            let surface = declared_repr_of(program, t)?;
            if failed.is_some() {
                return Some(x.clone());
            }
            let (m, f) = surface.split_once('.')?;
            match self.dispatch_module_resolved(sym(m), sym(f), vec![x.clone()]) {
                crate::Flow::Value(Value::Str(s)) => Some(Value::Variant {
                    ty: Some(*n_of(t)?),
                    ctor: sym(&s),
                    payload: VariantPayload::Unit,
                }),
                crate::Flow::Value(_) => {
                    failed = Some(crate::Flow::Unsupported(format!("{surface} answered a non-String")));
                    Some(x.clone())
                }
                other => {
                    failed = Some(other);
                    Some(x.clone())
                }
            }
        };
        let out = display_view(program, v, ty, &mut leaf);
        match failed {
            Some(flow) => Err(flow),
            None => Ok(out),
        }
    }
}

fn n_of(ty: &Ty) -> Option<&Sym> {
    match ty {
        Ty::Named(n, _) => Some(n),
        _ => None,
    }
}
