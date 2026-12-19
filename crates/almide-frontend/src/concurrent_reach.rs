use std::collections::{HashMap, HashSet};

use almide_base::intern::{sym, Sym};
use almide_lang::ast::{self, Decl, Expr, ExprKind, Pattern, PlaceStep, Program, Span, Stmt};

#[path = "concurrent_reach_closed.rs"]
mod closed;
pub use closed::ClosureFinding;
#[path = "concurrent_reach_shape.rs"]
mod shape;
pub use shape::may_have_sites;
#[path = "concurrent_reach_escape.rs"]
mod escape;
pub(crate) use escape::EscapeFinding;

fn fan_surface(op: &str) -> String {
    match op {
        "__any_block" => "fan.any".to_string(),
        o => format!("fan.{o}"),
    }
}

/// What kind of concurrent slot a site sits in; decides the diagnostic's
/// wording. `surface` is the stdlib spelling the writer used (`fan.map`,
/// `http.route`, or `fan` for the plain block).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SlotKind {
    /// A `fan { … }` arm (or an arm of a block-form fan head).
    FanBlock { surface: String },
    /// A fn-valued argument of a `fan.<op>(…)` call.
    FanCallback { surface: String },
    /// An `http` handler or middleware slot. `closed`: the slot's
    /// declaration marks it `@instance_closed` (E095, the app of
    /// `http.serve`): its argument may read no local of the fn it is
    /// written in.
    Handler { surface: String, closed: bool },
}

/// One step of a witness path: a top-level fn the reach went through.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hop {
    pub fn_name: String,
    pub module: Option<Sym>,
    pub line: Option<usize>,
}

/// Why a site (or a fn body) reaches a `var`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Witness {
    pub var: Sym,
    /// The module declaring the var (None = the program under analysis).
    pub var_module: Option<Sym>,
    /// The fns the reach went through, outermost first.
    pub path: Vec<Hop>,
    /// True when some statement may write the var (an assignment target, or
    /// passed as a call argument, which a `mut` parameter could write). A
    /// var nothing writes is fixed mechanically by declaring it `let`.
    pub maybe_assigned: bool,
}

/// The cross-module facts of one top-level fn.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FnSummary {
    /// Inferred concurrent slots: (parameter index, the slot it flows into).
    pub slots: Vec<(usize, SlotKind)>,
    /// Some when the fn's body, as a body in `X`, reaches a `var`.
    pub reach: Option<Witness>,
}

/// module name → fn name → summary.
pub type Summaries = HashMap<Sym, HashMap<Sym, FnSummary>>;

/// A site that reaches a `var`.
#[derive(Clone, Debug)]
pub struct Finding {
    pub kind: SlotKind,
    /// The user fn the site is an argument of, when the slot was inferred
    /// through a wrapper (`serve_on(8080, h)`).
    pub wrapper: Option<String>,
    pub span: Option<Span>,
    pub witness: Witness,
}

/// What the analysis needs to know about the program's surroundings.
pub struct World<'a> {
    /// This program's module name (None = the entry program).
    pub module: Option<Sym>,
    /// alias → canonical module (the program's import table).
    pub aliases: &'a HashMap<Sym, Sym>,
    /// selectively imported bare name → canonical module.
    pub direct: &'a HashMap<Sym, Sym>,
    /// Facts about other user modules.
    pub ext: &'a Summaries,
    /// Whether an argument expression is fn-valued, from the checker's types.
    /// None when the type is not known (the module pre-pass runs before
    /// inference); the syntactic fallback decides then.
    pub arg_is_fn: &'a dyn Fn(&Expr) -> Option<bool>,
    /// Whether a declared parameter type is fn-valued.
    pub type_is_fn: &'a dyn Fn(&ast::TypeExpr) -> bool,
}

#[derive(Clone, Copy)]
enum Bind<'a> {
    Var { body: u32 },
    Let { body: u32, init: &'a Expr },
    Param { index: Option<usize>, fn_typed: bool, lam: Option<u32> },
}

type Scope<'a> = Vec<(Sym, Bind<'a>)>;

fn lookup<'s, 'a>(scope: &'s Scope<'a>, name: Sym) -> Option<&'s Bind<'a>> {
    scope.iter().rev().find(|(n, _)| *n == name).map(|(_, b)| b)
}

struct TopFn<'a> {
    params: &'a [ast::Param],
    body: &'a Expr,
    line: Option<usize>,
    attrs: &'a [ast::Attribute],
}

#[derive(Clone, Copy)]
enum Mode {
    Discover,
    Reach { body: u32, live: bool },
    Closed { base: usize },
}

pub struct Analyzer<'a> {
    w: World<'a>,
    top_vars: HashSet<Sym>,
    top_lets: HashMap<Sym, &'a Expr>,
    fns: HashMap<Sym, TopFn<'a>>,
    /// Names written somewhere in the program (see `Witness::maybe_assigned`),
    /// collected on the first witness: most programs never build one (#3340).
    written: std::cell::OnceCell<HashSet<Sym>>,
    prog: &'a Program,
    /// Inferred slots of this program's fns.
    pub slots: HashMap<Sym, Vec<(usize, SlotKind)>>,
    /// Inferred slots of this program's lambdas, by expression id (#4903).
    lam_slots: HashMap<u32, Vec<(usize, SlotKind)>>,
    /// Uses of a fn with a concurrent slot other than as a direct callee
    /// (#4903): each hides the slot from E008, so each is refused.
    escape_findings: Vec<EscapeFinding>,
    fn_memo: HashMap<Sym, Option<Witness>>,
    in_progress: HashSet<Sym>,
    next_body: u32,
    /// The top-level fn whose body discovery is in.
    current_fn: Option<Sym>,
    /// Discovery records findings only on its final round.
    record: bool,
    slots_changed: bool,
    findings: Vec<Finding>,
    /// Reach accumulator for the site being walked.
    reached: Vec<Witness>,
    visited_inits: HashSet<u32>,
    reported: HashSet<(Sym, Option<Sym>)>,
    /// Some fn of this program is named `Type.method` (see `method_fn`).
    has_dotted_fns: bool,
    /// The cheap syntactic pre-scan (`Shape`), taken once in `new`.
    shape: Shape,
    /// Apps passed to `http.serve` that read a local (ADR-0020 §5.2).
    closure_findings: Vec<closed::ClosureFinding>,
    /// The free locals of the app being walked in `Mode::Closed`.
    closure_hits: Vec<(Sym, Option<Span>)>,
}

