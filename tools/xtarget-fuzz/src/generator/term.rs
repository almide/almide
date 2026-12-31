use std::collections::HashMap;

use crate::rng::SplitMix64;

use super::catalogue::Signature;
use super::pools;
use super::sig_type::SigType;
use super::types::GenType;

/// One variable currently in lexical scope.
#[derive(Clone)]
pub struct ScopeVar {
    pub name: String,
    pub ty: GenType,
}

/// Accumulates the statements of the program body as the term generator
/// runs, and owns all shared generation state.
pub struct Builder<'a> {
    pub rng: &'a mut SplitMix64,
    /// Catalogued stdlib signatures (immutable for the whole campaign).
    pub catalogue: &'a [Signature],
    /// Variables in scope, innermost last.
    pub scope: Vec<ScopeVar>,
    /// Statements emitted so far (rendered Almide source lines, no
    /// trailing newline). The driver wraps these in `fn main`.
    pub stmts: Vec<String>,
    /// Remaining structural fuel; productions that recurse spend it.
    pub fuel: i32,
    /// Monotonic counter for fresh binding names (`v0`, `v1`, …).
    pub fresh: u32,
    /// Set once an effect function is called: `main` must be an `effect fn`.
    pub effect: bool,
}

/// The maximum nesting fuel a single top-level expression starts with.
/// Chosen so terms reach interesting depth (a HOF over a mapped list)
/// without exploding compile time.
pub const START_FUEL: i32 = 6;

/// Goal-type recursion cap for the random goal types the driver picks,
/// so we never aim for e.g. `List[Map[String, Option[List[Int]]]]`.
pub const MAX_GOAL_DEPTH: u32 = 3;

impl<'a> Builder<'a> {
    fn fresh_name(&mut self) -> String {
        let stem = self.rng.pick(pools::VAR_STEMS);
        let name = format!("{stem}{}", self.fresh);
        self.fresh += 1;
        name
    }

    fn vars_of_type(&self, goal: &GenType) -> Vec<usize> {
        self.scope
            .iter()
            .enumerate()
            .filter(|(_, v)| &v.ty == goal)
            .map(|(i, _)| i)
            .collect()
    }

    fn hoist(&mut self, ty: &GenType, value_src: String) -> String {
        let name = self.fresh_name();
        self.stmts
            .push(format!("let {name}: {} = {value_src}", ty.render()));
        self.scope.push(ScopeVar {
            name: name.clone(),
            ty: ty.clone(),
        });
        name
    }

    fn hoist_var(&mut self, ty: &GenType, value_src: String) -> String {
        let name = self.fresh_name();
        self.stmts
            .push(format!("var {name}: {} = {value_src}", ty.render()));
        self.scope.push(ScopeVar {
            name: name.clone(),
            ty: ty.clone(),
        });
        name
    }
}

