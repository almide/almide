use super::Checker;
use crate::ast;
use almide_base::diagnostic::Diagnostic;
use almide_base::intern::{Sym, sym};
use almide_base::span::Span;
use std::collections::{HashMap, HashSet, VecDeque};

use super::builtin_calls::OUTPUT_ABORT_BUILTINS;

#[derive(Clone, Debug)]
pub(crate) enum PurityCallee {
    Builtin(&'static str),
    Stdlib(Sym, Sym),
    User(Sym),
}

#[derive(Clone, Debug, PartialEq)]
struct Site {
    file: Option<String>,
    span: Option<Span>,
}

#[derive(Clone, Debug)]
struct PendingPure {
    key: Sym,
    name: Sym,
    at: Site,
}

#[derive(Default, Debug, Clone)]
pub(crate) struct PurityFacts {
    calls: HashMap<Sym, Vec<(PurityCallee, Site)>>,
    pending: Vec<PendingPure>,
    lambdas: Vec<Sym>,
    declared: HashMap<Sym, (Sym, Site)>,
    passed: Vec<(Sym, Sym, Option<Sym>, PurityCallee, Site)>,
    bindings: HashMap<(Sym, Sym), FnValues>,
    lambda_param_calls: HashMap<Sym, Vec<Sym>>,
    forwards: HashMap<(Sym, Sym), Vec<(Sym, Option<Sym>)>>,
}

#[derive(Clone, Debug, Default)]
struct FnValues {
    fns: Vec<PurityCallee>,
    params: Vec<Sym>,
}

struct Witness {
    sites: Vec<Site>,
    path: Vec<Sym>,
    what: String,
    does: String,
}

impl Checker {
    pub(crate) fn record_purity_call(&mut self, name: &str) {
        if self.env.pure_fns_absent {
            return;
        }
        if self.env.lookup_var(name).is_some() {
            self.record_local_call(name);
            return;
        }
        let callee = match OUTPUT_ABORT_BUILTINS.iter().find(|(b, _)| *b == name) {
            Some((b, _)) => PurityCallee::Builtin(b),
            None => self.purity_callee(name),
        };
        self.record_purity_ref(callee, self.call_span_hint.or(self.current_span));
    }

    pub(crate) fn record_purity_ref(&mut self, callee: PurityCallee, span: Option<Span>) {
        let Some((caller, _)) = &self.current_fn else { return };
        let caller = *caller;
        let site = Site { file: self.source_file.clone(), span };
        for lambda in self.purity.lambdas.clone() {
            self.purity.calls.entry(lambda).or_default().push((callee.clone(), site.clone()));
        }
        self.purity.calls.entry(caller).or_default().push((callee, site));
    }

    pub(crate) fn record_local_call(&mut self, name: &str) {
        if self.env.pure_fns_absent {
            return;
        }
        let Some(v) = self.local_fn_values(name) else { return };
        let span = self.call_span_hint.or(self.current_span);
        for f in v.fns {
            self.record_purity_ref(f, span);
        }
        for p in v.params {
            for lambda in self.purity.lambdas.clone() {
                let calls = self.purity.lambda_param_calls.entry(lambda).or_default();
                if !calls.contains(&p) {
                    calls.push(p);
                }
            }
        }
    }

    fn local_fn_values(&self, name: &str) -> Option<FnValues> {
        let (caller, _) = self.current_fn.as_ref()?;
        let n = sym(name);
        let mut v = self.purity.bindings.get(&(*caller, n)).cloned().unwrap_or_default();
        if self.env.param_vars.contains(&n) && !v.params.contains(&n) {
            v.params.push(n);
        }
        Some(v)
    }

    pub(crate) fn record_purity_binding(&mut self, name: &str, value: &ast::Expr) {
        if self.env.pure_fns_absent {
            return;
        }
        let Some((caller, _)) = self.current_fn.as_ref() else { return };
        let caller = *caller;
        let v = self.fn_values(value);
        if v.fns.is_empty() && v.params.is_empty() {
            return;
        }
        let slot = self.purity.bindings.entry((caller, sym(name))).or_default();
        slot.fns.extend(v.fns);
        for p in v.params {
            if !slot.params.contains(&p) {
                slot.params.push(p);
            }
        }
    }

    fn lambda_key(&self, id: ast::ExprId) -> Option<Sym> {
        let (caller, _) = self.current_fn.as_ref()?;
        Some(sym(&format!("{caller}::<lambda#{}>", id.0)))
    }

    pub(crate) fn enter_purity_lambda(&mut self, id: ast::ExprId) -> bool {
        if self.env.pure_fns_absent {
            return false;
        }
        let Some(key) = self.lambda_key(id) else { return false };
        self.purity.lambdas.push(key);
        true
    }