#[derive(Clone, Copy, Default)]
struct Shape {
    may_have_sites: bool,
    may_reach: bool,
}

impl<'a> Analyzer<'a> {
    pub fn new(prog: &'a Program, w: World<'a>) -> Self {
        let mut a = Analyzer {
            w,
            top_vars: HashSet::new(),
            top_lets: HashMap::new(),
            fns: HashMap::new(),
            written: std::cell::OnceCell::new(),
            prog,
            slots: HashMap::new(),
            lam_slots: HashMap::new(),
            escape_findings: Vec::new(),
            fn_memo: HashMap::new(),
            in_progress: HashSet::new(),
            next_body: 1,
            current_fn: None,
            record: false,
            slots_changed: false,
            findings: Vec::new(),
            reached: Vec::new(),
            visited_inits: HashSet::new(),
            reported: HashSet::new(),
            has_dotted_fns: false,
            shape: Shape::default(),
            closure_findings: Vec::new(),
            closure_hits: Vec::new(),
        };
        for d in &prog.decls {
            match d {
                Decl::TopLet { name, mutable: true, .. } => {
                    a.top_vars.insert(*name);
                }
                Decl::TopLet { name, value, .. } => {
                    a.top_lets.insert(*name, value);
                }
                Decl::Fn { name, params, body: Some(body), span, attrs, .. } => {
                    a.fns.insert(*name, TopFn { params, body, line: span.map(|s| s.line), attrs });
                }
                _ => {}
            }
        }
        for (name, f) in &a.fns {
            let declared = declared_slots_of(f.attrs, f.params);
            if !declared.is_empty() {
                let kind = SlotKind::FanCallback { surface: name.to_string() };
                a.slots.insert(*name, declared.into_iter().map(|i| (i, kind.clone())).collect());
            }
        }
        a.has_dotted_fns = a.fns.keys().any(|k| k.as_str().contains('.'));
        a.shape = a.scan_shape(prog);
        a
    }

    pub(crate) fn run(mut self, prog: &'a Program) -> (Vec<Finding>, Vec<ClosureFinding>, Vec<EscapeFinding>) {
        if !self.shape.may_have_sites {
            return (self.findings, self.closure_findings, self.escape_findings);
        }
        self.infer_slots(prog);
        self.record = true;
        self.discover_program(prog);
        (self.findings, self.closure_findings, self.escape_findings)
    }

    /// Slot inference only (§3.1), to a fixpoint.
    pub fn infer_slots(&mut self, prog: &'a Program) {
        if !self.shape.may_have_sites {
            return;
        }
        let saved = self.record;
        self.record = false;
        for _ in 0..=self.fns.len() {
            self.slots_changed = false;
            self.discover_program(prog);
            if !self.slots_changed {
                break;
            }
        }
        self.record = saved;
    }

