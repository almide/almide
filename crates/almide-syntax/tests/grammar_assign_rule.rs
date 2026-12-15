use almide_syntax::ast::{Decl, ExprKind, PlaceStep, Stmt};
use almide_syntax::lexer::Lexer;
use almide_syntax::parser::Parser;

fn assign_rule() -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/GRAMMAR.md");
    let doc = std::fs::read_to_string(&path).expect("docs/GRAMMAR.md");
    let start = doc.find("\nassign ").expect("GRAMMAR.md has an `assign` rule");
    let rest = &doc[start + 1..];
    let end = rest.find("\nguard_stmt").expect("the rule after `assign` is `guard_stmt`");
    rest[..end].to_string()
}

fn backticked(text: &str) -> Vec<String> {
    text.split('`').skip(1).step_by(2).map(str::to_string).collect()
}

fn parse_stmt(stmt: &str) -> Result<Stmt, String> {
    let src = format!("fn main() -> Unit = {{\n  {stmt}\n  ()\n}}\n");
    let mut parser = Parser::new(Lexer::tokenize(&src));
    let prog = parser.parse();
    if let Some(d) = parser.errors.first() {
        return Err(d.message.clone());
    }
    let prog = prog?;
    let Some(Decl::Fn { body: Some(body), .. }) = prog.decls.into_iter().next() else {
        return Err("no fn".into());
    };
    let ExprKind::Block { stmts, .. } = body.kind else { return Err("body is not a block".into()) };
    stmts.into_iter().next().ok_or_else(|| "no statement".into())
}

#[test]
fn every_target_the_grammar_lists_parses_as_an_assignment() {
    let rule = assign_rule();
    let (listed, _) = rule.split_once("An index before the last step")
        .expect("the rule says what an inner index names");
    let targets = backticked(listed);
    assert!(targets.len() >= 8, "the rule lists its target shapes: {targets:?}");
    for t in &targets {
        match parse_stmt(t) {
            Ok(Stmt::Assign { .. } | Stmt::FieldAssign { .. } | Stmt::IndexAssign { .. }) => {}
            other => panic!("GRAMMAR.md lists `{t}` as an assignment target, the parser gave {other:?}"),
        }
    }
}

fn branch_assign(branch: &almide_syntax::ast::Expr) -> Option<&Stmt> {
    let ExprKind::Block { stmts, expr: None } = &branch.kind else { return None };
    match stmts.as_slice() {
        [s @ (Stmt::Assign { .. } | Stmt::FieldAssign { .. } | Stmt::IndexAssign { .. })] => Some(s),
        _ => None,
    }
}

fn if_branches(stmt: &Stmt) -> (&almide_syntax::ast::Expr, &almide_syntax::ast::Expr) {
    let Stmt::Expr { expr, .. } = stmt else { panic!("not an expression statement: {stmt:?}") };
    let ExprKind::If { then, else_, .. } = &expr.kind else { panic!("not an if: {expr:?}") };
    (then, else_)
}

#[test]
fn every_target_the_grammar_lists_is_an_unbraced_branch() {
    let rule = assign_rule();
    let (listed, _) = rule.split_once("An index before the last step")
        .expect("the rule says what an inner index names");
    for t in backticked(listed) {
        let only_then = parse_stmt(&format!("if c then {t}")).unwrap_or_else(|e| panic!("`if c then {t}`: {e}"));
        assert!(branch_assign(if_branches(&only_then).0).is_some(), "`if c then {t}`: then is not the assignment");
        let only_else = parse_stmt(&format!("if c then () else {t}")).unwrap_or_else(|e| panic!("`else {t}`: {e}"));
        assert!(branch_assign(if_branches(&only_else).1).is_some(), "`else {t}`: else is not the assignment");
        let both = parse_stmt(&format!("if c then {t} else {t}")).unwrap_or_else(|e| panic!("both `{t}`: {e}"));
        let (then, else_) = if_branches(&both);
        assert!(branch_assign(then).is_some() && branch_assign(else_).is_some(), "both `{t}`: {both:?}");
        let chain = parse_stmt(&format!("if c then {t}\n  else if d then {t}\n  else {t}"))
            .unwrap_or_else(|e| panic!("else-if chain `{t}`: {e}"));
        let ExprKind::If { then: mid, else_: last, .. } = &if_branches(&chain).1.kind else { panic!("no else-if: {chain:?}") };
        assert!(branch_assign(mid).is_some() && branch_assign(last).is_some(), "else-if chain `{t}`: {chain:?}");
    }
}

#[test]
fn a_place_prefix_that_is_not_assigned_is_an_expression_branch() {
    for (src, what) in [("if c then o.inner.xs[0] else o.f(x)", "reads"), ("if c then xs[i] else o.a.b", "reads")] {
        let stmt = parse_stmt(src).unwrap_or_else(|e| panic!("`{src}`: {e}"));
        let (then, else_) = if_branches(&stmt);
        assert!(branch_assign(then).is_none() && branch_assign(else_).is_none(), "`{src}` {what}: {stmt:?}");
    }
}

fn steps(path: &[PlaceStep]) -> Vec<&str> {
    path.iter().map(|step| step.field().map_or("[]", |name| name.as_str())).collect()
}

#[test]
fn a_nested_target_keeps_its_path() {
    let Ok(Stmt::FieldAssign { path, field, .. }) = parse_stmt("o.inner.leaf.tag = v") else { panic!("not a field assign") };
    assert_eq!(steps(&path), ["inner", "leaf"]);
    assert_eq!(field.as_str(), "tag");
    let Ok(Stmt::IndexAssign { path, .. }) = parse_stmt("o.inner.m[k] = v") else { panic!("not an index assign") };
    assert_eq!(steps(&path), ["inner", "m"]);
    let Ok(Stmt::FieldAssign { path, field, .. }) = parse_stmt("o.ps[i][j].tag = v") else { panic!("not a field assign") };
    assert_eq!(steps(&path), ["ps", "[]", "[]"]);
    assert_eq!(field.as_str(), "tag");
    let Ok(Stmt::IndexAssign { path, .. }) = parse_stmt("g[i][j] = v") else { panic!("not an index assign") };
    assert_eq!(steps(&path), ["[]"]);
}