    pub(crate) fn exit_purity_lambda(&mut self, entered: bool) {
        if entered {
            self.purity.lambdas.pop();
        }
    }

    pub(crate) fn record_purity_args(&mut self, callee: &ast::Expr, receiver: Option<&ast::Expr>, args: &[ast::Expr], named: &[(Sym, ast::Expr)]) {
        if self.env.pure_fns_absent || self.current_fn.is_none() {
            return;
        }
        let name = match &callee.kind {
            ast::ExprKind::Ident { name, .. } if self.env.lookup_var(name).is_none() => name.to_string(),
            ast::ExprKind::Member { object, field } => match &object.kind {
                ast::ExprKind::Ident { name, .. } if self.env.lookup_var(name).is_none() => format!("{name}.{field}"),
                _ => field.to_string(),
            },
            _ => return,
        };
        let PurityCallee::User(key) = self.purity_callee(&name) else { return };
        let caller = self.current_fn.as_ref().map(|(k, _)| *k).expect("checked above");
        let receiver = match &callee.kind {
            ast::ExprKind::Member { object, .. } if !name.contains('.') => Some(&**object),
            _ => receiver,
        };
        let slots: Option<Vec<Sym>> = self.lookup_call_sig(callee).or_else(|| self.env.functions.get(&key).cloned())
            .map(|sig| sig.params.iter().map(|(n, _)| *n).collect());
        let positional = receiver.into_iter().chain(args).enumerate().map(|(i, a)| (slots.as_ref().and_then(|s| s.get(i).copied()), a));
        let all: Vec<(Option<Sym>, &ast::Expr)> = positional.chain(named.iter().map(|(n, a)| (Some(*n), a))).collect();
        for (slot, arg) in all {
            let v = self.fn_values(arg);
            let site = Site { file: self.source_file.clone(), span: arg.span };
            let mut params = v.params.clone();
            for f in &v.fns {
                if let PurityCallee::User(l) = f
                    && let Some(ps) = self.purity.lambda_param_calls.get(l)
                {
                    params.extend(ps.iter().copied());
                }
                self.purity.passed.push((caller, key, slot, f.clone(), site.clone()));
            }
            for p in params {
                let edges = self.purity.forwards.entry((caller, p)).or_default();
                if !edges.contains(&(key, slot)) {
                    edges.push((key, slot));
                }
            }
        }
    }

    fn fn_values(&self, arg: &ast::Expr) -> FnValues {
        let name = match &arg.kind {
            ast::ExprKind::Lambda { .. } => {
                return FnValues { fns: self.lambda_key(arg.id).map(PurityCallee::User).into_iter().collect(), params: Vec::new() };
            }
            ast::ExprKind::Paren { expr } => return self.fn_values(expr),
            ast::ExprKind::Ident { name, .. } if self.env.lookup_var(name).is_some() => {
                return self.local_fn_values(name).unwrap_or_default();
            }
            ast::ExprKind::Ident { name, .. } => name.to_string(),
            ast::ExprKind::Member { object, field } => match &object.kind {
                ast::ExprKind::Ident { name, .. } if self.env.lookup_var(name).is_none() => format!("{name}.{field}"),
                _ => return FnValues::default(),
            },
            _ => return FnValues::default(),
        };
        let f = match OUTPUT_ABORT_BUILTINS.iter().find(|(b, _)| *b == name) {
            Some((b, _)) => PurityCallee::Builtin(b),
            None => self.purity_callee(&name),
        };
        FnValues { fns: vec![f], params: Vec::new() }
    }

    fn pure_targets(&self, callee: Sym, slot: Option<Sym>) -> Vec<(Sym, Vec<Sym>)> {
        let mut out = Vec::new();
        let mut seen: HashSet<(Sym, Option<Sym>)> = HashSet::from([(callee, slot)]);
        let mut queue: VecDeque<(Sym, Option<Sym>, Vec<Sym>)> = VecDeque::from([(callee, slot, Vec::new())]);
        while let Some((f, s, via)) = queue.pop_front() {
            if self.purity.declared.contains_key(&f) {
                out.push((f, via.clone()));
            }
            let mut from: Vec<(&Sym, &Vec<(Sym, Option<Sym>)>)> = self.purity.forwards.iter()
                .filter(|((g, p), _)| *g == f && s.is_none_or(|s| s == *p))
                .map(|((_, p), e)| (p, e))
                .collect();
            from.sort_by(|a, b| a.0.as_str().cmp(b.0.as_str()));
            for (_, edges) in from {
                for (next, next_slot) in edges {
                    if seen.insert((*next, *next_slot)) {
                        let mut v = via.clone();
                        v.push(f);
                        queue.push_back((*next, *next_slot, v));
                    }
                }
            }
        }
        out
    }