fn render_call(
    b: &mut Builder,
    sig: &Signature,
    subst: &HashMap<String, GenType>,
) -> Option<String> {
    let mut args = Vec::with_capacity(sig.params.len());
    let shaped = super::inspect_gen::shape_recipe(&format!("{}.{}", sig.module, sig.func))
        .filter(|_| b.rng.chance(1, 2))
        .map(|r| (r, *b.rng.pick(&[100u64, 300, 1000, 2000, 5000])));
    for (i, p) in sig.params.iter().enumerate() {
        let name = sig.param_names.get(i).map(String::as_str).unwrap_or("");
        if let Some(lits) = sig.literal_at(i) {
            args.push(b.rng.pick(lits).to_string());
            continue;
        }
        if sig.module == "unix" {
            if let Some(a) = super::net_unix_args::arg(b, &sig.func, name) {
                args.push(a);
                continue;
            }
        }
        if let Some(a) = super::net_unix_args::fresh_handle(b, sig, name, subst) {
            args.push(a);
            continue;
        }
        if let Some(a) = shaped.and_then(|(r, n)| super::inspect_gen::recipe_leaf(r, name, n)) {
            args.push(a);
            continue;
        }
        if let Some(a) = net_int_arg(sig, name).filter(|_| *p == SigType::Int) {
            args.push(a);
            continue;
        }
        if sig.module == "process" && sig.func == "exec_with_stdin" && name == "args" {
            args.push("[]".into());
            continue;
        }
        match sandbox_arg(b, sig, p, name) {
            Some(a) => args.push(a),
            None => {
                let a = gen_arg(b, p, name, subst)?;
                let bounded = (sig.module == "unix")
                    .then(|| super::net_unix_args::int_domain(&sig.func, name))
                    .flatten();
                args.push(bounded.map_or(a.clone(), |d| d.replace("{x}", &a)));
            }
        }
    }
    if let Some(v) = sig.verdict {
        return render_verdict_call(b, sig, v, args, subst);
    }
    if sig.effect {
        b.effect = true;
        let ty = sig.effective_ret().instantiate(subst)?;
        let call = format!("{}.{}({})", sig.module, sig.func, args.join(", "));
        let call = match sig.observed_through {
            Some(dec) => format!("match {call} {{ ok(zc) => {dec}(zc), err(ze) => err(ze) }}"),
            None => call,
        };
        if ty == GenType::Unit {
            b.stmts.push(call);
            return Some("()".to_string());
        }
        return Some(b.hoist(&ty, call));
    }
    let Some(m) = sig.mut_param else {
        return Some(format!("{}.{}({})", sig.module, sig.func, args.join(", ")));
    };
    let ty = sig.params[m].instantiate(subst)?;
    if ty == GenType::Buf {
        let var = b.fresh_name();
        b.stmts.push(format!("var {var}: Buf = {}", args[m]));
        args[m] = var.clone();
        let call = format!("{}.{}({})", sig.module, sig.func, args.join(", "));
        if sig.ret == SigType::Unit {
            b.stmts.push(call);
            return Some(b.hoist(&GenType::Bytes, format!("bytes.freeze({var})")));
        }
        let ret = sig.ret.instantiate(subst)?;
        let answer = b.hoist(&ret, call);
        b.hoist(&GenType::Bytes, format!("bytes.freeze({var})"));
        return Some(answer);
    }
    let var = b.hoist_var(&ty, args[m].clone());
    args[m] = var.clone();
    let call = format!("{}.{}({})", sig.module, sig.func, args.join(", "));
    if sig.ret == SigType::Unit {
        b.stmts.push(call);
        Some(var)
    } else {
        Some(call)
    }
}

