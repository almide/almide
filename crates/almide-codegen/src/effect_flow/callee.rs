use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use almide_ir::visit::{walk_expr, walk_stmt, IrVisitor};
use almide_ir::*;
use almide_lang::types::Ty;
use super::graph::FnIx;
use super::index::Index;

pub(super) type TypedConformer = (Option<String>, Conformer);

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Conformer {
    Scanned { f: FnIx, stdlib: Option<(String, String)> },
    Declared { module: String, func: String },
}

pub(super) struct Callees {
    types: BTreeSet<(Option<&'static str>, Option<String>)>,
    methods: HashMap<String, Vec<(String, FnIx)>>,
    cases: HashMap<String, BTreeSet<String>>,
    declared: HashMap<String, BTreeSet<String>>,
    memo: RefCell<HashMap<String, Vec<TypedConformer>>>,
    keys: Vec<(String, Option<String>, String, FnIx)>,
}

pub(super) fn last(s: &str) -> &str {
    s.rsplit_once('.').map_or(s, |(_, b)| b)
}

struct Types<'t> {
    out: &'t mut BTreeSet<(Option<&'static str>, Option<String>)>,
    nodes: HashSet<*const Ty>,
    aliases: HashSet<String>,
}

impl Types<'_> {
    fn add(&mut self, ty: &Ty) {
        if !self.nodes.insert(ty as *const Ty) {
            return;
        }
        self.record(ty);
        for c in ty.children() {
            self.add(c);
        }
    }

    fn add_expanded(&mut self, ty: &Ty) {
        self.record(ty);
        for c in ty.children() {
            self.add_expanded(c);
        }
    }

    fn record(&mut self, ty: &Ty) {
        if !matches!(ty, Ty::TypeVar(_) | Ty::Unknown) {
            self.out.insert((ty.owning_module(), ty_name(ty)));
        }
        if let Ty::Named(n, _) = ty
            && self.aliases.insert(n.to_string())
            && let Some(t) = super::scan::aliases::target(ty)
        {
            self.add_expanded(&t);
        }
    }
}

impl IrVisitor for Types<'_> {
    fn visit_expr(&mut self, e: &IrExpr) {
        self.add(&e.ty);
        if let IrExprKind::Call { type_args, .. } = &e.kind {
            for t in type_args {
                self.add(t);
            }
        }
        walk_expr(self, e);
    }

    fn visit_stmt(&mut self, s: &IrStmt) {
        if let IrStmtKind::Bind { ty, .. } = &s.kind {
            self.add(ty);
        }
        walk_stmt(self, s);
    }
}

impl Callees {
    pub(super) fn build(program: &IrProgram, ix: &Index<'_>) -> Callees {
        let mut types = BTreeSet::new();
        {
            let mut w = Types { out: &mut types, nodes: HashSet::new(), aliases: HashSet::new() };
            let funcs = program.functions.iter().chain(program.modules.iter().flat_map(|m| m.functions.iter()));
            for f in funcs {
                for p in &f.params {
                    w.add(&p.ty);
                }
                w.add(&f.ret_ty);
                w.visit_expr(&f.body);
            }
            let lets = program.top_lets.iter().chain(program.modules.iter().flat_map(|m| m.top_lets.iter()));
            for l in lets {
                w.add(&l.ty);
                w.visit_expr(&l.value);
            }
        }
        let mut methods: HashMap<String, Vec<(String, FnIx)>> = HashMap::new();
        for (f, info) in ix.fns.iter().enumerate() {
            let Some(func) = info.func else { continue };
            if let Some((ty, m)) = func.name.as_str().rsplit_once('.') {
                methods.entry(m.to_string()).or_default().push((last(ty).to_string(), f));
            }
        }
        let mut cases: HashMap<String, BTreeSet<String>> = HashMap::new();
        let mut declared: HashMap<String, BTreeSet<String>> = HashMap::new();
        let decls = program.type_decls.iter().chain(program.modules.iter().flat_map(|m| m.type_decls.iter()));
        for d in decls {
            let ps = declared.entry(last(d.name.as_str()).to_string()).or_default();
            ps.extend(d.deriving.iter().flatten().map(|p| last(p.as_str()).to_string()));
            if let IrTypeDeclKind::Variant { cases: cs, .. } = &d.kind {
                for c in cs {
                    cases.entry(c.name.to_string()).or_default().insert(last(d.name.as_str()).to_string());
                }
            }
        }
        let keys = ix
            .fns
            .iter()
            .enumerate()
            .filter_map(|(f, info)| {
                let func = info.func?;
                let module = info.table.checked_sub(1).map(|m| program.modules[m].name.to_string());
                Some((info.name.clone(), module, func.name.to_string(), f))
            })
            .collect();
        Callees { types, methods, cases, declared, memo: RefCell::new(HashMap::new()), keys }
    }