    /// The cross-module summary of every fn of this program.
    pub fn summaries(&mut self) -> HashMap<Sym, FnSummary> {
        let names: Vec<Sym> = self.fns.keys().copied().collect();
        let mut out: HashMap<Sym, FnSummary> = names
            .into_iter()
            .map(|n| {
                let reach = if self.shape.may_reach { self.fn_reach(n) } else { None };
                let slots = self.slots.get(&n).cloned().unwrap_or_default();
                (n, FnSummary { slots, reach })
            })
            .collect();
        let lets: Vec<(Sym, &'a Expr)> = self.top_lets.iter().map(|(n, e)| (*n, *e)).collect();
        for (n, init) in lets {
            if out.contains_key(&n) {
                continue;
            }
            let s = self.top_let_summary(init);
            if s != FnSummary::default() {
                out.insert(n, s);
            }
        }
        out
    }

    fn discover_program(&mut self, prog: &'a Program) {
        for d in &prog.decls {
            let mut scope: Scope<'a> = Vec::new();
            match d {
                Decl::Fn { name, params, body: Some(body), .. } => {
                    self.current_fn = Some(*name);
                    for (i, p) in params.iter().enumerate() {
                        let fn_typed = (self.w.type_is_fn)(&p.ty);
                        scope.push((p.name, Bind::Param { index: Some(i), fn_typed, lam: None }));
                    }
                    self.walk(body, &mut scope, Mode::Discover);
                }
                Decl::TopLet { value, .. } => {
                    self.current_fn = None;
                    self.walk_unchecked(value, &mut scope, Mode::Discover);
                }
                Decl::Test { body, .. } => {
                    self.current_fn = None;
                    self.walk(body, &mut scope, Mode::Discover);
                }
                _ => {}
            }
        }
        self.current_fn = None;
    }

    fn fresh_body(&mut self) -> u32 {
        self.next_body += 1;
        self.next_body
    }

    fn module_of_alias(&self, alias: Sym) -> Option<Sym> {
        self.w.aliases.get(&alias).copied()
    }

    fn is_user_module(&self, m: Sym) -> bool {
        self.w.ext.contains_key(&m) || !almide_lang::stdlib_info::is_stdlib_module(m.as_str())
    }

    fn member_path(e: &Expr) -> Option<String> {
        match &e.kind {
            ExprKind::Ident { name } => Some(name.to_string()),
            ExprKind::Member { object, field } => Self::member_path(object).map(|p| format!("{p}.{field}")),
            _ => None,
        }
    }

    fn resolve_callee(&self, callee: &Expr, scope: &Scope<'a>) -> Callee {
        self.resolve_callee_at(callee, scope, 0)
    }

    fn resolve_callee_at(&self, callee: &Expr, scope: &Scope<'a>, depth: u32) -> Callee {
        if depth > 8 {
            return Callee::Unknown;
        }
        match &callee.kind {
            ExprKind::Paren { expr } => self.resolve_callee_at(expr, scope, depth + 1),
            ExprKind::Lambda { .. } => Callee::Lambda(callee.id.0),
            ExprKind::Ident { name } => self.resolve_ident_callee(*name, scope, depth),
            ExprKind::Member { object, field } => self.resolve_member_callee(object, *field, scope),
            _ => Callee::Unknown,
        }
    }

    fn resolve_ident_callee(&self, name: Sym, scope: &Scope<'a>, depth: u32) -> Callee {
        if let Some(b) = lookup(scope, name) {
            match b {
                Bind::Let { init, .. } => self.resolve_alias(init, scope, depth + 1),
                _ => Callee::Value,
            }
        } else if self.fns.contains_key(&name) {
            Callee::Local(name)
        } else if let Some(init) = self.top_lets.get(&name).copied() {
            self.resolve_alias(init, &Vec::new(), depth + 1)
        } else if let Some(m) = self.w.direct.get(&name) {
            self.module_callee(*m, name)
        } else {
            Callee::Unknown
        }
    }

    fn resolve_member_callee(&self, object: &Expr, field: Sym, scope: &Scope<'a>) -> Callee {
        if let ExprKind::Ident { name } = &object.kind {
            if lookup(scope, *name).is_none() && !self.fns.contains_key(name) {
                if name.as_str() == "fan" {
                    return Callee::Fan(field);
                }
                if let Some(m) = self.module_of_alias(*name) {
                    return self.module_callee(m, field);
                }
                if almide_lang::stdlib_info::is_stdlib_module(name.as_str()) {
                    return Callee::Stdlib(*name, field);
                }
            }
        }
        if let Some(path) = Self::member_path(object) {
            if let Some(m) = self.module_of_alias(sym(&path)) {
                return self.module_callee(m, field);
            }
        }
        match self.method_fn(field) {
            Some(f) => Callee::Ufcs(f),
            None => match stdlib_method_module(field.as_str()) {
                Some(m) => Callee::StdlibMethod(sym(m), field),
                None => Callee::Method,
            },
        }
    }

    fn resolve_alias(&self, init: &Expr, scope: &Scope<'a>, depth: u32) -> Callee {
        let c = match &peel_paren(init).kind {
            ExprKind::Member { object, field } => self.module_member(object, *field, scope).unwrap_or(Callee::Value),
            _ => self.resolve_callee_at(init, scope, depth),
        };
        match c {
            Callee::Unknown | Callee::Method | Callee::Ufcs(_) => Callee::Value,
            c => c,
        }
    }

    fn method_fn(&self, field: Sym) -> Option<Sym> {
        if self.fns.contains_key(&field) {
            return Some(field);
        }
        if !self.has_dotted_fns {
            return None;
        }
        let suffix = format!(".{field}");
        let mut hits = self.fns.keys().filter(|k| k.as_str().ends_with(&suffix));
        hits.next().copied()
    }

    fn module_callee(&self, m: Sym, f: Sym) -> Callee {
        if m.as_str() == "fan" {
            Callee::Fan(f)
        } else if self.is_user_module(m) && self.w.module != Some(m) {
            Callee::Ext(m, f)
        } else if self.w.module == Some(m) && self.fns.contains_key(&f) {
            Callee::Local(f)
        } else {
            Callee::Stdlib(m, f)
        }
    }

    fn call_slots(&self, callee: &Callee, args: &[&'a Expr], scope: &Scope<'a>) -> Vec<(usize, SlotKind)> {
        match callee {
            Callee::Fan(op) => {
                let surface = fan_surface(op.as_str());
                (0..args.len())
                    .filter(|&i| self.is_fn_valued(args[i], scope))
                    .map(|i| (i, SlotKind::FanCallback { surface: surface.clone() }))
                    .collect()
            }
            Callee::Stdlib(m, f) | Callee::StdlibMethod(m, f) => {
                let declared = stdlib_declared_slots(m.as_str(), f.as_str());
                if declared.is_empty() {
                    return Vec::new();
                }
                let closed = stdlib_closed_slots(m.as_str(), f.as_str());
                let surface = format!("{m}.{f}");
                declared
                    .into_iter()
                    .map(|i| {
                        let kind = if closed.contains(&i) {
                            SlotKind::Handler { surface: surface.clone(), closed: true }
                        } else if m.as_str() == "http" {
                            SlotKind::Handler { surface: surface.clone(), closed: false }
                        } else {
                            SlotKind::FanCallback { surface: surface.clone() }
                        };
                        (i, kind)
                    })
                    .collect()
            }
            Callee::Local(f) | Callee::Ufcs(f) => self.slots.get(f).cloned().unwrap_or_default(),
            Callee::Lambda(id) => self.lam_slots.get(id).cloned().unwrap_or_default(),
            Callee::Ext(m, f) => self
                .w
                .ext
                .get(m)
                .and_then(|fs| fs.get(f))
                .map(|s| s.slots.clone())
                .unwrap_or_default(),
            _ => Vec::new(),
        }
    }

    fn is_fn_valued(&self, e: &Expr, scope: &Scope<'a>) -> bool {
        if let Some(b) = (self.w.arg_is_fn)(e) {
            return b;
        }
        self.looks_fn_valued(e, scope, 0)
    }

    fn looks_fn_valued(&self, e: &Expr, scope: &Scope<'a>, depth: u32) -> bool {
        if depth > 8 {
            return false;
        }
        match &e.kind {
            ExprKind::Lambda { .. } => true,
            ExprKind::Paren { expr } => self.looks_fn_valued(expr, scope, depth + 1),
            ExprKind::List { elements } => elements.iter().any(|x| self.looks_fn_valued(x, scope, depth + 1)),
            ExprKind::Ident { name } => match lookup(scope, *name) {
                Some(Bind::Param { fn_typed, .. }) => *fn_typed,
                Some(Bind::Let { init, .. }) => self.looks_fn_valued(init, scope, depth + 1),
                Some(Bind::Var { .. }) => false,
                None => self.fns.contains_key(name) || self.w.direct.contains_key(name),
            },
            ExprKind::Member { object, .. } => Self::member_path(object)
                .and_then(|p| self.module_of_alias(sym(&p)))
                .is_some(),
            _ => false,
        }
    }

    fn folds(&self, callee: &Callee, index: usize) -> bool {
        match callee {
            Callee::Stdlib(m, f) | Callee::StdlibMethod(m, f) => {
                !matches!(m.as_str(), "fan" | "http")
                    && !stdlib_declared_slots(m.as_str(), f.as_str()).contains(&index)
            }
            Callee::Method => true,
            _ => false,
        }
    }

    fn walk(&mut self, e: &'a Expr, scope: &mut Scope<'a>, mode: Mode) {
        if matches!(mode, Mode::Discover) && self.record {
            self.check_escape(e, scope);
        }
        self.walk_unchecked(e, scope, mode);
    }

    fn walk_unchecked(&mut self, e: &'a Expr, scope: &mut Scope<'a>, mode: Mode) {
        match &e.kind {
            ExprKind::Paren { expr } => self.walk_unchecked(expr, scope, mode),
            _ => self.walk_kind(e, scope, mode),
        }
    }

    fn walk_kind(&mut self, e: &'a Expr, scope: &mut Scope<'a>, mode: Mode) {
        match &e.kind {
            ExprKind::Ident { name } | ExprKind::TypeName { name } => self.name_ref(*name, e.span, scope, mode),
            ExprKind::Lambda { .. } => self.lambda(e, scope, mode, false),
            ExprKind::Call { callee, args, named_args, .. } => {
                let args: Vec<&'a Expr> = args.iter().chain(named_args.iter().map(|(_, a)| a)).collect();
                self.call(callee, &args, scope, mode);
            }
            ExprKind::Pipe { left, right } => match &pipe_call(right).kind {
                ExprKind::Call { callee, args, named_args, .. } => {
                    let args: Vec<&'a Expr> = std::iter::once(&**left)
                        .chain(args.iter())
                        .chain(named_args.iter().map(|(_, a)| a))
                        .collect();
                    self.call(callee, &args, scope, mode);
                }
                _ => {
                    let args = [&**left];
                    self.call(right, &args, scope, mode);
                }
            },
            ExprKind::Block { stmts, expr } => self.block(stmts, expr.as_deref(), scope, mode),
            ExprKind::Match { subject, arms } => {
                self.walk(subject, scope, mode);
                for arm in arms {
                    let mark = scope.len();
                    let body = mode_body(mode);
                    for n in pattern_binders(&arm.pattern) {
                        scope.push((n, Bind::Let { body, init: subject }));
                    }
                    if let Some(g) = &arm.guard {
                        self.walk(g, scope, mode);
                    }
                    self.walk(&arm.body, scope, mode);
                    scope.truncate(mark);
                }
            }
            ExprKind::ForIn { var, var_tuple, iterable, body } => {
                self.walk(iterable, scope, mode);
                let mark = scope.len();
                let b = mode_body(mode);
                scope.push((*var, Bind::Let { body: b, init: iterable }));
                for n in var_tuple.iter().flatten() {
                    scope.push((*n, Bind::Let { body: b, init: iterable }));
                }
                self.stmts(body, scope, mode);
                scope.truncate(mark);
            }
            ExprKind::While { cond, body } => {
                self.walk(cond, scope, mode);
                let mark = scope.len();
                self.stmts(body, scope, mode);
                scope.truncate(mark);
            }
            ExprKind::IfLet { name, scrutinee, then, else_ } => {
                self.walk(scrutinee, scope, mode);
                let mark = scope.len();
                scope.push((*name, Bind::Let { body: mode_body(mode), init: scrutinee }));
                self.walk(then, scope, mode);
                scope.truncate(mark);
                self.walk(else_, scope, mode);
            }
            ExprKind::Fan { exprs, .. } => self.fan_arms(exprs.iter(), "fan", scope, mode),
            ExprKind::FanSettle { arms } => self.fan_arms(arms.iter(), "fan.settle", scope, mode),
            ExprKind::FanRace { budget, arms } => {
                if let Some(b) = budget {
                    self.walk(b, scope, mode);
                }
                self.fan_arms(arms.iter(), "fan.min", scope, mode);
            }
            ExprKind::FanBounded { budget, body } => {
                self.walk(budget, scope, mode);
                self.fan_arms(std::iter::once(&**body), "fan.bounded", scope, mode);
            }
            ExprKind::FanTimeout { deadline, body } => {
                self.walk(deadline, scope, mode);
                self.fan_arms(std::iter::once(&**body), "fan.timeout", scope, mode);
            }
            ExprKind::FanRaceMap { budget, list, mapper } => {
                if let Some(b) = budget {
                    self.walk(b, scope, mode);
                }
                self.walk(list, scope, mode);
                let kind = SlotKind::FanCallback { surface: "fan.min".to_string() };
                self.site(mapper, kind, None, scope, mode);
            }
            ExprKind::Member { object, field } => {
                if let ExprKind::Ident { name } = &object.kind {
                    if lookup(scope, *name).is_none() {
                        if let Some(m) = self.module_of_alias(*name) {
                            if let Callee::Ext(m, f) = self.module_callee(m, *field) {
                                self.ext_ref(m, f, mode);
                                return;
                            }
                        }
                    }
                }
                self.walk(object, scope, mode);
            }
            ExprKind::Scoped { body: x, .. }
            | ExprKind::TupleIndex { object: x, .. }
            | ExprKind::Unary { operand: x, .. }
            | ExprKind::Try { expr: x }
            | ExprKind::Unwrap { expr: x }
            | ExprKind::ToOption { expr: x }
            | ExprKind::Paren { expr: x }
            | ExprKind::Some { expr: x }
            | ExprKind::Ok { expr: x }
            | ExprKind::Err { expr: x }
            | ExprKind::OptionalChain { expr: x, .. }
            | ExprKind::TypeAscription { expr: x, .. } => self.walk(x, scope, mode),
            ExprKind::Binary { left: a, right: b, .. }
            | ExprKind::Compose { left: a, right: b }
            | ExprKind::UnwrapOr { expr: a, fallback: b }
            | ExprKind::IndexAccess { object: a, index: b }
            | ExprKind::Range { start: a, end: b, .. } => {
                self.walk(a, scope, mode);
                self.walk(b, scope, mode);
            }
            ExprKind::If { cond, then, else_ } => {
                self.walk(cond, scope, mode);
                self.walk(then, scope, mode);
                self.walk(else_, scope, mode);
            }
            ExprKind::List { elements } | ExprKind::Tuple { elements } => {
                for x in elements {
                    self.walk(x, scope, mode);
                }
            }
            ExprKind::MapLiteral { entries } => {
                for (k, v) in entries {
                    self.walk(k, scope, mode);
                    self.walk(v, scope, mode);
                }
            }
            ExprKind::Record { fields, .. } => {
                for f in fields {
                    self.walk(&f.value, scope, mode);
                }
            }
            ExprKind::SpreadRecord { base, fields } => {
                self.walk(base, scope, mode);
                for f in fields {
                    self.walk(&f.value, scope, mode);
                }
            }
            ExprKind::InterpolatedString { parts, .. } => {
                for p in parts {
                    if let ast::StringPart::Expr { expr } = p {
                        self.walk(expr, scope, mode);
                    }
                }
            }
            ExprKind::Int { .. }
            | ExprKind::Float { .. }
            | ExprKind::String { .. }
            | ExprKind::Bool { .. }
            | ExprKind::EmptyMap
            | ExprKind::Hole
            | ExprKind::Todo { .. }
            | ExprKind::Break
            | ExprKind::Continue
            | ExprKind::Placeholder
            | ExprKind::Unit
            | ExprKind::None
            | ExprKind::Error => {}
        }
    }

    fn block(&mut self, stmts: &'a [Stmt], tail: Option<&'a Expr>, scope: &mut Scope<'a>, mode: Mode) {
        let mark = scope.len();
        self.stmts(stmts, scope, mode);
        if let Some(t) = tail {
            self.walk(t, scope, mode);
        }
        scope.truncate(mark);
    }

    fn stmts(&mut self, stmts: &'a [Stmt], scope: &mut Scope<'a>, mode: Mode) {
        let body = mode_body(mode);
        for s in stmts {
            match s {
                Stmt::Let { name, value, .. } => {
                    self.walk_unchecked(value, scope, mode);
                    scope.push((*name, Bind::Let { body, init: value }));
                }
                Stmt::Var { name, value, .. } => {
                    self.walk(value, scope, mode);
                    scope.push((*name, Bind::Var { body }));
                }
                Stmt::LetDestructure { pattern, value, .. } => {
                    self.walk(value, scope, mode);
                    for n in pattern_binders(pattern) {
                        scope.push((n, Bind::Let { body, init: value }));
                    }
                }
                Stmt::GuardLet { name, scrutinee, else_, mutable, fail, .. } => {
                    self.walk(scrutinee, scope, mode);
                    let mark = scope.len();
                    for n in fail.iter().flat_map(pattern_binders) {
                        scope.push((n, Bind::Let { body, init: scrutinee }));
                    }
                    self.walk(else_, scope, mode);
                    scope.truncate(mark);
                    if *mutable {
                        scope.push((*name, Bind::Var { body }));
                    } else {
                        scope.push((*name, Bind::Let { body, init: scrutinee }));
                    }
                }
                Stmt::Assign { name, value, span } => {
                    self.name_ref(*name, *span, scope, mode);
                    self.walk(value, scope, mode);
                }
                Stmt::IndexAssign { target, path, index, value, span } => {
                    self.name_ref(*target, *span, scope, mode);
                    for e in path.iter().filter_map(PlaceStep::index) {
                        self.walk(e, scope, mode);
                    }
                    self.walk(index, scope, mode);
                    self.walk(value, scope, mode);
                }
                Stmt::FieldAssign { target, path, value, span, .. } => {
                    self.name_ref(*target, *span, scope, mode);
                    for e in path.iter().filter_map(PlaceStep::index) {
                        self.walk(e, scope, mode);
                    }
                    self.walk(value, scope, mode);
                }
                Stmt::Guard { cond, else_, .. } => {
                    self.walk(cond, scope, mode);
                    self.walk(else_, scope, mode);
                }
                Stmt::Expr { expr, .. } => self.walk(expr, scope, mode),
                Stmt::Comment { .. } | Stmt::Error { .. } => {}
            }
        }
    }

    fn lambda(&mut self, lam: &'a Expr, scope: &mut Scope<'a>, mode: Mode, folded: bool) {
        let ExprKind::Lambda { params, body } = &lam.kind else { return };
        let id = lam.id.0;
        let mark = scope.len();
        for (i, p) in params.iter().enumerate() {
            scope.push((p.name, Bind::Param { index: Some(i), fn_typed: false, lam: Some(id) }));
            for n in p.tuple_names.iter().flatten() {
                scope.push((*n, Bind::Param { index: None, fn_typed: false, lam: Some(id) }));
            }
        }
        let inner = match mode {
            Mode::Reach { body: b, live } if folded => Mode::Reach { body: b, live },
            Mode::Reach { .. } => Mode::Reach { body: self.fresh_body(), live: true },
            Mode::Discover | Mode::Closed { .. } => mode,
        };
        self.walk(body, scope, inner);
        scope.truncate(mark);
    }

    fn call(&mut self, callee: &'a Expr, args: &[&'a Expr], scope: &mut Scope<'a>, mode: Mode) {
        let resolved = self.resolve_callee(callee, scope);
        let with_receiver: Vec<&'a Expr>;
        let args = match (&resolved, &peel_paren(callee).kind) {
            (Callee::Ufcs(_) | Callee::StdlibMethod(..), ExprKind::Member { object, .. }) => {
                with_receiver = std::iter::once(&**object).chain(args.iter().copied()).collect();
                &with_receiver[..]
            }
            _ => args,
        };
        match &peel_paren(callee).kind {
            ExprKind::Member { object, .. } => {
                if matches!(resolved, Callee::Ext(..)) {
                    if let Callee::Ext(m, f) = resolved {
                        self.ext_ref(m, f, mode);
                    }
                } else if matches!(resolved, Callee::Ufcs(_)) {
                    if let Callee::Ufcs(f) = resolved {
                        self.name_ref(f, callee.span, scope, mode);
                    }
                } else if !matches!(resolved, Callee::Fan(_) | Callee::Stdlib(..) | Callee::StdlibMethod(..)) {
                    self.walk(object, scope, mode);
                }
            }
            _ => self.walk_unchecked(callee, scope, mode),
        }
        let slots = match mode {
            Mode::Discover => self.call_slots(&resolved, args, scope),
            Mode::Reach { .. } | Mode::Closed { .. } => Vec::new(),
        };
        let wrapper = match &resolved {
            Callee::Local(f) | Callee::Ufcs(f) | Callee::Ext(_, f) => Some(f.to_string()),
            _ => None,
        };
        for (i, a) in args.iter().enumerate() {
            if let Some((_, kind)) = slots.iter().find(|(j, _)| *j == i) {
                self.site(a, kind.clone(), wrapper.clone(), scope, mode);
                continue;
            }
            match (&a.kind, self.folds(&resolved, i)) {
                (ExprKind::Lambda { .. }, true) => {
                    if matches!(mode, Mode::Discover) && self.record {
                        self.check_escape(a, scope);
                    }
                    self.lambda(a, scope, mode, true)
                }
                _ => self.walk(a, scope, mode),
            }
        }
    }

    fn fan_arms(&mut self, arms: impl Iterator<Item = &'a Expr>, surface: &str, scope: &mut Scope<'a>, mode: Mode) {
        for arm in arms {
            let kind = SlotKind::FanBlock { surface: surface.to_string() };
            self.site(arm, kind, None, scope, mode);
        }
    }

    fn site(&mut self, e: &'a Expr, kind: SlotKind, wrapper: Option<String>, scope: &mut Scope<'a>, mode: Mode) {
        match mode {
            Mode::Reach { .. } => {
                let inner = Mode::Reach { body: self.fresh_body(), live: true };
                self.walk(e, scope, inner);
            }
            Mode::Closed { .. } => self.walk(e, scope, mode),
            Mode::Discover => {
                if let Some((lam, index)) = self.flows_from_param(e, scope, 0) {
                    match lam {
                        Some(id) => self.add_lam_slot(id, index, kind),
                        None => {
                            if let Some(f) = self.current_fn {
                                self.add_slot(f, index, kind);
                            }
                        }
                    }
                } else if self.record {
                    self.check_served_app(e, &kind, wrapper.as_deref(), scope);
                    self.check_site(e, kind, wrapper, scope);
                }
                self.walk(e, scope, Mode::Discover);
            }
        }
    }

    fn flows_from_param(&self, e: &'a Expr, scope: &Scope<'a>, depth: u32) -> Option<(Option<u32>, usize)> {
        if depth > 8 {
            return None;
        }
        match &e.kind {
            ExprKind::Paren { expr } => self.flows_from_param(expr, scope, depth + 1),
            ExprKind::Ident { name } => match lookup(scope, *name)? {
                Bind::Param { index: Some(i), lam, .. } => Some((*lam, *i)),
                Bind::Let { init, .. } => self.flows_from_param(init, scope, depth + 1),
                _ => None,
            },
            _ => None,
        }
    }

    fn add_slot(&mut self, f: Sym, index: usize, kind: SlotKind) {
        let entry = self.slots.entry(f).or_default();
        if !entry.iter().any(|(i, _)| *i == index) {
            entry.push((index, kind));
            self.slots_changed = true;
        }
    }

    fn add_lam_slot(&mut self, id: u32, index: usize, kind: SlotKind) {
        let entry = self.lam_slots.entry(id).or_default();
        if !entry.iter().any(|(i, _)| *i == index) {
            entry.push((index, kind));
            self.slots_changed = true;
        }
    }

    fn check_site(&mut self, e: &'a Expr, kind: SlotKind, wrapper: Option<String>, scope: &mut Scope<'a>) {
        let saved = std::mem::take(&mut self.reached);
        self.visited_inits.clear();
        let body = self.fresh_body();
        self.walk(e, scope, Mode::Reach { body, live: true });
        let reached = std::mem::replace(&mut self.reached, saved);
        for w in reached {
            if self.reported.insert((w.var, w.var_module)) {
                self.findings.push(Finding { kind: kind.clone(), wrapper: wrapper.clone(), span: e.span, witness: w });
            }
        }
    }

    fn name_ref(&mut self, name: Sym, span: Option<Span>, scope: &mut Scope<'a>, mode: Mode) {
        if let Mode::Closed { base } = mode {
            self.closed_ref(name, span, scope, base);
            return;
        }
        let Mode::Reach { body, live } = mode else { return };
        match lookup(scope, name).copied() {
            Some(Bind::Var { body: owner }) => {
                if live && owner != body {
                    let w = self.witness(name, None);
                    self.reached.push(w);
                }
            }
            Some(Bind::Let { body: owner, init }) => {
                if owner != body && self.visited_inits.insert(init.id.0) {
                    self.walk(init, scope, Mode::Reach { body: owner, live: false });
                }
            }
            Some(Bind::Param { .. }) => {}
            None => self.top_ref(name, scope, live),
        }
    }

    fn top_ref(&mut self, name: Sym, scope: &mut Scope<'a>, live: bool) {
        if self.top_vars.contains(&name) {
            if live {
                let w = self.witness(name, None);
                self.reached.push(w);
            }
        } else if let Some(init) = self.top_lets.get(&name).copied() {
            if self.visited_inits.insert(init.id.0) {
                let mut fresh: Scope<'a> = Vec::new();
                let body = self.fresh_body();
                self.walk(init, &mut fresh, Mode::Reach { body, live: false });
            }
        } else if self.fns.contains_key(&name) {
            if let Some(mut w) = self.fn_reach(name) {
                let line = self.fns.get(&name).and_then(|f| f.line);
                w.path.insert(0, Hop { fn_name: name.to_string(), module: None, line });
                self.reached.push(w);
            }
        } else if let Some(m) = self.w.direct.get(&name).copied() {
            if self.is_user_module(m) {
                self.ext_ref(m, name, Mode::Reach { body: 0, live });
            }
        }
        let _ = scope;
    }

    fn ext_ref(&mut self, m: Sym, f: Sym, mode: Mode) {
        if !matches!(mode, Mode::Reach { .. }) {
            return;
        }
        if let Some(w) = self.w.ext.get(&m).and_then(|fs| fs.get(&f)).and_then(|s| s.reach.clone()) {
            let mut w = w;
            if w.var_module.is_none() {
                w.var_module = Some(m);
            }
            for hop in w.path.iter_mut() {
                if hop.module.is_none() {
                    hop.module = Some(m);
                }
            }
            w.path.insert(0, Hop { fn_name: format!("{m}.{f}"), module: Some(m), line: None });
            self.reached.push(w);
        }
    }

    fn fn_reach(&mut self, name: Sym) -> Option<Witness> {
        if let Some(r) = self.fn_memo.get(&name) {
            return r.clone();
        }
        if !self.in_progress.insert(name) {
            return None;
        }
        let saved = std::mem::take(&mut self.reached);
        let saved_inits = std::mem::take(&mut self.visited_inits);
        let (params, body) = match self.fns.get(&name) {
            Some(f) => (f.params, f.body),
            None => {
                self.in_progress.remove(&name);
                return None;
            }
        };
        let mut scope: Scope<'a> = params
            .iter()
            .map(|p| (p.name, Bind::Param { index: None, fn_typed: (self.w.type_is_fn)(&p.ty), lam: None }))
            .collect();
        let b = self.fresh_body();
        self.walk(body, &mut scope, Mode::Reach { body: b, live: true });
        let found = std::mem::replace(&mut self.reached, saved);
        self.visited_inits = saved_inits;
        self.in_progress.remove(&name);
        let r = found.into_iter().next();
        self.fn_memo.insert(name, r.clone());
        r
    }

    fn witness(&self, var: Sym, var_module: Option<Sym>) -> Witness {
        let written = self.written.get_or_init(|| {
            let mut out = HashSet::new();
            for d in &self.prog.decls {
                match d {
                    Decl::TopLet { value, .. } => collect_written(value, &mut out),
                    Decl::Fn { body: Some(body), .. } | Decl::Test { body, .. } => collect_written(body, &mut out),
                    _ => {}
                }
            }
            out
        });
        Witness { var, var_module, path: Vec::new(), maybe_assigned: written.contains(&var) }
    }
}

#[derive(Clone, Copy)]
enum Callee {
    Fan(Sym),
    Stdlib(Sym, Sym),
    Local(Sym),
    Ufcs(Sym),
    Lambda(u32),
    Ext(Sym, Sym),
    StdlibMethod(Sym, Sym),
    Method,
    Value,
    Unknown,
}

fn peel_paren(e: &Expr) -> &Expr {
    match &e.kind {
        ExprKind::Paren { expr } => peel_paren(expr),
        _ => e,
    }
}

fn pipe_call(right: &Expr) -> &Expr {
    match &right.kind {
        ExprKind::Unwrap { expr } | ExprKind::Try { expr } | ExprKind::ToOption { expr }
            if matches!(expr.kind, ExprKind::Call { .. }) =>
        {
            expr
        }
        _ => right,
    }
}

fn mode_body(mode: Mode) -> u32 {
    match mode {
        Mode::Reach { body, .. } => body,
        Mode::Discover | Mode::Closed { .. } => 0,
    }
}

pub(crate) fn pattern_binders(p: &Pattern) -> Vec<Sym> {
    let mut out = Vec::new();
    fn go(p: &Pattern, out: &mut Vec<Sym>) {
        match p {
            Pattern::Ident { name } => out.push(*name),
            Pattern::As { name, inner } => {
                out.push(*name);
                go(inner, out);
            }
            Pattern::Constructor { args, .. } => args.iter().for_each(|a| go(a, out)),
            Pattern::RecordPattern { fields, .. } => {
                for f in fields {
                    match &f.pattern {
                        Some(p) => go(p, out),
                        None => out.push(f.name),
                    }
                }
            }
            Pattern::Tuple { elements } => elements.iter().for_each(|a| go(a, out)),
            Pattern::List { elements, rest } => {
                elements.iter().for_each(|a| go(a, out));
                if let Some(Some(r)) = rest {
                    out.push(*r);
                }
            }
            Pattern::Some { inner } | Pattern::Ok { inner } | Pattern::Err { inner } => go(inner, out),
            Pattern::Or { alts } => alts.iter().for_each(|a| go(a, out)),
            Pattern::Wildcard | Pattern::Literal { .. } | Pattern::None => {}
        }
    }
    go(p, &mut out);
    out
}

fn place_root(e: &Expr) -> Option<Sym> {
    match &e.kind {
        ExprKind::Ident { name } | ExprKind::TypeName { name } => Some(*name),
        ExprKind::Member { object, .. } | ExprKind::TupleIndex { object, .. } | ExprKind::IndexAccess { object, .. } => place_root(object),
        _ => None,
    }
}

fn collect_written(e: &Expr, out: &mut HashSet<Sym>) {
    ast::visit_expr(e, &mut |x| match &x.kind {
        ExprKind::Call { callee, args, named_args, .. } => {
            let receiver = match &callee.kind {
                ExprKind::Member { object, .. } => Some(&**object),
                _ => None,
            };
            out.extend(args.iter().chain(named_args.iter().map(|(_, a)| a)).chain(receiver).filter_map(place_root));
        }
        ExprKind::Pipe { left, .. } => out.extend(place_root(left)),
        ExprKind::Block { stmts, .. } => collect_written_stmts(stmts, out),
        ExprKind::ForIn { body, .. } | ExprKind::While { body, .. } => collect_written_stmts(body, out),
        _ => {}
    });
}

fn collect_written_stmts(stmts: &[Stmt], out: &mut HashSet<Sym>) {
    for s in stmts {
        match s {
            Stmt::Assign { name, .. } => {
                out.insert(*name);
            }
            Stmt::IndexAssign { target, .. } | Stmt::FieldAssign { target, .. } => {
                out.insert(*target);
            }
            _ => {}
        }
    }
}

fn declared_slots_of(attrs: &[ast::Attribute], params: &[ast::Param]) -> Vec<usize> {
    let mut out = params_named_by(attrs, params, "concurrent");
    for i in params_named_by(attrs, params, "instance_closed") {
        if !out.contains(&i) {
            out.push(i);
        }
    }
    out
}

fn params_named_by(attrs: &[ast::Attribute], params: &[ast::Param], attr: &str) -> Vec<usize> {
    let mut out = Vec::new();
    for a in attrs.iter().filter(|a| a.name.as_str() == attr) {
        for arg in &a.args {
            let name = match &arg.value {
                ast::AttrValue::Ident { name } => name.to_string(),
                ast::AttrValue::String { value } => value.clone(),
                _ => continue,
            };
            if let Some(i) = params.iter().position(|p| p.name.as_str() == name) {
                if !out.contains(&i) {
                    out.push(i);
                }
            }
        }
    }
    out
}

fn stdlib_slot_table() -> &'static HashMap<&'static str, HashMap<String, Vec<usize>>> {
    use std::sync::OnceLock;
    static TABLE: OnceLock<HashMap<&'static str, HashMap<String, Vec<usize>>>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut out = HashMap::new();
        for &module in almide_lang::stdlib_info::BUNDLED_MODULES {
            let Some(src) = crate::stdlib::get_bundled_source(module) else { continue };
            if !src.contains("@concurrent") && !src.contains("@instance_closed") {
                continue;
            }
            let Some(prog) = almide_lang::parse_cached(src) else { continue };
            let mut t = HashMap::new();
            for d in &prog.decls {
                if let Decl::Fn { name, attrs, params, .. } = d {
                    let slots = declared_slots_of(attrs, params);
                    if !slots.is_empty() {
                        t.insert(name.to_string(), slots);
                    }
                }
            }
            if !t.is_empty() {
                out.insert(module, t);
            }
        }
        out
    })
}

