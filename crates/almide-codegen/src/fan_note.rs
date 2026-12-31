use super::pass_fan_lowering::{holds_a_function, races, Ordered, OrderedEnd, OrderedReach};
use almide_base::diagnostic::Diagnostic;
use almide_ir::effect::Effect;
use almide_ir::visit::{walk_expr, IrVisitor};
use almide_ir::{CallTarget, IrExpr, IrExprKind, IrProgram, IrTypeDecl, Span, VarId};

/// One note per fan of the entry file that runs its elements in list order on
/// every target (ADR-0024 D4). The answer is the one the fan's lowering reads,
/// so a note is given exactly where the elements do not overlap.
pub fn sequential_fan_notes(program: &IrProgram, file: &str) -> Vec<Diagnostic> {
    let decls = program.type_decls.iter().chain(program.modules.iter().flat_map(|m| m.type_decls.iter())).collect();
    let mut fans = Fans { reach: OrderedReach::before_resolution(program), decls, program, found: Vec::new() };
    for f in &program.functions {
        fans.visit_expr(&f.body);
    }
    fans.found.into_iter().map(|(span, why)| note(program, file, span, &why)).collect()
}

enum Why {
    Ordered(Ordered),
    Holds(VarId),
}

struct Fans<'a> {
    reach: OrderedReach<'a>,
    decls: Vec<&'a IrTypeDecl>,
    program: &'a IrProgram,
    found: Vec<(Span, Why)>,
}

impl Fans<'_> {
    fn why(&self, element: &IrExpr) -> Option<Why> {
        let ordered = if races(element) { None } else { self.reach.first_ordered(element, None) };
        ordered.map(Why::Ordered).or_else(|| {
            let mut outside: Vec<VarId> = almide_ir::free_vars::free_vars(element, &Default::default()).into_iter().collect();
            outside.sort_by_key(|v| v.0);
            outside.into_iter().find(|v| holds_a_function(&self.program.var_table.get(*v).ty, &self.decls)).map(Why::Holds)
        })
    }
}

impl IrVisitor for Fans<'_> {
    fn visit_expr(&mut self, e: &IrExpr) {
        if let (Some(span), Some(why)) = (e.span, elements(e).iter().find_map(|x| self.why(x)))
            && !self.found.iter().any(|(s, _)| (s.line, s.col) == (span.line, span.col))
        {
            self.found.push((span, why));
        }
        walk_expr(self, e);
    }
}

fn elements(e: &IrExpr) -> &[IrExpr] {
    match &e.kind {
        IrExprKind::Fan { exprs } if exprs.len() > 1 || exprs.first().is_some_and(is_list) => exprs,
        IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. }
            if module.as_str() == "fan" && matches!(func.as_str(), "map" | "settle") => args.get(1..).unwrap_or_default(),
        _ => &[],
    }
}

fn is_list(e: &IrExpr) -> bool {
    match &e.kind {
        IrExprKind::Tuple { elements } => elements.len() > 1,
        IrExprKind::Call { target: CallTarget::Module { module, func, .. }, .. } => module.as_str() == "list" && func.as_str() == "map",
        _ => false,
    }
}

fn note(program: &IrProgram, file: &str, span: Span, why: &Why) -> Diagnostic {
    let (reason, hint) = match why {
        Why::Ordered(why) => ordered(program, why),
        Why::Holds(var) => (
            format!("an element uses `{}`, which holds a function value, and a native build runs such elements in order", program.var_table.get(*var).name),
            "Nothing is wrong: the result is the same, only the time differs. To let the elements overlap, call a function by its name instead.",
        ),
    };
    Diagnostic::note("this fan runs its elements one at a time", hint, "fan").with_code("E143").with_note(reason).at_span(file, span)
}

fn ordered(program: &IrProgram, why: &Ordered) -> (String, &'static str) {
    let line = why.at.map(|s| format!(", line {}", s.line)).filter(|_| !elsewhere(program, why)).unwrap_or_default();
    let at = if line.is_empty() { String::new() } else { format!(" ({})", &line[2..]) };
    match &why.end {
        OrderedEnd::Stdlib(module, func) => (
            format!("{} {} ({module}.{func}{line}), and another element could see it", subject(why), does(module, func)),
            "Nothing is wrong: the result is the same, only the time differs. To let the elements overlap, return the value from each element and do this step after the fan.",
        ),
        OrderedEnd::Value(Some(var)) => (
            format!("{} calls `{}`, a function value{at}, and what it does is not known here", subject(why), program.var_table.get(*var).name),
            "Nothing is wrong: the result is the same, only the time differs. To let the elements overlap, call a function by its name instead.",
        ),
        OrderedEnd::Value(None) | OrderedEnd::Runtime => (
            format!("{} makes a call whose effect is not known here{at}", subject(why)),
            "Nothing is wrong: the result is the same, only the time differs. To let the elements overlap, call a function by its name instead.",
        ),
    }
}

fn elsewhere(program: &IrProgram, why: &Ordered) -> bool {
    why.through.last().is_some_and(|name| !program.functions.iter().any(|f| f.name == *name))
}

fn subject(why: &Ordered) -> String {
    match why.through.as_slice() {
        [] => "an element".to_string(),
        [one] => format!("`{one}`"),
        [first, .., last] => format!("`{first}` reaches `{last}`, which"),
    }
}

fn does(module: &str, func: &str) -> &'static str {
    let effects = super::pass_effect_inference::module_to_effect(module, func);
    let says = |e: Effect| effects.contains(&e);
    if says(Effect::FsWrite) {
        "writes to the file system"
    } else if says(Effect::Kv) {
        "uses the key-value store"
    } else if says(Effect::IoStdin) {
        "reads standard input"
    } else if says(Effect::Proc) {
        "starts or controls a process"
    } else if says(Effect::EnvWrite) {
        "changes an environment variable"
    } else {
        "changes something the elements share"
    }
}
