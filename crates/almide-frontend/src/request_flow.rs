use std::collections::{HashMap, HashSet};

use almide_base::intern::Sym;
use almide_base::Span;
use almide_ir::free_vars::collect_pattern_bindings;
use almide_ir::visit::{walk_expr, walk_stmt, IrVisitor};
use almide_ir::*;
use almide_lang::types::Ty;
use almide_lang::types::constructor::TypeConstructorId;

use crate::canonicalize::protocols::{
    builtin_protocol, protocol_closure, DECODE_PROTOCOL, ENCODE_PROTOCOL, PROTOCOL_PARTS, STRICT_DECODE_METHOD,
};

/// The attribute that declares an untrusted-input sink (row 22, C-436).
pub const INPUT_SINK_ATTR: &str = "input_sink";

/// Why the decoded type may not take request data.
#[derive(Debug, Clone, PartialEq)]
pub enum HandDecode {
    /// The type is also written out (`Codec` / `Encode`).
    SentOut { ty: String, proto: &'static str },
    /// A record nested in the decoded type is also written out.
    NestedSentOut { outer: String, field: String, inner: String, proto: &'static str },
    /// A type parameter of `holder`, which is not an input sink.
    Forwarded { tv: String, holder: String },
}

/// One request-data decode the gate refuses.
#[derive(Debug, Clone)]
pub struct HandDecodeViolation {
    /// `name`, or `module.name` in a module.
    pub function: String,
    /// The module the function is declared in (`None`: the entry program).
    pub module: Option<String>,
    /// `HttpRequest → User.decode`, or through a helper
    /// `HttpRequest → parse_user(arg 1) → User.decode`.
    pub path: String,
    /// The decode name (`User.decode`) the data reaches.
    pub decode: String,
    pub why: HandDecode,
    pub site: Option<Span>,
}

#[derive(Debug, Clone)]
struct Hit {
    why: HandDecode,
    decode: String,
    via: Vec<String>,
    site: Option<Span>,
}

#[derive(Debug, Clone, Default)]
struct Summary {
    ret_from: Vec<bool>,
    sink_from: Vec<Option<Hit>>,
}

struct FnEntry<'a> {
    module: Option<&'a str>,
    f: &'a IrFunction,
}

struct TypeInfo<'a> {
    decl: &'a IrTypeDecl,
    module: Option<&'a str>,
    stdlib: bool,
}

struct Cx<'a> {
    fns: Vec<FnEntry<'a>>,
    by_key: HashMap<(Option<String>, String), usize>,
    types: HashMap<String, TypeInfo<'a>>,
    sources: Vec<Ty>,
    decode_methods: Vec<String>,
}

fn last_segment(s: &str) -> &str {
    s.rsplit('.').next().unwrap_or(s)
}

fn has_attr(f: &IrFunction, name: &str) -> bool {
    f.attrs.iter().any(|a| a.name.as_str() == name)
}