    pub(super) fn program_fns(&self, name: &str) -> Vec<FnIx> {
        let dotted = |long: &str, short: &str| {
            long.len() > short.len() && long.ends_with(short) && long.as_bytes()[long.len() - short.len() - 1] == b'.'
        };
        self.keys
            .iter()
            .filter(|(key, module, own, _)| {
                key == name
                    || dotted(key, name)
                    || dotted(name, key)
                    || module.as_deref().is_some_and(|m| name.contains(&format!("{m}.")) && name.replace(&format!("{m}."), "") == *own)
            })
            .map(|(_, _, _, f)| *f)
            .collect()
    }

    pub(super) fn is_constructor(&self, name: &str, ret: &Ty) -> bool {
        let built = match ret {
            Ty::Named(n, _) => last(n.as_str()).to_string(),
            Ty::Variant { name: n, .. } => last(n.as_str()).to_string(),
            _ => return false,
        };
        let case = last(name);
        if case == built {
            return true;
        }
        self.cases.get(case).is_some_and(|tys| tys.contains(&built))
    }

    pub(super) fn conformers(&self, ix: &Index<'_>, table: usize, method: &str, bounds: &[String]) -> Vec<TypedConformer> {
        let memo_key = format!("{method}:{}", bounds.join(","));
        if let Some(c) = self.memo.borrow().get(&memo_key) {
            return c.clone();
        }
        let may_conform = |name: &Option<String>| {
            let Some(n) = name else { return true };
            match self.declared.get(last(n)) {
                Some(ps) if !ps.is_empty() && !bounds.is_empty() => bounds.iter().any(|b| ps.contains(b)),
                _ => true,
            }
        };
        let mut out: BTreeSet<TypedConformer> = BTreeSet::new();
        let public = almide_lang::stdlib_info::requirement_public_name(method);
        for (owner, name) in self.types.iter().filter(|(_, n)| may_conform(n)) {
            let of = name.as_deref().map(|n| last(n).to_string());
            if let Some(module) = owner {
                let func = match name {
                    Some(n) => almide_lang::stdlib_info::requirement_fn_name(n, method),
                    None => method.to_string(),
                };
                let stdlib = Some((module.to_string(), func.clone()));
                match ix.resolve(table, &format!("{module}.{func}")) {
                    Some(f) => {
                        out.insert((of, Conformer::Scanned { f, stdlib }));
                    }
                    None if almide_ir::effect::stdlib_declares(module, &func) => {
                        out.insert((of, Conformer::Declared { module: module.to_string(), func }));
                    }
                    None => {}
                }
                continue;
            }
            let Some(n) = name else { continue };
            let bare = last(n).to_string();
            for (t, f) in self.methods.get(public).into_iter().flatten() {
                if *t == bare {
                    out.insert((Some(bare.clone()), Conformer::Scanned { f: *f, stdlib: None }));
                }
            }
        }
        let out: Vec<TypedConformer> = out.into_iter().collect();
        self.memo.borrow_mut().insert(memo_key, out.clone());
        out
    }
}

pub(super) fn ty_name(ty: &Ty) -> Option<String> {
    Some(match ty {
        Ty::Named(name, _) => name.to_string(),
        Ty::Int => "Int".into(),
        Ty::Float => "Float".into(),
        Ty::Int8 => "Int8".into(),
        Ty::Int16 => "Int16".into(),
        Ty::Int32 => "Int32".into(),
        Ty::Int64 => "Int64".into(),
        Ty::UInt8 => "UInt8".into(),
        Ty::UInt16 => "UInt16".into(),
        Ty::UInt32 => "UInt32".into(),
        Ty::UInt64 => "UInt64".into(),
        Ty::Float32 => "Float32".into(),
        Ty::Float64 => "Float64".into(),
        Ty::String => "String".into(),
        Ty::Bool => "Bool".into(),
        Ty::Bytes => "Bytes".into(),
        Ty::Matrix => "Matrix".into(),
        Ty::Unit => "Unit".into(),
        _ => return None,
    })
}

pub(super) fn bounds_of(tv: &str, func: Option<&IrFunction>) -> Vec<String> {
    func.and_then(|f| f.generics.as_ref())
        .into_iter()
        .flatten()
        .filter(|g| g.name.as_str() == tv)
        .flat_map(|g| g.bounds.iter().flatten().map(|b| last(b.as_str()).to_string()))
        .collect()
}

pub(super) fn dispatch_var<'n>(name: &'n str, func: Option<&IrFunction>) -> Option<(&'n str, &'n str)> {
    let (tv, method) = name.split_once('.')?;
    let generic = func?.generics.iter().flatten().any(|g| g.name.as_str() == tv);
    generic.then_some((tv, method))
}