    pub(crate) fn purity_callee(&self, name: &str) -> PurityCallee {
        let qualified = self.env.import_table.resolve_direct(name);
        if let Some(key) = self.generic_call_key(name, qualified.as_deref()) {
            return PurityCallee::User(key);
        }
        let full = qualified.unwrap_or_else(|| match name.split_once('.') {
            Some((m, f)) => match self.env.import_table.resolve(m) {
                Some(c) => format!("{}.{}", c.as_str(), f),
                None => name.to_string(),
            },
            None => name.to_string(),
        });
        match full.rsplit_once('.') {
            Some((m, f)) => PurityCallee::Stdlib(sym(m), sym(f)),
            None => PurityCallee::User(sym(&full)),
        }
    }

    pub(crate) fn check_pure_attrs(&mut self, program: &ast::Program) {
        for d in &program.decls {
            let ast::Decl::Fn { name, effect, attrs, extern_attrs, span, .. } = d else { continue };
            let Some(attr) = attrs.iter().find(|a| a.name.as_str() == "pure") else { continue };
            debug_assert!(!self.env.pure_fns_absent, "a @pure fn in a compilation canonicalized as having none");
            let at = Site { file: self.source_file.clone(), span: attr.span.or(*span) };
            let message = if effect.unwrap_or(false) {
                format!("`@pure` fn `{name}` is an `effect fn`")
            } else if !extern_attrs.is_empty() {
                format!("`@pure` cannot be checked on `@extern` fn `{name}`: its body is foreign")
            } else if self.env.inline_rust_fns.contains(&self.fn_decl_key(name)) {
                format!("`@pure` cannot be checked on `@inline_rust` fn `{name}`: its body is foreign")
            } else {
                let key = self.fn_decl_key(name);
                self.purity.declared.insert(key, (*name, at.clone()));
                self.purity.pending.push(PendingPure { key, name: *name, at });
                continue;
            };
            self.diagnostics.push(pure_diagnostic(message, at.span, None, at.file));
        }
        let pending = std::mem::take(&mut self.purity.pending);
        for p in pending {
            match self.purity_witness(p.key) {
                Some(w) if self.report_impure(&p, &w) => {}
                _ => self.purity.pending.push(p),
            }
        }
        let passed = std::mem::take(&mut self.purity.passed);
        for (caller, callee, slot, arg, site) in passed {
            if self.purity.declared.contains_key(&caller) {
                continue;
            }
            let reported = self.pure_targets(callee, slot).into_iter().any(|(target, via)| self.report_impure_argument(target, &via, &arg, &site));
            if !reported {
                self.purity.passed.push((caller, callee, slot, arg, site));
            }
        }
    }

    fn report_impure_argument(&mut self, callee: Sym, via: &[Sym], arg: &PurityCallee, site: &Site) -> bool {
        let Some((name, at)) = self.purity.declared.get(&callee).cloned() else { return false };
        if site.file != self.source_file || site.span.is_none() {
            return false;
        }
        let (passed, what, does) = match self.impure_callee(arg) {
            Some((what, does)) => (format!("`{what}`"), what, does),
            None => {
                let PurityCallee::User(k) = arg else { return false };
                let Some(w) = self.purity_witness(*k) else { return false };
                let passed = if self.purity.calls.contains_key(k) && k.as_str().contains("::<lambda#") {
                    "a lambda".to_string()
                } else {
                    format!("`{k}`")
                };
                (passed, w.what, w.does)
            }
        };
        let named = if at.file == self.source_file {
            format!("`{name}`")
        } else {
            format!("`{name}` ({}:{})", at.file.as_deref().unwrap_or("?"), at.span.map_or(0, |s| s.line))
        };
        let through = if via.is_empty() {
            String::new()
        } else {
            let hops: Vec<String> = via.iter().map(|k| format!("`{k}`")).collect();
            format!(" through {}", hops.join(" → "))
        };
        let message = if passed == format!("`{what}`") {
            format!("`@pure` fn {named} is passed `{what}`{through}, which {does}")
        } else {
            format!("`@pure` fn {named} is passed {passed}{through} that calls `{what}`, which {does}")
        };
        let mut d = super::err(message, PASSED_HINT, "@pure").with_code("E092");
        d.file = self.source_file.clone();
        if let Some(s) = site.span {
            d.line = Some(s.line);
            d.col = Some(s.col);
            d.end_col = Some(s.end_col);
        }
        if at.file == self.source_file
            && let Some(a) = at.span
        {
            d = d.with_secondary(a.line, Some(a.col), "`@pure` declared here".to_string());
        }
        self.diagnostics.push(d);
        true
    }