impl<'a> Cx<'a> {
    fn is_source(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Named(n, _) => self.sources.iter().any(|s| match s {
                Ty::Named(sn, _) => last_segment(sn.as_str()) == last_segment(n.as_str()),
                _ => false,
            }),
            other => self.sources.iter().any(|s| s == other),
        }
    }

    fn callee(&self, cur: Option<&str>, target: &CallTarget) -> Option<usize> {
        let key = |m: Option<&str>, n: &str| (m.map(str::to_string), n.to_string());
        match target {
            CallTarget::Named { name } => {
                let name = name.as_str();
                self.by_key.get(&key(cur, name))
                    .or_else(|| self.by_key.get(&key(None, name)))
                    .or_else(|| name.rsplit_once('.').and_then(|(m, n)| self.by_key.get(&key(Some(m), n))))
                    .copied()
            }
            CallTarget::Module { module, func, .. } => self.by_key.get(&key(Some(module.as_str()), func.as_str())).copied(),
            _ => None,
        }
    }

    fn type_info(&self, name: &str, ctx: Option<&str>) -> Option<&TypeInfo<'a>> {
        self.types.get(name).or_else(|| {
            let m = ctx.filter(|_| !name.contains('.'))?;
            self.types.get(&format!("{m}.{name}"))
        })
    }

    fn type_key(&self, name: &str, ctx: Option<&str>) -> Option<String> {
        let info = self.type_info(name, ctx)?;
        let bare = last_segment(info.decl.name.as_str());
        Some(match info.module {
            Some(m) => format!("{m}.{bare}"),
            None => bare.to_string(),
        })
    }

    fn sent_out_as(&self, name: &str) -> Option<&'static str> {
        let declared: Vec<Sym> = self.type_info(name, None)?.decl.deriving.clone().unwrap_or_default();
        if !declared.iter().any(|p| protocol_closure(p.as_str()).contains(&ENCODE_PROTOCOL)) {
            return None;
        }
        Some(PROTOCOL_PARTS.iter()
            .find(|(c, parts)| parts.contains(&ENCODE_PROTOCOL) && declared.iter().any(|d| d.as_str() == *c))
            .map(|(c, _)| *c)
            .unwrap_or(ENCODE_PROTOCOL))
    }

    fn nested_sent_out(&self, outer: &str, seen: &mut HashSet<String>) -> Option<HandDecode> {
        if !seen.insert(outer.to_string()) {
            return None;
        }
        let info = self.type_info(outer, None)?;
        let ctx = info.module;
        let fields: Vec<(String, &Ty)> = match &info.decl.kind {
            IrTypeDeclKind::Record { fields } => fields.iter().map(|f| (f.name.to_string(), &f.ty)).collect(),
            IrTypeDeclKind::Variant { cases, .. } => cases.iter().flat_map(|c| match &c.kind {
                IrVariantKind::Unit => Vec::new(),
                IrVariantKind::Tuple { fields } => fields.iter().enumerate()
                    .map(|(i, t)| (format!("{}.{}", c.name, i), t)).collect(),
                IrVariantKind::Record { fields } => fields.iter()
                    .map(|f| (format!("{}.{}", c.name, f.name), &f.ty)).collect(),
            }).collect(),
            IrTypeDeclKind::Alias { .. } => return None,
        };
        for (field, fty) in fields {
            let mut leaves = Vec::new();
            leaf_nominals(fty, &mut leaves);
            for leaf in leaves {
                let Some(leaf) = self.type_key(leaf.as_str(), ctx) else { continue };
                let leaf = leaf.as_str();
                if leaf == outer {
                    continue;
                }
                let Some(li) = self.type_info(leaf, None) else { continue };
                if li.stdlib {
                    continue;
                }
                if let Some(proto) = self.sent_out_as(leaf) {
                    return Some(HandDecode::NestedSentOut {
                        outer: last_segment(outer).to_string(), field, inner: last_segment(leaf).to_string(), proto,
                    });
                }
                if let Some(found) = self.nested_sent_out(leaf, seen) {
                    return Some(found);
                }
            }
        }
        None
    }

    fn sink(&self, name: &str, holder: &FnEntry<'a>, ret: &Ty) -> Option<HandDecode> {
        let (ty, method) = name.rsplit_once('.')?;
        if !self.decode_methods.iter().any(|m| m == method) {
            return None;
        }
        let bare = last_segment(ty);
        let is_type_param = holder.f.generics.as_ref()
            .is_some_and(|gs| gs.iter().any(|g| g.name.as_str() == bare));
        if is_type_param {
            return Some(HandDecode::Forwarded { tv: bare.to_string(), holder: qualified(holder) });
        }
        let decoded = match ret {
            Ty::Applied(TypeConstructorId::Result, args) if !args.is_empty() => &args[0],
            other => other,
        };
        let Ty::Named(decoded, _) = decoded else { return None };
        let key = self.type_key(decoded.as_str(), holder.module)?;
        let info = self.type_info(&key, None)?;
        if info.stdlib {
            return None;
        }
        if let Some(proto) = self.sent_out_as(&key) {
            return Some(HandDecode::SentOut { ty: bare.to_string(), proto });
        }
        self.nested_sent_out(&key, &mut HashSet::new())
    }
}

fn qualified(e: &FnEntry<'_>) -> String {
    match e.module {
        Some(m) => format!("{}.{}", m, e.f.name),
        None => e.f.name.to_string(),
    }
}

fn leaf_nominals(ty: &Ty, out: &mut Vec<Sym>) {
    match ty {
        Ty::Named(n, args) => {
            out.push(*n);
            for a in args { leaf_nominals(a, out); }
        }
        Ty::Variant { name, .. } => out.push(*name),
        Ty::Applied(_, args) | Ty::Tuple(args) => for a in args { leaf_nominals(a, out); },
        Ty::Record { fields } | Ty::OpenRecord { fields } => for (_, t) in fields { leaf_nominals(t, out); },
        _ => {}
    }
}

struct Walk<'c, 'a> {
    cx: &'c Cx<'a>,
    summaries: &'c [Summary],
    entry: &'c FnEntry<'a>,
    source_mode: bool,
    tainted: HashSet<VarId>,
    changed: bool,
    hits: Vec<Hit>,
}

