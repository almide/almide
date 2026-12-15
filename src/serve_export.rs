use std::collections::HashSet;

use almide_base::intern::Sym;

use crate::ast::{visit_expr, Decl, Expr, ExprKind, Pattern, Program, Stmt};

/// Why a program that calls `http.serve` does not build as the export, in the
/// words the E081 reason prints.
pub const SHAPE_RULE: &str = "the stock wasm artifact of a server is a wasi:http/handler@0.3.0 export, where `main` is not run \
     and the host owns the address: `main`'s body must be exactly one call `http.serve(port, app)`, optionally preceded by \
     `let`s that only `port` reads, each of them read — move other setup into a top-level `let` or into the handler, and drop readiness lines \
     (the host prints its own)";

fn main_body(program: &Program) -> Option<&Expr> {
    program.decls.iter().find_map(|d| match d {
        Decl::Fn { name, body: Some(b), .. } if name.as_str() == "main" => Some(b),
        _ => None,
    })
}

fn serve_port(e: &Expr) -> Option<&Expr> {
    let call = match &e.kind {
        ExprKind::Unwrap { expr } | ExprKind::Paren { expr } => expr.as_ref(),
        _ => e,
    };
    let ExprKind::Call { callee, args, named_args, .. } = &call.kind else { return None };
    let serves = args.len() == 2 && named_args.is_empty() && matches!(&callee.kind,
        ExprKind::Member { object, field } if field.as_str() == "serve"
            && matches!(&object.kind, ExprKind::Ident { name } if name.as_str() == "http"));
    serves.then(|| &args[0])
}

fn shape(body: &Expr) -> Option<(&[Stmt], &Expr)> {
    let (stmts, last): (&[Stmt], &Expr) = match &body.kind {
        ExprKind::Block { stmts, expr: Some(e) } => (stmts.as_slice(), e.as_ref()),
        ExprKind::Block { stmts, expr: None } => match stmts.split_last() {
            Some((Stmt::Expr { expr, .. }, rest)) => (rest, expr),
            _ => return None,
        },
        _ => (&[], body),
    };
    let port = serve_port(last)?;
    port_reads_every_let(stmts, port).then_some((stmts, port))
}

fn port_reads_every_let(stmts: &[Stmt], port: &Expr) -> bool {
    let mut read = HashSet::new();
    names_read(port, &mut read);
    stmts.iter().rev().all(|s| match s {
        Stmt::Comment { .. } => true,
        Stmt::Let { name, value, .. } => {
            let used = read.remove(name);
            names_read(value, &mut read);
            used
        }
        Stmt::LetDestructure { pattern, value, mutable: false, .. } => {
            let mut bound = Vec::new();
            pattern_names(pattern, &mut bound);
            let used = bound.iter().filter(|name| read.remove(*name)).count() > 0;
            names_read(value, &mut read);
            used
        }
        _ => false,
    })
}

fn names_read(e: &Expr, out: &mut HashSet<Sym>) {
    visit_expr(e, &mut |e| {
        if let ExprKind::Ident { name } = &e.kind {
            out.insert(*name);
        }
    });
}

fn pattern_names(p: &Pattern, out: &mut Vec<Sym>) {
    match p {
        Pattern::Ident { name } => out.push(*name),
        Pattern::As { name, inner } => {
            out.push(*name);
            pattern_names(inner, out);
        }
        Pattern::Constructor { args: inner, .. } | Pattern::Tuple { elements: inner } | Pattern::Or { alts: inner } => {
            inner.iter().for_each(|p| pattern_names(p, out));
        }
        Pattern::List { elements, rest } => {
            elements.iter().for_each(|p| pattern_names(p, out));
            out.extend(rest.iter().flatten());
        }
        Pattern::RecordPattern { fields, .. } => fields.iter().for_each(|f| match &f.pattern {
            Some(p) => pattern_names(p, out),
            None => out.push(f.name),
        }),
        Pattern::Some { inner } | Pattern::Ok { inner } | Pattern::Err { inner } => pattern_names(inner, out),
        Pattern::Wildcard | Pattern::Literal { .. } | Pattern::None => {}
    }
}