    fn report_impure(&mut self, p: &PendingPure, w: &Witness) -> bool {
        let here = |s: &&Site| s.file == self.source_file && s.span.is_some();
        let Some(anchor) = w.sites.iter().find(here) else {
            return false;
        };
        let local = p.at.file == self.source_file;
        let named = if local {
            format!("`{}`", p.name)
        } else {
            let line = p.at.span.map_or(0, |s| s.line);
            format!("`{}` ({}:{line})", p.name, p.at.file.as_deref().unwrap_or("?"))
        };
        let message = if w.path.is_empty() {
            format!("`@pure` fn {named} calls `{}`, which {}", w.what, w.does)
        } else {
            let hops: Vec<String> = w.path.iter().map(|k| format!("`{k}`")).collect();
            format!("`@pure` fn {named} reaches `{}` via {}, and `{}` {}", w.what, hops.join(" → "), w.what, w.does)
        };
        let decl = if local { p.at.span } else { None };
        let d = pure_diagnostic(message, anchor.span, decl, self.source_file.clone());
        self.diagnostics.push(d);
        true
    }

    fn purity_witness(&self, root: Sym) -> Option<Witness> {
        let mut seen: HashSet<Sym> = HashSet::from([root]);
        let mut queue: VecDeque<(Sym, Vec<Site>, Vec<Sym>)> = VecDeque::from([(root, Vec::new(), Vec::new())]);
        while let Some((f, sites, path)) = queue.pop_front() {
            for (callee, site) in self.purity.calls.get(&f).into_iter().flatten() {
                let mut chain = sites.clone();
                chain.push(site.clone());
                if let Some((what, does)) = self.impure_callee(callee) {
                    return Some(Witness { sites: chain, path, what, does });
                }
                if let PurityCallee::User(k) = callee
                    && seen.insert(*k)
                {
                    let mut next = path.clone();
                    next.push(*k);
                    queue.push_back((*k, chain, next));
                }
            }
        }
        None
    }

    fn impure_callee(&self, callee: &PurityCallee) -> Option<(String, String)> {
        match callee {
            PurityCallee::Builtin(b) => {
                let does = OUTPUT_ABORT_BUILTINS.iter().find(|(n, _)| n == b).map_or("", |(_, d)| d);
                Some((b.to_string(), does.to_string()))
            }
            PurityCallee::Stdlib(m, f) => {
                let cats = almide_ir::effect::stdlib_call_effect(m.as_str(), f.as_str());
                let names: Vec<&str> = cats.iter().map(|e| e.name()).collect();
                if cats.is_empty() && almide_ir::effect::stdlib_fn_halts(m.as_str(), f.as_str()) {
                    return Some((format!("{m}.{f}"), "ends the program when it fails".to_string()));
                }
                (!cats.is_empty()).then(|| (format!("{m}.{f}"), format!("has the {} effect", names.join(", "))))
            }
            PurityCallee::User(k) if self.env.extern_fns.contains(k) => {
                Some((k.to_string(), "is an `@extern` fn, whose body cannot be checked".to_string()))
            }
            PurityCallee::User(k) if self.env.inline_rust_fns.contains(k) => {
                Some((k.to_string(), "is an `@inline_rust` fn, whose body is Rust text the checker cannot see".to_string()))
            }
            PurityCallee::User(_) => None,
        }
    }
}

const PURE_HINT: &str = "`@pure` promises the empty effect set: no effect category, no output (`println`, \
    `eprintln`) and no `panic` / `assert*`, in the fn and everything it calls. Move that call to a caller, \
    or remove `@pure`.";

const PASSED_HINT: &str = "A function passed to a `@pure` fn runs inside its promise of the empty effect set, \
    so it may not print, abort or carry an effect category. Pass a function without that call (do the output \
    in the caller, around the `@pure` call), or remove `@pure` from the callee.";

fn pure_diagnostic(message: String, at: Option<Span>, decl: Option<Span>, file: Option<String>) -> Diagnostic {
    let mut d = super::err(message, PURE_HINT, "@pure").with_code("E092");
    d.file = file;
    if let Some(s) = at {
        d.line = Some(s.line);
        d.col = Some(s.col);
        d.end_col = Some(s.end_col);
    }
    if let (Some(a), Some(s)) = (decl, at)
        && a != s
    {
        d = d.with_secondary(a.line, Some(a.col), "`@pure` declared here".to_string());
    }
    d
}