impl<'c, 'a> Walk<'c, 'a> {
    fn mark(&mut self, v: VarId) {
        if self.tainted.insert(v) {
            self.changed = true;
        }
    }

    fn any(&self, es: &[IrExpr]) -> bool {
        es.iter().any(|e| self.taint(e))
    }

    fn taint(&self, e: &IrExpr) -> bool {
        if self.source_mode && self.cx.is_source(&e.ty) {
            return true;
        }
        match &e.kind {
            IrExprKind::Var { id } => self.tainted.contains(id),
            IrExprKind::Call { target, args, .. } | IrExprKind::TailCall { target, args } => {
                if let Some(ix) = self.cx.callee(self.entry.module, target) {
                    let s = &self.summaries[ix];
                    return args.iter().enumerate().any(|(i, a)| s.ret_from.get(i).copied().unwrap_or(false) && self.taint(a));
                }
                let object = match target {
                    CallTarget::Method { object, .. } => self.taint(object),
                    CallTarget::Computed { callee } => self.taint(callee),
                    _ => false,
                };
                object || self.any(args)
            }
            IrExprKind::Block { expr, .. } => expr.as_deref().is_some_and(|t| self.taint(t)),
            IrExprKind::If { then, else_, .. } => self.taint(then) || self.taint(else_),
            IrExprKind::Match { arms, .. } => arms.iter().any(|a| self.taint(&a.body)),
            IrExprKind::ForIn { .. } | IrExprKind::While { .. } => false,
            IrExprKind::Lambda { body, .. } => self.taint(body),
            _ => {
                let mut any = AnyChild { w: self, found: false };
                walk_expr(&mut any, e);
                any.found
            }
        }
    }

    fn mark_pattern(&mut self, p: &IrPattern) {
        let mut bound = HashSet::new();
        collect_pattern_bindings(p, &mut bound);
        for v in bound {
            self.mark(v);
        }
    }

    fn mark_lambda_params(&mut self, e: &IrExpr) {
        if let IrExprKind::Lambda { params, .. } = &e.kind {
            for (v, _) in params {
                self.mark(*v);
            }
        }
    }

    fn call(&mut self, target: &CallTarget, args: &[IrExpr], ret: &Ty, site: Option<Span>) {
        let (cx, summaries) = (self.cx, self.summaries);
        if let CallTarget::Named { name } = target
            && let Some(why) = cx.sink(name.as_str(), self.entry, ret)
        {
            if self.any(args) {
                self.hits.push(Hit { why, decode: name.to_string(), via: Vec::new(), site });
            }
            return;
        }
        if let Some(ix) = cx.callee(self.entry.module, target) {
            let s = &summaries[ix];
            let callee = qualified(&cx.fns[ix]);
            let mut found = Vec::new();
            for (i, a) in args.iter().enumerate() {
                if let Some(Some(hit)) = s.sink_from.get(i)
                    && self.taint(a)
                {
                    let mut via = vec![format!("{}(arg {})", callee, i + 1)];
                    via.extend(hit.via.iter().cloned());
                    found.push(Hit { why: hit.why.clone(), decode: hit.decode.clone(), via, site });
                }
            }
            self.hits.extend(found);
            return;
        }
        let tainted_in = self.any(args) || match target {
            CallTarget::Method { object, .. } => self.taint(object),
            CallTarget::Computed { callee } => self.taint(callee),
            _ => false,
        };
        if tainted_in {
            for a in args {
                self.mark_lambda_params(a);
            }
        }
    }

    fn solve(&mut self, body: &IrExpr) {
        loop {
            self.changed = false;
            self.hits.clear();
            self.visit_expr(body);
            if !self.changed {
                break;
            }
        }
    }
}

struct AnyChild<'w, 'c, 'a> {
    w: &'w Walk<'c, 'a>,
    found: bool,
}

impl IrVisitor for AnyChild<'_, '_, '_> {
    fn visit_expr(&mut self, e: &IrExpr) {
        if !self.found && self.w.taint(e) {
            self.found = true;
        }
    }
    fn visit_stmt(&mut self, s: &IrStmt) {
        walk_stmt(self, s);
    }
}