fn stdlib_method_module(func: &str) -> Option<&'static str> {
    let mut hits: Vec<&'static str> = stdlib_slot_table()
        .iter()
        .filter(|(_, t)| t.contains_key(func))
        .map(|(m, _)| *m)
        .collect();
    hits.sort_unstable();
    hits.first().copied()
}

fn stdlib_closed_table() -> &'static HashMap<&'static str, HashMap<String, Vec<usize>>> {
    use std::sync::OnceLock;
    static TABLE: OnceLock<HashMap<&'static str, HashMap<String, Vec<usize>>>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut out = HashMap::new();
        for &module in almide_lang::stdlib_info::BUNDLED_MODULES {
            let Some(src) = crate::stdlib::get_bundled_source(module) else { continue };
            if !src.contains("@instance_closed") {
                continue;
            }
            let Some(prog) = almide_lang::parse_cached(src) else { continue };
            let mut t = HashMap::new();
            for d in &prog.decls {
                if let Decl::Fn { name, attrs, params, .. } = d {
                    let slots = params_named_by(attrs, params, "instance_closed");
                    if !slots.is_empty() {
                        t.insert(name.to_string(), slots);
                    }
                }
            }
            if !t.is_empty() {
                out.insert(module, t);
            }
        }
        out
    })
}