fn render_verdict_call(
    b: &mut Builder,
    sig: &Signature,
    v: &super::verdicts::Verdict,
    args: Vec<String>,
    subst: &HashMap<String, GenType>,
) -> Option<String> {
    let mut bound: Vec<(String, String)> = Vec::new();
    for (i, ((name, p), a)) in sig
        .param_names
        .iter()
        .zip(&sig.params)
        .zip(args)
        .enumerate()
    {
        let ty = p.instantiate(subst)?;
        let a = match v.domain.iter().find(|(d, _)| d == name) {
            Some((_, tmpl)) => super::verdicts::fill(tmpl, &[(name, &a)]),
            None => a,
        };
        let kw = if Some(i) == sig.mut_param {
            "var"
        } else {
            "let"
        };
        let v = b.fresh_name();
        b.stmts.push(format!("{kw} {v}: {} = {a}", ty.render()));
        bound.push((name.clone(), v));
    }
    let names: Vec<(&str, &str)> = bound
        .iter()
        .map(|(p, e)| (p.as_str(), e.as_str()))
        .collect();
    let call = format!(
        "{}.{}({})",
        sig.module,
        sig.func,
        bound
            .iter()
            .map(|(_, e)| e.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    );
    let ty = sig.effective_ret().instantiate(subst)?;
    if sig.effect {
        b.effect = true;
    }
    if ty == GenType::Unit {
        b.stmts.push(call);
        return Some("()".to_string());
    }
    let r = b.fresh_name();
    b.stmts.push(format!("let {r}: {} = {call}", ty.render()));
    let holds = super::verdicts::fill(v.holds, &names);
    let canon = super::verdicts::fill(v.canon, &names);
    let broke = format!(
        "panic(\"verdict: {}.{} broke its declared property\")",
        sig.module, sig.func
    );
    let checked = match ty {
        GenType::Result(_) => format!("match {r} {{ ok(v) => if {holds} then ok({canon}) else {broke}, err(_) => err(\"{}.{} failed\") }}", sig.module, sig.func),
        _ => format!("match {r} {{ v => if {holds} then {canon} else {broke} }}"),
    };
    Some(b.hoist(&ty, checked))
}

const HTTP_PATHS: &[&str] = &[
    "/echo",
    "/status/404",
    "/status/500",
    "/bytes/16",
    "/chunked/3",
    "/sse/2",
    "/missing",
];
const HTTP_METHODS: &[&str] = &["GET", "POST", "PUT", "PATCH", "DELETE"];

fn fixture_url(path: &str) -> String {
    format!(
        "\"http://\" + (env.get(\"XF_HTTP\") ?? \"\") + {}",
        render_string_literal(path)
    )
}

fn net_int_arg(sig: &Signature, name: &str) -> Option<String> {
    let tcp_port = "(int.parse(env.get(\"XF_TCP_PORT\") ?? \"0\") ?? 0)";
    let stream = format!(
        "(match net.tcp_connect(\"127.0.0.1\", {tcp_port}) {{ ok(s) => {{ let _w: Result[Unit, String] = io.write(s, bytes.from_string(\"hello world\"))\n s }}, err(_) => -1 }})"
    );
    let listener = "(match net.tcp_listen(\"127.0.0.1\", 0) { ok(l) => { let _c: Result[Int, String] = net.tcp_connect(\"127.0.0.1\", net.tcp_local_port(l) ?? 0)\n l }, err(_) => -1 })".to_string();
    match (sig.module, sig.func.as_str(), name) {
        ("net", "tcp_listen" | "udp_bind", "port") => Some("0".into()),
        ("net", _, "port") => Some(tcp_port.into()),
        ("net", _, "stream") => Some(stream),
        ("net", _, "listener") => Some(listener),
        _ => None,
    }
}

fn sandbox_arg(b: &mut Builder, sig: &Signature, param: &SigType, name: &str) -> Option<String> {
    const PATHS: &[&str] = &[
        "data.txt",
        "empty.txt",
        "bin.dat",
        "sub/nested.txt",
        "sub",
        "sub/deeper",
        "empty_dir",
        "missing.txt",
        "out.txt",
        "sub/new.txt",
        "made/inner",
        "*.txt",
        "sub/*",
    ];
    const ENV_NAMES: &[&str] = &["XF_GREETING", "XF_EMPTY", "XF_UNSET"];
    const ARG_NAMES: &[&str] = &["flag", "opt", "alpha", "beta", "missing"];
    const COMMANDS: &[&str] = &[
        "/bin/echo",
        "/bin/cat",
        "/usr/bin/true",
        "/usr/bin/false",
        "/no/such/command",
    ];
    const DIRS: &[&str] = &["sub", "empty_dir", ".", "missing_dir"];
    if !sig.effect || *param != SigType::String {
        return None;
    }
    let pool = match (sig.module, name) {
        ("fs", _) => PATHS,
        ("env", _) => ENV_NAMES,
        ("args", _) => ARG_NAMES,
        ("process", "cmd") if sig.func == "exec_with_stdin" => &["/bin/cat", "/no/such/command"],
        ("process", "cmd") => COMMANDS,
        ("process", "dir") => DIRS,
        ("http", "url") => return Some(fixture_url(b.rng.pick(HTTP_PATHS))),
        ("http", "base_url") => return Some(fixture_url("/sse/2")),
        ("http", "method") => HTTP_METHODS,
        ("net", "host") => &["127.0.0.1"],
        _ => return None,
    };
    Some(render_string_literal(b.rng.pick(pool)))
}

/// Produce an expression of `goal` type, valid in bare expression
/// position (i.e. never an un-annotated ambiguous literal — those are
/// hoisted to a `let` and referenced). Returns Almide source text.
pub fn gen_expr(b: &mut Builder, goal: &GenType) -> String {
    b.fuel -= 1;
    if *goal == GenType::Buf {
        return buf_expr(b);
    }
    if b.fuel <= 0 {
        return gen_leaf(b, goal);
    }

    let has_var = !b.vars_of_type(goal).is_empty();

    const W_LEAF: u32 = 3;
    const W_VAR: u32 = 5;
    const W_CALL: u32 = 8;
    const W_IF: u32 = 3;
    const W_CONSTRUCT: u32 = 5;

    #[derive(Clone, Copy)]
    enum Prod {
        Leaf,
        Var,
        Call,
        If,
        Construct,
    }

    let mut menu: Vec<(u32, Prod)> = vec![
        (W_LEAF, Prod::Leaf),
        (W_CALL, Prod::Call),
        (W_IF, Prod::If),
        (W_CONSTRUCT, Prod::Construct),
    ];
    if has_var {
        menu.push((W_VAR, Prod::Var));
    }

    let weights: Vec<u32> = menu.iter().map(|(w, _)| *w).collect();
    let choice = menu[b.rng.pick_weighted(&weights)].1;

    match choice {
        Prod::Leaf => gen_leaf(b, goal),
        Prod::Var => gen_var(b, goal).unwrap_or_else(|| gen_leaf(b, goal)),
        Prod::Call => gen_call(b, goal).unwrap_or_else(|| gen_construct(b, goal)),
        Prod::If => gen_if(b, goal),
        Prod::Construct => gen_construct(b, goal),
    }
}

fn gen_var(b: &mut Builder, goal: &GenType) -> Option<String> {
    let candidates = b.vars_of_type(goal);
    if candidates.is_empty() {
        return None;
    }
    let idx = candidates[b.rng.below(candidates.len() as u32) as usize];
    Some(b.scope[idx].name.clone())
}

fn buf_expr(b: &mut Builder) -> String {
    match b.rng.below(4) {
        0 => format!("bytes.buf({})", b.rng.pick(pools::SMALL_COUNT_POOL)),
        1 => format!("bytes.copy(bytes.thaw({}))", gen_leaf(b, &GenType::Bytes)),
        _ => format!("bytes.thaw({})", gen_expr(b, &GenType::Bytes)),
    }
}

fn gen_leaf(b: &mut Builder, goal: &GenType) -> String {
    if *goal == GenType::Buf {
        return buf_expr(b);
    }
    if b.rng.chance(1, 2) {
        if let Some(v) = gen_var(b, goal) {
            return v;
        }
    }
    match goal {
        GenType::Int => format!("{}", b.rng.pick(pools::INT_POOL)),
        GenType::Float => render_float_literal(*b.rng.pick(pools::FLOAT_POOL)),
        GenType::String => render_string_literal(b.rng.pick(pools::STRING_POOL)),
        GenType::Bool => format!("{}", b.rng.pick(pools::BOOL_POOL)),
        GenType::Unit => "()".to_string(),
        GenType::Sized(_) | GenType::Bytes => sized_or_bytes(b, goal),
        GenType::Buf => buf_expr(b),
        GenType::Matrix => matrix_literal(b),
        GenType::Value => value_literal(b, 0),
        GenType::Nominal(k) => nominal_literal(b, k),
        GenType::Secret(inner) => format!("secret.new({})", gen_lambda_body(b, inner)),
        GenType::Coll(..) => gen_construct(b, goal),
        GenType::List(_)
        | GenType::Option(_)
        | GenType::Result(_)
        | GenType::ResultNom(..)
        | GenType::Tuple2(_, _)
        | GenType::Tuple3(..)
        | GenType::Map(_)
        | GenType::Set(_) => gen_construct(b, goal),
    }
}

fn sized_or_bytes(b: &mut Builder, goal: &GenType) -> String {
    const SMALL: &[i64] = &[0, 1, 2, 7, 100];
    match goal {
        GenType::Sized(name) => GenType::sized_literal(name, &b.rng.pick(SMALL).to_string()),
        _ => {
            let n = *b.rng.pick(pools::SMALL_COUNT_POOL) as usize;
            let items: Vec<String> = (0..n).map(|_| b.rng.pick(SMALL).to_string()).collect();
            format!("bytes.from_list([{}])", items.join(", "))
        }
    }
}

fn nominal_literal(b: &mut Builder, k: &str) -> String {
    let leaves = super::nominal::get(k).map_or(&[][..], |n| n.leaves);
    let leaf = b.rng.pick(leaves).to_string();
    if calls_effect(b.catalogue, &leaf) {
        b.effect = true;
    }
    leaf
}

fn pure_nominal_literal(b: &mut Builder, k: &str) -> String {
    let leaves = super::nominal::get(k).map_or(&[][..], |n| n.leaves);
    let pure: Vec<&str> = leaves
        .iter()
        .copied()
        .filter(|l| !calls_effect(b.catalogue, l))
        .collect();
    if pure.is_empty() {
        return nominal_literal(b, k);
    }
    b.rng.pick(&pure).to_string()
}

fn calls_effect(catalogue: &[Signature], src: &str) -> bool {
    catalogue
        .iter()
        .any(|s| s.effect && src.contains(&format!("{}.{}(", s.module, s.func)))
}

fn matrix_literal(b: &mut Builder) -> String {
    let (r, c) = (
        1 + *b.rng.pick(&[0usize, 1, 2]),
        1 + *b.rng.pick(&[0usize, 1, 2]),
    );
    let rows: Vec<String> = (0..r)
        .map(|_| {
            let cells: Vec<String> = (0..c)
                .map(|_| render_float_literal(*b.rng.pick(pools::FLOAT_POOL)))
                .collect();
            format!("[{}]", cells.join(", "))
        })
        .collect();
    format!("matrix.from_lists([{}])", rows.join(", "))
}

fn value_literal(b: &mut Builder, depth: u32) -> String {
    const KEYS: &[&str] = &["a", "k", "snake_case", "camelCase", "ünï"];
    let kinds: &[u8] = if depth >= 2 {
        &[0, 1, 2, 3, 4]
    } else {
        &[0, 1, 2, 3, 4, 5, 6]
    };
    match *b.rng.pick(kinds) {
        0 => format!("value.int({})", b.rng.pick(pools::INT_POOL)),
        1 => format!(
            "value.float({})",
            render_float_literal(*b.rng.pick(pools::FLOAT_POOL))
        ),
        2 => format!(
            "value.string({})",
            render_string_literal(b.rng.pick(pools::STRING_POOL))
        ),
        3 => format!("value.bool({})", b.rng.pick(pools::BOOL_POOL)),
        4 => "value.null()".to_string(),
        5 => {
            let n = *b.rng.pick(&[0usize, 1, 2]);
            let items: Vec<String> = (0..n).map(|_| value_literal(b, depth + 1)).collect();
            if n == 0 {
                "value.array(list.drop([value.null()], 1))".to_string()
            } else {
                format!("value.array([{}])", items.join(", "))
            }
        }
        _ => {
            let n = *b.rng.pick(&[0usize, 1, 2]);
            let pairs: Vec<String> = (0..n)
                .map(|_| {
                    let k = render_string_literal(b.rng.pick(KEYS));
                    format!("({k}, {})", value_literal(b, depth + 1))
                })
                .collect();
            if n == 0 {
                "value.object(list.drop([(\"a\", value.null())], 1))".to_string()
            } else {
                format!("value.object([{}])", pairs.join(", "))
            }
        }
    }
}

fn gen_construct(b: &mut Builder, goal: &GenType) -> String {
    match goal {
        GenType::Int
        | GenType::Float
        | GenType::String
        | GenType::Bool
        | GenType::Unit
        | GenType::Sized(_)
        | GenType::Bytes
        | GenType::Buf
        | GenType::Matrix
        | GenType::Value => gen_leaf(b, goal),
        GenType::Nominal(_) | GenType::Secret(_) => gen_leaf(b, goal),
        GenType::Coll(k, elem) => {
            let n = *b.rng.pick(pools::SMALL_COUNT_POOL) as usize;
            let m = super::types::coll_module(k);
            if n == 0 {
                return b.hoist(goal, format!("{m}.new()"));
            }
            let items: Vec<String> = (0..n).map(|_| gen_expr(b, elem)).collect();
            format!("{m}.from_list([{}])", items.join(", "))
        }
        GenType::Set(elem) => {
            let n = *b.rng.pick(pools::SMALL_COUNT_POOL) as usize;
            if n == 0 {
                return b.hoist(goal, "set.new()".to_string());
            }
            let items: Vec<String> = (0..n).map(|_| gen_expr(b, elem)).collect();
            format!("set.from_list([{}])", items.join(", "))
        }
        GenType::List(elem) => {
            let n = *b.rng.pick(pools::SMALL_COUNT_POOL) as usize;
            if n == 0 {
                return b.hoist(goal, "[]".to_string());
            }
            let items: Vec<String> = (0..n).map(|_| gen_expr(b, elem)).collect();
            format!("[{}]", items.join(", "))
        }
        GenType::Option(inner) => {
            if b.rng.chance(2, 3) {
                format!("some({})", gen_expr(b, inner))
            } else {
                b.hoist(goal, "none".to_string())
            }
        }
        GenType::Result(ok) => {
            if b.rng.chance(2, 3) {
                let v = gen_expr(b, ok);
                b.hoist(goal, format!("ok({v})"))
            } else {
                let s = render_string_literal(b.rng.pick(pools::STRING_POOL));
                b.hoist(goal, format!("err({s})"))
            }
        }
        GenType::ResultNom(ok, k) => {
            if b.rng.chance(2, 3) {
                let v = gen_expr(b, ok);
                b.hoist(goal, format!("ok({v})"))
            } else {
                let e = nominal_literal(b, k);
                b.hoist(goal, format!("err({e})"))
            }
        }
        GenType::Tuple2(a, b2) => {
            format!("({}, {})", gen_expr(b, a), gen_expr(b, b2))
        }
        GenType::Tuple3(a, b2, c) => format!(
            "({}, {}, {})",
            gen_expr(b, a),
            gen_expr(b, b2),
            gen_expr(b, c)
        ),
        GenType::Map(v) => {
            let n = *b.rng.pick(pools::SMALL_COUNT_POOL) as usize;
            if n == 0 {
                return b.hoist(goal, "[:]".to_string());
            }
            let mut entries = Vec::with_capacity(n);
            for i in 0..n {
                let key = format!("\"k{i}\"");
                entries.push(format!("{}: {}", key, gen_expr(b, v)));
            }
            format!("[{}]", entries.join(", "))
        }
    }
}

fn gen_if(b: &mut Builder, goal: &GenType) -> String {
    let cond = gen_expr(b, &GenType::Bool);
    let then = gen_expr(b, goal);
    let els = gen_expr(b, goal);
    format!("(if {cond} then {then} else {els})")
}

fn gen_call(b: &mut Builder, goal: &GenType) -> Option<String> {
    let mut candidates: Vec<(usize, HashMap<String, GenType>, u32)> = Vec::new();
    for (i, sig) in b.catalogue.iter().enumerate() {
        let mut subst = sig.forced_bindings();
        if sig.effective_ret().unify_with_goal(goal, &mut subst) && sig.admits(&subst) {
            candidates.push((i, subst, sig.weight));
        }
    }
    if candidates.is_empty() {
        return None;
    }

    let weights: Vec<u32> = candidates.iter().map(|(_, _, w)| *w).collect();
    let pick = b.rng.pick_weighted(&weights);
    let (sig_idx, subst, _) = candidates[pick].clone();
    let sig = b.catalogue[sig_idx].clone();

    let mut subst = subst;
    bind_free_vars(b, &sig, &mut subst)?;
    render_call(b, &sig, &subst)
}

/// A direct call of catalogue entry `idx` at generated arguments, with the
/// concrete type it returns — the `--focus` binding every focused program
/// starts with. `None` when the instantiated return type cannot be printed.
pub fn gen_focus_call(b: &mut Builder, idx: usize) -> Option<(String, GenType)> {
    let sig = b.catalogue[idx].clone();
    let mut subst = sig.forced_bindings();
    bind_free_vars(b, &sig, &mut subst)?;
    let ret = sig.effective_ret().instantiate(&subst)?;
    if ret.observe("v", 0).is_none() {
        return None;
    }
    Some((render_call(b, &sig, &subst)?, ret))
}

/// The call of a function that never returns (catalogue entry `idx`, a
/// [`super::catalogue::NEVER_RETURNING`] row), at generated arguments
/// brought into its domain and bound first: the statement a focused program
/// ends with, after its prints.
pub fn gen_final_call(b: &mut Builder, idx: usize) -> Option<String> {
    let sig = b.catalogue[idx].clone();
    let domain = super::catalogue::never_domain(sig.module, &sig.func)?;
    let mut subst = sig.forced_bindings();
    bind_free_vars(b, &sig, &mut subst)?;
    let mut args = Vec::with_capacity(sig.params.len());
    for (name, p) in sig.param_names.iter().zip(&sig.params) {
        let a = gen_arg(b, p, name, &subst)?;
        let a = match domain.iter().find(|(d, _)| d == name) {
            Some((_, tmpl)) => super::verdicts::fill(tmpl, &[(name, &a)]),
            None => a,
        };
        let v = b.fresh_name();
        b.stmts.push(format!(
            "let {v}: {} = {a}",
            p.instantiate(&subst)?.render()
        ));
        args.push(v);
    }
    if sig.effect {
        b.effect = true;
    }
    Some(format!("{}.{}({})", sig.module, sig.func, args.join(", ")))
}

const COUNT_LIKE_PARAM_NAMES: &[&str] = &[
    "n", "count", "len", "times", "size", "decimals", "width", "k", "i", "j", "index", "start",
    "end", "lo", "hi",
];

const FREE_VAR_CHOICES: &[GenType] = &[GenType::Int, GenType::String, GenType::Bool];

fn bind_free_vars(
    b: &mut Builder,
    sig: &Signature,
    subst: &mut HashMap<String, GenType>,
) -> Option<()> {
    for (k, v) in sig.forced_bindings() {
        subst.entry(k).or_insert(v);
    }

    let mut vars = Vec::new();
    for p in &sig.params {
        p.collect_vars(&mut vars);
    }
    sig.ret.collect_vars(&mut vars);
    for v in vars {
        if !subst.contains_key(&v) {
            let choices = sig.bound_of(&v).unwrap_or(FREE_VAR_CHOICES);
            let chosen = choices[b.rng.below(choices.len() as u32) as usize].clone();
            subst.insert(v, chosen);
        }
    }
    sig.admits(subst).then_some(())
}

fn gen_arg(
    b: &mut Builder,
    param: &SigType,
    param_name: &str,
    subst: &HashMap<String, GenType>,
) -> Option<String> {
    match param {
        SigType::Fn(params, ret) => Some(gen_lambda(b, params, ret, subst)),
        SigType::Int if COUNT_LIKE_PARAM_NAMES.contains(&param_name) => {
            Some(format!("{}", b.rng.pick(pools::SMALL_COUNT_POOL)))
        }
        other => {
            let concrete = other.instantiate(subst)?;
            Some(gen_expr(b, &concrete))
        }
    }
}

fn gen_lambda(
    b: &mut Builder,
    params: &[SigType],
    ret: &SigType,
    subst: &HashMap<String, GenType>,
) -> String {
    let mut names = Vec::with_capacity(params.len());
    let mut pushed = 0usize;
    for p in params {
        let cty = p.instantiate(subst).unwrap_or(GenType::Int);
        let name = b.fresh_name();
        b.scope.push(ScopeVar {
            name: name.clone(),
            ty: cty,
        });
        pushed += 1;
        names.push(name);
    }

    let ret_concrete = ret.instantiate(subst).unwrap_or(GenType::Int);
    let body = gen_lambda_body(b, &ret_concrete);

    for _ in 0..pushed {
        b.scope.pop();
    }

    format!("(({}) => {})", names.join(", "), body)
}

fn gen_lambda_body(b: &mut Builder, goal: &GenType) -> String {
    if let Some(v) = gen_var(b, goal) {
        if b.rng.chance(1, 2) {
            return v;
        }
    }
    match goal {
        GenType::Int => format!("{}", b.rng.pick(pools::INT_POOL)),
        GenType::Float => render_float_literal(*b.rng.pick(pools::FLOAT_POOL)),
        GenType::String => render_string_literal(b.rng.pick(pools::STRING_POOL)),
        GenType::Bool => format!("{}", b.rng.pick(pools::BOOL_POOL)),
        GenType::Unit => "()".to_string(),
        GenType::Option(inner) => {
            format!("some({})", gen_lambda_body(b, inner))
        }
        GenType::Result(ok) | GenType::ResultNom(ok, _) => {
            format!("ok({})", gen_lambda_body(b, ok))
        }
        GenType::List(elem) => {
            format!("[{}]", gen_lambda_body(b, elem))
        }
        GenType::Tuple2(a, c) => {
            format!("({}, {})", gen_lambda_body(b, a), gen_lambda_body(b, c))
        }
        GenType::Tuple3(a, c, d) => format!(
            "({}, {}, {})",
            gen_lambda_body(b, a),
            gen_lambda_body(b, c),
            gen_lambda_body(b, d)
        ),
        GenType::Map(v) => {
            format!("[\"k\": {}]", gen_lambda_body(b, v))
        }
        GenType::Sized(_) | GenType::Bytes => sized_or_bytes(b, goal),
        GenType::Buf => format!("bytes.thaw({})", sized_or_bytes(b, &GenType::Bytes)),
        GenType::Matrix => matrix_literal(b),
        GenType::Value => value_literal(b, 0),
        GenType::Nominal(k) => pure_nominal_literal(b, k),
        GenType::Secret(inner) => format!("secret.new({})", gen_lambda_body(b, inner)),
        GenType::Set(e) => format!("set.from_list([{}])", gen_lambda_body(b, e)),
        GenType::Coll(k, e) => format!(
            "{}.from_list([{}])",
            super::types::coll_module(k),
            gen_lambda_body(b, e)
        ),
    }
}

fn render_float_literal(f: f64) -> String {
    if f == 0.0 && f.is_sign_negative() {
        return "-0.0".to_string();
    }
    if f.fract() == 0.0 && f.is_finite() && f.abs() < 1e15 {
        return format!("{f:.1}");
    }
    let s = format!("{f}");
    if s.contains('.') || s.contains('e') || s.contains('E') {
        s
    } else {
        format!("{s}.0")
    }
}

fn render_string_literal(s: impl AsRef<str>) -> String {
    let s = s.as_ref();
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '$' => out.push_str("\\$"),
            c if almide::lexer::is_hidden_source_char(c) => {
                let _ = std::fmt::Write::write_fmt(&mut out, format_args!("\\u{{{:x}}}", c as u32));
            }
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::render_string_literal;

    #[test]
    fn a_pool_string_renders_without_a_hidden_character() {
        for s in super::pools::STRING_POOL {
            let lit = render_string_literal(s);
            assert!(!lit.chars().any(almide::lexer::is_hidden_source_char), "{lit:?}");
            let src = format!("let x = {lit}\n");
            let toks = almide::lexer::Lexer::tokenize(&src);
            assert!(
                toks.iter().any(|t| matches!(t.token_type, almide::lexer::TokenType::String) && t.value == *s),
                "{s:?} -> {lit}"
            );
        }
    }
}
