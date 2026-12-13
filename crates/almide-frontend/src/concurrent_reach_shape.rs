use std::collections::HashMap;

use almide_base::intern::Sym;
use almide_lang::ast::{self, Decl, Expr, ExprKind, Program, Stmt};

use super::{declared_slots_of, slot_heads, Analyzer, Shape, Summaries};

fn node_shape(e: &Expr, heads: &[Sym]) -> (bool, bool) {
    match &e.kind {
        ExprKind::Fan { .. }
        | ExprKind::FanSettle { .. }
        | ExprKind::FanRace { .. }
        | ExprKind::FanBounded { .. }
        | ExprKind::FanTimeout { .. }
        | ExprKind::FanRaceMap { .. } => (true, true),
        ExprKind::Ident { name } => (heads.contains(name), false),
        ExprKind::Block { stmts, .. } | ExprKind::ForIn { body: stmts, .. } | ExprKind::While { body: stmts, .. } => {
            (false, stmts.iter().any(|s| matches!(s, Stmt::Var { .. })))
        }
        _ => (false, false),
    }
}

fn visit_bodies(prog: &Program, mut see: impl FnMut(&Expr)) {
    for d in &prog.decls {
        match d {
            Decl::Fn { body: Some(body), .. } => ast::visit_expr(body, &mut see),
            Decl::TopLet { value, .. } => ast::visit_expr(value, &mut see),
            Decl::Test { body, .. } => ast::visit_expr(body, &mut see),
            _ => {}
        }
    }
}

fn module_has_slots(ext: &Summaries, m: Sym) -> bool {
    slot_heads().contains(&m) || ext.get(&m).is_some_and(|fs| fs.values().any(|s| !s.slots.is_empty()))
}

/// `Shape::may_have_sites` without an `Analyzer` — a superset of it (a fn
/// name declared twice counts any copy's `@concurrent`), so `false` is the
/// same proof: no argument of `prog` sits in a concurrent slot, the reach
/// check records nothing, and slot inference infers nothing.
pub fn may_have_sites(prog: &Program, aliases: &HashMap<Sym, Sym>, direct: &HashMap<Sym, Sym>, ext: &Summaries) -> bool {
    let declared = prog.decls.iter().any(|d| match d {
        Decl::Fn { body: Some(_), params, attrs, .. } => !declared_slots_of(attrs, params).is_empty(),
        _ => false,
    });
    if declared || aliases.values().chain(direct.values()).any(|&m| module_has_slots(ext, m)) {
        return true;
    }
    let heads = slot_heads();
    let mut found = false;
    visit_bodies(prog, |e| found |= node_shape(e, heads).0);
    found
}

impl<'a> Analyzer<'a> {
    pub(super) fn scan_shape(&self, prog: &Program) -> Shape {
        let mut shape = Shape { may_have_sites: !self.slots.is_empty(), may_reach: !self.top_vars.is_empty() };
        for &m in self.w.aliases.values().chain(self.w.direct.values()) {
            if module_has_slots(self.w.ext, m) {
                shape.may_have_sites = true;
            }
            if self.w.ext.get(&m).is_some_and(|fs| fs.values().any(|s| s.reach.is_some())) {
                shape.may_reach = true;
            }
        }
        let heads = slot_heads();
        visit_bodies(prog, |e| {
            let (sites, reach) = node_shape(e, heads);
            shape.may_have_sites |= sites;
            shape.may_reach |= reach;
        });
        shape
    }
}
