use almide_lang::ast::{Decl, Expr, ExprKind, Program, TypeExpr};
use std::collections::HashSet;
#[cfg(test)]
use std::collections::BTreeSet;
#[cfg(test)]
use std::sync::OnceLock;

#[cfg(test)]
pub(crate) fn prim_host_ops() -> &'static BTreeSet<String> {
    static OPS: OnceLock<BTreeSet<String>> = OnceLock::new();
    OPS.get_or_init(|| {
        almide_lang::stdlib_info::bundled_source("prim")
            .and_then(almide_lang::parse_cached)
            .map(host_ops_declared_in)
            .unwrap_or_default()
    })
}

#[cfg(test)]
fn host_ops_declared_in(prog: &Program) -> BTreeSet<String> {
    prog.decls
        .iter()
        .filter_map(|d| match d {
            Decl::Fn { name, .. } if is_host_op(d) => Some(name.to_string()),
            _ => None,
        })
        .collect()
}

/// The bodies that serve the stdlib call `module.func`: its declaration in
/// the module's own source, and every self-host registry body registered
/// under that call name. Empty when nothing serves it.
pub fn serving_bodies(module: &str, func: &str) -> Vec<(&'static Program, String)> {
    let mut out = Vec::new();
    if let Some(prog) = almide_lang::stdlib_info::bundled_source(module).and_then(almide_lang::parse_cached) {
        if find_fn(prog, func).is_some() {
            out.push((prog, func.to_string()));
        }
    }
    let call = format!("{module}.{func}");
    for (src, rows) in almide_lang::self_host_registry::self_host_runtime() {
        for (imp, name) in rows.iter() {
            if *name == call {
                if let Some(prog) = almide_lang::parse_cached(src) {
                    out.push((prog, imp.to_string()));
                }
            }
        }
    }
    out
}

pub(crate) fn registry_bodies(call: &str) -> Vec<(&'static Program, String)> {
    let mut out = Vec::new();
    for (src, rows) in almide_lang::self_host_registry::self_host_runtime() {
        for (imp, name) in rows.iter() {
            if *name == call {
                out.extend(almide_lang::parse_cached(src).map(|prog| (prog, imp.to_string())));
            }
        }
    }
    out
}

pub(crate) fn body_reaches_category(prog: &Program, name: &str) -> bool {
    let mut seen = HashSet::new();
    reaches_in(prog, "", name, &mut seen, Mode::CATEGORY)
}

/// Does a body serving the stdlib call `module.func` reach a floor host op?
pub fn stdlib_fn_reaches_host(module: &str, func: &str) -> bool {
    let mut seen = HashSet::new();
    reaches_stdlib(module, func, &mut seen, Mode::HOST)
}

/// Does a body serving the stdlib call `module.func` reach a floor host op,
/// or call an output builtin that does not abort (`println`, `eprintln`:
/// [`crate::effect::builtin_writes_without_aborting`])? A builtin is named by
/// a bare call that no fn of the source declares.
pub fn stdlib_fn_reaches_category(module: &str, func: &str) -> bool {
    let mut seen = HashSet::new();
    reaches_stdlib(module, func, &mut seen, Mode::CATEGORY)
}

pub(crate) fn fn_reaches_host(prog: &Program, module: &str, name: &str) -> bool {
    let mut seen = HashSet::new();
    reaches_in(prog, module, name, &mut seen, Mode::HOST)
}

pub(crate) fn fn_reaches_category_in(prog: &Program, module: &str, name: &str) -> bool {
    let mut seen = HashSet::new();
    reaches_in(prog, module, name, &mut seen, Mode::CATEGORY)
}

type Seen = HashSet<(usize, String)>;

#[derive(Clone, Copy)]
pub(crate) struct Mode {
    builtins: bool,
    dispatch: bool,
}

impl Mode {
    const HOST: Mode = Mode { builtins: false, dispatch: true };
    const CATEGORY: Mode = Mode { builtins: true, dispatch: true };
    const CATEGORY_BUT_DISPATCH: Mode = Mode { builtins: true, dispatch: false };
}