fn is_call(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Unwrap { expr } | ExprKind::Paren { expr } | ExprKind::Try { expr } => is_call(expr),
        ExprKind::Call { .. } | ExprKind::Pipe { .. } => true,
        _ => false,
    }
}

fn holds_unused_call(stmts: &[Stmt], tail: Option<&Expr>) -> bool {
    let mut read = HashSet::new();
    if let Some(tail) = tail {
        names_read(tail, &mut read);
    }
    stmts.iter().rev().any(|s| match s {
        Stmt::Expr { expr, .. } => {
            names_read(expr, &mut read);
            is_call(expr)
        }
        Stmt::Let { name, value, .. } => {
            let unused = !read.contains(name) && is_call(value);
            names_read(value, &mut read);
            unused
        }
        Stmt::Var { value, .. } | Stmt::LetDestructure { value, .. } | Stmt::Assign { value, .. } => {
            names_read(value, &mut read);
            false
        }
        _ => false,
    })
}

fn does_more_than_answer(program: &Program, e: &Expr, walked: &mut HashSet<Sym>) -> bool {
    let mut named = Vec::new();
    let mut found = false;
    visit_expr(e, &mut |e| match &e.kind {
        ExprKind::Ident { name } => match almide_ir::effect::builtin_call_effects(name.as_str()) {
            Some(effects) => found |= !effects.is_empty(),
            None => named.push(*name),
        },
        ExprKind::Block { stmts, expr } => found |= holds_unused_call(stmts, expr.as_deref()),
        ExprKind::ForIn { body, .. } | ExprKind::While { body, .. } => found |= holds_unused_call(body, None),
        _ => {}
    });
    found || named.into_iter().any(|name| {
        walked.insert(name)
            && program.decls.iter().any(|d| {
                matches!(d, Decl::Fn { name: declared, body: Some(body), .. }
                    if *declared == name && does_more_than_answer(program, body, walked))
            })
    })
}

/// `Ok` when `main` is serve-shaped, else the shape rule as the reason.
pub fn check_serve_shape(program: &Program) -> Result<(), String> {
    match main_body(program).and_then(shape) {
        Some(_) => Ok(()),
        None => Err(SHAPE_RULE.to_string()),
    }
}

pub const PORT_NOT_EVALUATED: &str = "warning: the port of `http.serve` does more than answer a number, and this build does not do it\n  \
     reason: the stock wasm artifact of a server is a wasi:http/handler@0.3.0 export: the host owns the address, so neither `port` \
     nor a `let` it reads is evaluated\n  \
     hint: move a print, a write or any other call whose answer the port does not use into a top-level `let` or into the handler";

pub fn port_effect_is_dropped(program: &Program) -> bool {
    let Some((lets, port)) = main_body(program).and_then(shape) else { return false };
    let values = lets.iter().filter_map(|s| match s {
        Stmt::Let { value, .. } | Stmt::LetDestructure { value, .. } => Some(value),
        _ => None,
    });
    let mut walked = HashSet::new();
    values.chain([port]).any(|e| does_more_than_answer(program, e, &mut walked))
}