impl IrVisitor for Walk<'_, '_> {
    fn visit_expr(&mut self, e: &IrExpr) {
        match &e.kind {
            IrExprKind::Match { subject, arms } => {
                if self.taint(subject) {
                    for a in arms {
                        self.mark_pattern(&a.pattern);
                    }
                }
            }
            IrExprKind::ForIn { var, var_tuple, iterable, .. } => {
                if self.taint(iterable) {
                    self.mark(*var);
                    for v in var_tuple.iter().flatten() {
                        self.mark(*v);
                    }
                }
            }
            IrExprKind::IterChain { source, steps, collector, .. } => {
                if self.taint(source) {
                    for st in steps {
                        if let Some(l) = st.lambda() {
                            self.mark_lambda_params(l);
                        }
                    }
                    if let Some(l) = collector.lambda() {
                        self.mark_lambda_params(l);
                    }
                }
            }
            IrExprKind::Call { target, args, .. } | IrExprKind::TailCall { target, args } => {
                self.call(target, args, &e.ty, e.span);
            }
            _ => {}
        }
        walk_expr(self, e);
    }

    fn visit_stmt(&mut self, s: &IrStmt) {
        match &s.kind {
            IrStmtKind::Bind { var, value, .. } | IrStmtKind::Assign { var, value } => {
                if self.taint(value) {
                    self.mark(*var);
                }
            }
            IrStmtKind::BindDestructure { pattern, value } => {
                if self.taint(value) {
                    self.mark_pattern(pattern);
                }
            }
            IrStmtKind::FieldAssign { target, value, .. }
            | IrStmtKind::IndexAssign { target, value, .. }
            | IrStmtKind::MapInsert { target, value, .. }
                if self.taint(value) =>
            {
                self.mark(*target);
            }
            _ => {}
        }
        walk_stmt(self, s);
    }
}

struct NamesDecode<'d> {
    methods: &'d [String],
    found: bool,
}

impl IrVisitor for NamesDecode<'_> {
    fn visit_expr(&mut self, e: &IrExpr) {
        if self.found {
            return;
        }
        if let IrExprKind::Call { target: CallTarget::Named { name }, .. } = &e.kind
            && name.as_str().rsplit_once('.').is_some_and(|(_, m)| self.methods.iter().any(|d| d == m))
        {
            self.found = true;
            return;
        }
        walk_expr(self, e);
    }
    fn visit_stmt(&mut self, s: &IrStmt) {
        walk_stmt(self, s);
    }
}

struct ModulesCalled(HashSet<String>);

impl IrVisitor for ModulesCalled {
    fn visit_expr(&mut self, e: &IrExpr) {
        if let IrExprKind::Call { target: CallTarget::Module { module, .. }, .. } = &e.kind {
            self.0.insert(module.to_string());
        }
        walk_expr(self, e);
    }
    fn visit_stmt(&mut self, s: &IrStmt) {
        walk_stmt(self, s);
    }
}

/// Every hand decode of request data into a type that may not take it.
/// Empty under the negative control `ALMIDE_CONTROL_ADMIT_HAND_DECODE`.
pub fn hand_decode_violations(program: &IrProgram) -> Vec<HandDecodeViolation> {
    if almide_base::env::flag("ALMIDE_CONTROL_ADMIT_HAND_DECODE") {
        return Vec::new();
    }
    let decode_methods = decode_method_names();
    let fns = judged_fns(program);
    let mut names = NamesDecode { methods: &decode_methods, found: false };
    for e in &fns {
        names.visit_expr(&e.f.body);
    }
    if !names.found {
        return Vec::new();
    }
    let sources = source_types(program, &fns);
    if sources.is_empty() {
        return Vec::new();
    }
    let types = type_table(program);
    let by_key = fn_keys(&fns);
    let cx = Cx { fns, by_key, types, sources, decode_methods };
    let summaries = solve_summaries(&cx);
    judge(&cx, &summaries)
}

fn decode_method_names() -> Vec<String> {
    let mut decode_methods: Vec<String> = builtin_protocol(DECODE_PROTOCOL)
        .map(|p| p.method_names())
        .unwrap_or_default();
    if !decode_methods.iter().any(|m| m == STRICT_DECODE_METHOD) {
        decode_methods.push(STRICT_DECODE_METHOD.to_string());
    }
    decode_methods
}

fn judged_fns(program: &IrProgram) -> Vec<FnEntry<'_>> {
    let entry = program.functions.iter().map(|f| FnEntry { module: None, f });
    let modules = program
        .modules
        .iter()
        .filter(|m| !almide_lang::stdlib_info::is_bundled_module(m.name.as_str()))
        .flat_map(|m| m.functions.iter().map(move |f| FnEntry { module: Some(m.name.as_str()), f }));
    entry.chain(modules).collect()
}