pub(crate) fn stdlib_fn_reaches_category_but_dispatch(module: &str, func: &str) -> bool {
    let mut seen = HashSet::new();
    reaches_stdlib(module, func, &mut seen, Mode::CATEGORY_BUT_DISPATCH)
}

fn reaches_stdlib(module: &str, func: &str, seen: &mut Seen, mode: Mode) -> bool {
    let all = serving_bodies(module, func);
    let bodied: Vec<_> = all.iter().filter(|(p, n)| find_fn(p, n).is_some_and(has_body)).cloned().collect();
    let judged = if bodied.is_empty() { all } else { bodied };
    judged.into_iter().any(|(prog, name)| reaches_in(prog, module, &name, seen, mode))
}

fn has_body(decl: &Decl) -> bool {
    matches!(decl, Decl::Fn { body: Some(b), .. } if !matches!(b.kind, ExprKind::Hole))
}

fn reaches_in(prog: &Program, module: &str, name: &str, seen: &mut Seen, mode: Mode) -> bool {
    if !seen.insert((prog as *const Program as usize, name.to_string())) {
        return false;
    }
    let Some(decl) = find_fn(prog, name) else { return false };
    if is_host_op(decl) {
        return true;
    }
    if let Decl::Fn { attrs, .. } = decl {
        if !has_body(decl) {
            return match attrs.iter().find(|a| a.name.as_str() == "category") {
                Some(a) => !a.args.is_empty(),
                None => crate::effect::module_effects(module) != Some(crate::effect::ModuleEffects::Pure),
            };
        }
    }
    if mode.dispatch && dispatches_on_a_bounded_param(decl) {
        return true;
    }
    named(decl).into_iter().any(|r| match r {
        Named::Qualified(m, f) => reaches_stdlib(&m, &f, seen, mode),
        Named::Bare(f) => match find_fn(prog, &f) {
            Some(d) if !has_body(d) && !serving_bodies(module, &f).is_empty() => reaches_stdlib(module, &f, seen, mode),
            Some(_) => reaches_in(prog, module, &f, seen, mode),
            None => mode.builtins && crate::effect::builtin_writes_without_aborting(&f),
        },
    })
}

fn dispatches_on_a_bounded_param(decl: &Decl) -> bool {
    let Decl::Fn { effect: Some(true), generics, params, .. } = decl else { return false };
    let bounded: HashSet<&str> = generics
        .iter()
        .flatten()
        .filter(|g| g.bounds.as_ref().is_some_and(|b| !b.is_empty()))
        .map(|g| g.name.as_str())
        .collect();
    let receivers: HashSet<String> = params
        .iter()
        .filter(|p| matches!(&p.ty, TypeExpr::Simple { name } if bounded.contains(name.as_str())))
        .map(|p| p.name.to_string())
        .collect();
    !receivers.is_empty()
        && named(decl).into_iter().any(|r| matches!(r, Named::Qualified(m, _) if receivers.contains(&m)))
}

pub(crate) fn is_host_op(decl: &Decl) -> bool {
    let Decl::Fn { attrs, .. } = decl else { return false };
    attrs.iter().any(|a| {
        a.name.as_str() == "prim_op"
            && a.args.first().is_some_and(|x| {
                x.name.is_none() && matches!(&x.value, almide_lang::ast::AttrValue::Ident { name } if name.as_str() == "host")
            })
    })
}

fn find_fn<'p>(prog: &'p Program, name: &str) -> Option<&'p Decl> {
    prog.decls.iter().find(|d| matches!(d, Decl::Fn { name: n, .. } if n.as_str() == name))
}

enum Named {
    Bare(String),
    Qualified(String, String),
}