/// Rewrite a serve-shaped `main` into the per-request body the export runs:
/// the `let`s dropped, `port` replaced by `0` (the host owns the address).
pub fn rewrite_main_for_export(program: &mut Program) -> Result<(), String> {
    check_serve_shape(program)?;
    for d in program.decls.iter_mut() {
        let Decl::Fn { name, body: Some(body), .. } = d else { continue };
        if name.as_str() != "main" {
            continue;
        }
        let mut call = match &mut body.kind {
            ExprKind::Block { stmts, expr } => match expr.take() {
                Some(e) => *e,
                None => match stmts.pop() {
                    Some(Stmt::Expr { expr, .. }) => expr,
                    _ => return Err(SHAPE_RULE.to_string()),
                },
            },
            _ => body.clone(),
        };
        let target = match &mut call.kind {
            ExprKind::Unwrap { expr } | ExprKind::Paren { expr } => expr.as_mut(),
            _ => &mut call,
        };
        if let ExprKind::Call { args, .. } = &mut target.kind {
            let port = &mut args[0];
            port.kind = ExprKind::Int { value: serde_json::Value::from(0), raw: "0".to_string() };
        }
        *body = call;
        return Ok(());
    }
    Err(SHAPE_RULE.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(src: &str) -> Program {
        crate::wasm_leg::parse_entry("t.almd", src).expect("parses")
    }

    const APP: &str = "import http\neffect fn app(req: HttpRequest) -> HttpResponse = http.response(200, \"x\")\n";

    #[test]
    fn a_main_of_one_serve_call_after_lets_is_serve_shaped() {
        for main in [
            "effect fn main() -> Unit = http.serve(8080, app)!",
            "effect fn main() -> Unit = {\n  let p = 8080\n  http.serve(p, app)!\n}",
            "effect fn main() -> Unit = {\n  let a = 80\n  let p = a + 1\n  http.serve(p, app)\n}",
            "effect fn main() -> Unit = {\n  let p = int.parse(env.get(\"PORT\") ?? \"8080\") ?? 8080\n  http.serve(p, app)!\n}",
            "effect fn main() -> Unit = {\n  let (p, _) = (8080, 1)\n  http.serve(p, app)!\n}",
            "effect fn chosen() -> Int = int.parse(env.get(\"PORT\") ?? \"8080\") ?? 8080\neffect fn main() -> Unit = {\n  let p = chosen()!\n  http.serve(p, app)!\n}",
        ] {
            let program = parse(&format!("{APP}{main}\n"));
            assert!(check_serve_shape(&program).is_ok(), "{main}");
            assert!(!port_effect_is_dropped(&program), "{main}");
        }
    }

    #[test]
    fn any_other_statement_in_main_breaks_the_shape() {
        for main in [
            "effect fn main() -> Unit = {\n  println(\"ready\")\n  http.serve(8080, app)!\n}",
            "effect fn main() -> Unit = {\n  http.serve(8080, app)!\n  println(\"bye\")\n}",
            "effect fn main() -> Unit = {\n  var p = 8080\n  http.serve(p, app)!\n}",
            "effect fn main() -> Unit = println(\"no server\")",
            "effect fn main() -> Unit = {\n  let _ = println(\"ready\")\n  http.serve(8080, app)!\n}",
            "effect fn main() -> Unit = {\n  let started = println(\"ready\")\n  http.serve(8080, app)!\n}",
            "effect fn main() -> Unit = {\n  let _ = fs.write_text(\"ready.txt\", \"x\")!\n  http.serve(8080, app)!\n}",
            "effect fn main() -> Unit = {\n  let unread = 1\n  http.serve(8080, app)!\n}",
        ] {
            assert_eq!(check_serve_shape(&parse(&format!("{APP}{main}\n"))), Err(SHAPE_RULE.to_string()), "{main}");
        }
    }

    #[test]
    fn an_effect_inside_the_port_is_reported() {
        for main in [
            "effect fn main() -> Unit = {\n  let p = { println(\"ready\")\n 8080 }\n  http.serve(p, app)!\n}",
            "effect fn main() -> Unit = http.serve({ println(\"ready\")\n 8080 }, app)!",
            "effect fn main() -> Unit = http.serve({ let _ = fs.write_text(\"a\", \"b\")\n 8080 }, app)!",
            "effect fn chosen() -> Int = { println(\"ready\")\n 8080 }\neffect fn main() -> Unit = {\n  let p = chosen()!\n  http.serve(p, app)!\n}",
        ] {
            let program = parse(&format!("{APP}{main}\n"));
            assert!(check_serve_shape(&program).is_ok(), "{main}");
            assert!(port_effect_is_dropped(&program), "{main}");
        }
    }

    #[test]
    fn the_rewrite_drops_the_lets_and_serves_on_port_zero() {
        let mut p = parse(&format!("{APP}effect fn main() -> Unit = {{\n  let p = 8080\n  http.serve(p, app)!\n}}\n"));
        rewrite_main_for_export(&mut p).expect("serve-shaped");
        let body = main_body(&p).expect("main");
        let ExprKind::Unwrap { expr } = &body.kind else { panic!("the call keeps its `!`: {body:?}") };
        let ExprKind::Call { args, .. } = &expr.kind else { panic!("a call: {expr:?}") };
        assert!(matches!(&args[0].kind, ExprKind::Int { raw, .. } if raw == "0"), "{:?}", args[0]);
    }
}