fn source_types(program: &IrProgram, fns: &[FnEntry<'_>]) -> Vec<Ty> {
    let mut reached: HashSet<String> = program.used_stdlib_modules.iter().cloned().collect();
    reached.extend(program.modules.iter().map(|m| m.name.to_string()));
    let mut called = ModulesCalled(HashSet::new());
    for e in fns {
        called.visit_expr(&e.f.body);
    }
    reached.extend(called.0);
    let mut reached: Vec<String> = reached.into_iter().collect();
    reached.sort();
    let mut sources: Vec<Ty> = Vec::new();
    for t in reached.iter().flat_map(|m| crate::bundled_sigs::input_sink_param_types(m)) {
        if !sources.contains(&t) {
            sources.push(t);
        }
    }
    sources
}

fn type_table(program: &IrProgram) -> HashMap<String, TypeInfo<'_>> {
    let mut types: HashMap<String, TypeInfo<'_>> = HashMap::new();
    for d in &program.type_decls {
        types.entry(d.name.to_string()).or_insert(TypeInfo { decl: d, module: None, stdlib: false });
    }
    for m in &program.modules {
        let stdlib = almide_lang::stdlib_info::is_bundled_module(m.name.as_str());
        for d in &m.type_decls {
            types.entry(format!("{}.{}", m.name, last_segment(d.name.as_str())))
                .or_insert(TypeInfo { decl: d, module: Some(m.name.as_str()), stdlib });
        }
    }
    types
}

fn fn_keys(fns: &[FnEntry<'_>]) -> HashMap<(Option<String>, String), usize> {
    let mut by_key = HashMap::new();
    for (i, e) in fns.iter().enumerate() {
        by_key.entry((e.module.map(str::to_string), e.f.name.to_string())).or_insert(i);
        if let Some(m) = e.module {
            by_key.entry((Some(m.to_string()), last_segment(e.f.name.as_str()).to_string())).or_insert(i);
        }
    }
    by_key
}

fn judged(e: &FnEntry<'_>) -> bool {
    !has_attr(e.f, INPUT_SINK_ATTR)
}

fn solve_summaries(cx: &Cx<'_>) -> Vec<Summary> {
    let mut summaries: Vec<Summary> = cx
        .fns
        .iter()
        .map(|e| Summary { ret_from: vec![false; e.f.params.len()], sink_from: vec![None; e.f.params.len()] })
        .collect();
    loop {
        if !summarize_once(cx, &mut summaries) {
            break;
        }
    }
    summaries
}

fn summarize_once(cx: &Cx<'_>, summaries: &mut [Summary]) -> bool {
    let mut grew = false;
    for (ix, e) in cx.fns.iter().enumerate().filter(|(_, e)| judged(e)) {
        for (pi, p) in e.f.params.iter().enumerate() {
            let mut w = Walk {
                cx, summaries: &*summaries, entry: e, source_mode: false,
                tainted: HashSet::from([p.var]), changed: false, hits: Vec::new(),
            };
            w.solve(&e.f.body);
            let ret = w.taint(&e.f.body);
            let hit = w.hits.into_iter().next();
            let s = &mut summaries[ix];
            if ret && !s.ret_from[pi] {
                s.ret_from[pi] = true;
                grew = true;
            }
            if hit.is_some() && s.sink_from[pi].is_none() {
                s.sink_from[pi] = hit;
                grew = true;
            }
        }
    }
    grew
}

fn judge(cx: &Cx<'_>, summaries: &[Summary]) -> Vec<HandDecodeViolation> {
    let mut out = Vec::new();
    let mut seen: HashSet<(String, usize, usize)> = HashSet::new();
    for e in cx.fns.iter().filter(|e| judged(e)) {
        let mut w = Walk {
            cx, summaries, entry: e, source_mode: true,
            tainted: HashSet::new(), changed: false, hits: Vec::new(),
        };
        w.solve(&e.f.body);
        for hit in w.hits {
            let function = qualified(e);
            let key = (function.clone(), hit.site.map_or(0, |s| s.line), hit.site.map_or(0, |s| s.col));
            if !seen.insert(key) {
                continue;
            }
            let source = cx.sources.first().map(|t| t.display()).unwrap_or_default();
            let mut path = vec![source];
            path.extend(hit.via.iter().cloned());
            path.push(hit.decode.clone());
            out.push(HandDecodeViolation {
                function,
                module: e.module.map(str::to_string),
                path: path.join(" → "),
                decode: hit.decode,
                why: hit.why,
                site: hit.site,
            });
        }
    }
    out.sort_by(|a, b| a.function.cmp(&b.function));
    out
}