fn named(decl: &Decl) -> Vec<Named> {
    let mut d = decl.clone();
    let mut out = Vec::new();
    let mut qualifiers: Vec<*const Expr> = Vec::new();
    almide_lang::ast::visit_decl_exprs_mut(&mut d, &mut |e: &mut Expr| match &e.kind {
        ExprKind::Ident { name } => {
            if !qualifiers.contains(&(&*e as *const Expr)) {
                out.push(Named::Bare(name.to_string()));
            }
        }
        ExprKind::Member { object, field } => {
            if let ExprKind::Ident { name } = &object.kind {
                qualifiers.push(&**object as *const Expr);
                out.push(Named::Qualified(name.to_string(), field.to_string()));
            }
        }
        _ => {}
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leak_parse(src: String) -> &'static Program {
        almide_lang::parse_cached(Box::leak(src.into_boxed_str())).expect("parses")
    }

    #[test]
    fn the_floor_declares_its_host_ops() {
        let ops = prim_host_ops();
        for op in ["fd_write", "random_get", "write_text_file", "clock_time_get", "env_get"] {
            assert!(ops.contains(op), "`prim.{op}` is declared @prim_op(host)");
        }
        for op in ["load8", "store32", "band", "alloc_str", "rc_inc"] {
            assert!(!ops.contains(op), "`prim.{op}` is not a host op");
        }
    }

    #[test]
    fn a_body_reaches_a_host_op_through_a_helper() {
        let prog = leak_parse(
            "fn helper(p: String) -> Int = prim.write_text_file(p, p)\n\
             fn sneaky(p: String) -> Int = helper(p)\n\
             fn plain(p: String) -> Int = prim.load8(0)\n"
                .to_string(),
        );
        assert!(fn_reaches_host(prog, "string", "sneaky"));
        assert!(!fn_reaches_host(prog, "string", "plain"));
    }

    #[test]
    fn a_host_op_reaches_the_host_by_its_declaration() {
        assert!(stdlib_fn_reaches_host("prim", "fd_write"));
        assert!(stdlib_fn_reaches_host("prim", "write_text_file"));
        assert!(!stdlib_fn_reaches_host("prim", "load8"));
    }

    #[test]
    fn a_read_dispatched_on_a_bounded_handle_reaches_the_host() {
        let prog = leak_parse(
            "@category\neffect fn take[H: Read](h: H, n: Int) -> Result[Bytes, String] = h.__self_read(n)\n\
             @category\neffect fn take_plain(h: Stdin, n: Int) -> Result[Bytes, String] = h.__self_read(n)\n\
             effect fn via_helper[H: Read](h: H) -> Result[Bytes, String] = take(h, 4)\n"
                .to_string(),
        );
        assert!(fn_reaches_host(prog, "io", "take"));
        assert!(fn_reaches_host(prog, "io", "via_helper"), "reached through a same-source helper");
        assert!(!fn_reaches_host(prog, "io", "take_plain"));
    }

    #[test]
    fn a_method_on_any_protocol_bounded_param_reaches_the_host() {
        let prog = leak_parse(
            "protocol Sink {\n  effect fn put(self, n: Int) -> Unit\n  fn size(self) -> Int\n}\n\
             type Box: Sink = { n: Int }\n\
             effect fn Box.put(self, n: Int) -> Unit = ()\n\
             fn Box.size(self) -> Int = self.n\n\
             effect fn fill[S: Sink](s: S) -> Unit = s.put(1)\n\
             effect fn fill_box(s: Box) -> Unit = s.put(1)\n\
             fn measure[S: Sink](s: S) -> Int = s.size()\n\
             effect fn keep[S: Sink](s: S) -> List[S] = [s]\n"
                .to_string(),
        );
        assert!(fn_reaches_host(prog, "geom", "fill"));
        assert!(!fn_reaches_host(prog, "geom", "fill_box"));
        assert!(!fn_reaches_host(prog, "geom", "measure"));
        assert!(!fn_reaches_host(prog, "geom", "keep"));
    }

    #[test]
    fn a_registry_body_is_followed_under_its_call_name() {
        assert!(stdlib_fn_reaches_host("datetime", "now"), "clock_now reads prim.clock_time_get");
        assert!(stdlib_fn_reaches_host("random", "int"));
        assert!(!stdlib_fn_reaches_host("datetime", "add_days"));
        assert!(!stdlib_fn_reaches_host("string", "trim"));
    }
}