/// The `@instance_closed` slots of a bundled stdlib fn.
pub fn stdlib_closed_slots(module: &str, func: &str) -> Vec<usize> {
    stdlib_closed_table().get(module).and_then(|t| t.get(func)).cloned().unwrap_or_default()
}

/// Every `@concurrent` / `@instance_closed` argument of a bundled stdlib fn
/// that names no parameter of it: `(module, fn, attribute, name)`. Empty in a
/// well-formed stdlib (the gate test below).
pub fn stdlib_slot_attributes_naming_no_parameter() -> Vec<(String, String, String, String)> {
    let mut out = Vec::new();
    for &module in almide_lang::stdlib_info::BUNDLED_MODULES {
        let Some(src) = crate::stdlib::get_bundled_source(module) else { continue };
        let Some(prog) = almide_lang::parse_cached(src) else { continue };
        for d in &prog.decls {
            let Decl::Fn { name, attrs, params, .. } = d else { continue };
            for a in attrs.iter().filter(|a| matches!(a.name.as_str(), "concurrent" | "instance_closed")) {
                for arg in &a.args {
                    let n = match &arg.value {
                        ast::AttrValue::Ident { name } => name.to_string(),
                        ast::AttrValue::String { value } => value.clone(),
                        other => format!("{other:?}"),
                    };
                    if !params.iter().any(|p| p.name.as_str() == n) {
                        out.push((module.to_string(), name.to_string(), a.name.to_string(), n));
                    }
                }
            }
        }
    }
    out
}

