use crate::runtime_use::{is_metered_region, race_prim, sets_a_deadline};
use crate::visit::{walk_expr, IrVisitor};
use crate::{CallTarget, IrExpr, IrExprKind, IrFunction, IrProgram, Span};
use std::collections::{HashMap, HashSet, VecDeque};

const SERVES: &[(&str, &str)] = &[
    ("serve", "serve"),
    ("serve_with_limits", "serve_with_limits"),
    ("__serve_with", "serve_with_limits"),
    ("serve_keep_alive", "serve_keep_alive"),
    ("__serve_keep_alive", "serve_keep_alive"),
];

/// A `fan.timeout`, or an arm of `fan.min` over a duration, that reaches one of the `http.serve` family.
pub struct TimeoutServes {
    pub surface: &'static str,
    pub module: Option<String>,
    pub serve: &'static str,
    pub path: Vec<String>,
    pub span: Option<Span>,
}

type Key = (Option<String>, String);

#[derive(Default)]
struct Reads {
    calls: Vec<(Key, Option<Span>)>,
    serve: Option<(&'static str, Option<Span>)>,
    deadline_of: Option<&'static str>,
}

struct Reader<'a> {
    module: &'a Option<String>,
    reads: Reads,
}

impl IrVisitor for Reader<'_> {
    fn visit_expr(&mut self, e: &IrExpr) {
        match &e.kind {
            IrExprKind::Call { target, .. } | IrExprKind::TailCall { target, .. } => match target {
                CallTarget::Module { module, func, .. } => {
                    let serve = SERVES.iter().find(|(called, _)| module.as_str() == "http" && *called == func.as_str());
                    if let (Some((_, serve)), None) = (serve, &self.reads.serve) {
                        self.reads.serve = Some((serve, e.span));
                    }
                    self.reads.calls.push(((Some(module.to_string()), func.to_string()), e.span));
                }
                CallTarget::Named { name } => self.reads.calls.push(((self.module.clone(), name.to_string()), e.span)),
                _ => {}
            },
            IrExprKind::FnRef { name } => self.reads.calls.push(((self.module.clone(), name.to_string()), e.span)),
            IrExprKind::RuntimeCall { symbol, .. } if sets_a_deadline(symbol.as_str()) => {
                self.reads.deadline_of = Some(if symbol.as_str() == race_prim("enter") { "fan.min" } else { "fan.timeout" });
            }
            _ => {}
        }
        walk_expr(self, e);
    }
}

/// Every such region of the program whose body reaches `http.serve`,
/// `http.serve_with_limits` or `http.serve_keep_alive`, by the calls it makes.
pub fn timeout_serves(ir: &IrProgram) -> Vec<TimeoutServes> {
    let own = ir.functions.iter().map(|f| (None, f));
    let theirs = ir.modules.iter().flat_map(|m| m.functions.iter().map(move |f| (Some(m.name.to_string()), f)));
    let fns: Vec<(Option<String>, &IrFunction)> = own.chain(theirs).collect();
    let read: HashMap<Key, Reads> = fns.iter()
        .map(|(module, f)| {
            let mut r = Reader { module, reads: Reads::default() };
            r.visit_expr(&f.body);
            ((module.clone(), f.name.to_string()), r.reads)
        })
        .collect();
    fns.iter()
        .filter(|(_, f)| is_metered_region(f.name.as_str()))
        .filter_map(|(module, f)| {
            let start = (module.clone(), f.name.to_string());
            let surface = read[&start].deadline_of?;
            let (serve, path, at) = first_serve(&read, start)?;
            Some(TimeoutServes { surface, module: module.clone(), serve, path, span: at.or(f.body.span) })
        })
        .collect()
}

fn first_serve(read: &HashMap<Key, Reads>, start: Key) -> Option<(&'static str, Vec<String>, Option<Span>)> {
    let mut seen = HashSet::from([start.clone()]);
    let mut todo = VecDeque::from([(start, Vec::new(), None)]);
    while let Some((at, path, left)) = todo.pop_front() {
        let Some(reads) = read.get(&at) else { continue };
        if let Some((serve, span)) = reads.serve {
            return Some((serve, path, left.or(span)));
        }
        for (next, span) in &reads.calls {
            let next = if read.contains_key(next) { next.clone() } else { (None, next.1.clone()) };
            if seen.insert(next.clone()) {
                let (mut path, mut left) = (path.clone(), left);
                if !next.1.starts_with("__almd_") {
                    path.push(next.1.clone());
                    left = left.or(*span);
                }
                todo.push_back((next, path, left));
            }
        }
    }
    None
}