/// The concurrent slots a bundled stdlib fn declares with `@concurrent`.
pub fn stdlib_declared_slots(module: &str, func: &str) -> Vec<usize> {
    stdlib_slot_table().get(module).and_then(|t| t.get(func)).cloned().unwrap_or_default()
}

fn slot_heads() -> &'static [Sym] {
    use std::sync::OnceLock;
    static HEADS: OnceLock<Vec<Sym>> = OnceLock::new();
    HEADS.get_or_init(|| {
        let mut out = vec![sym("fan")];
        for &module in almide_lang::stdlib_info::BUNDLED_MODULES {
            if crate::stdlib::get_bundled_source(module).is_some_and(|src| src.contains("@concurrent") || src.contains("@instance_closed")) {
                out.push(sym(module));
            }
        }
        out
    })
}

/// The cross-module facts of every user module, to a fixpoint over the
/// module set (a module's slots and reaches may depend on another's).
pub fn module_summaries(
    modules: &[(Sym, &Program, HashMap<Sym, Sym>, HashMap<Sym, Sym>)],
    type_is_fn: &dyn Fn(&ast::TypeExpr) -> bool,
) -> Summaries {
    let mut ext: Summaries = HashMap::new();
    let no_type = |_: &Expr| -> Option<bool> { None };
    let deps: Vec<Vec<Sym>> = modules
        .iter()
        .map(|(_, _, aliases, direct)| {
            let mut d: Vec<Sym> = aliases.values().chain(direct.values()).copied().collect();
            d.sort_unstable_by(|a, b| a.as_str().cmp(b.as_str()));
            d.dedup();
            d
        })
        .collect();
    let mut before: Option<Summaries> = None;
    for _ in 0..=modules.len() {
        let mut next: Summaries = HashMap::new();
        for ((name, prog, aliases, direct), deps) in modules.iter().zip(&deps) {
            if let (Some(prev), Some(mine)) = (&before, ext.get(name)) {
                if deps.iter().all(|d| same_facts(prev.get(d), ext.get(d))) {
                    next.insert(*name, mine.clone());
                    continue;
                }
            }
            let w = World { module: Some(*name), aliases, direct, ext: &ext, arg_is_fn: &no_type, type_is_fn };
            let mut a = Analyzer::new(prog, w);
            a.infer_slots(prog);
            next.insert(*name, a.summaries());
        }
        if next == ext {
            break;
        }
        before = Some(std::mem::replace(&mut ext, next));
    }
    ext
}

fn same_facts(a: Option<&HashMap<Sym, FnSummary>>, b: Option<&HashMap<Sym, FnSummary>>) -> bool {
    let empty = FnSummary::default();
    let covers = |x: Option<&HashMap<Sym, FnSummary>>, y: Option<&HashMap<Sym, FnSummary>>| {
        x.into_iter().flatten().all(|(f, s)| y.and_then(|y| y.get(f)).unwrap_or(&empty) == s)
    };
    covers(a, b) && covers(b, a)
}
