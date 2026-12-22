use super::catalogue::Signature;
use super::term::{gen_expr, Builder, ScopeVar, START_FUEL};
use super::types::GenType;
use crate::rng::SplitMix64;

/// The app of the complexity probe: constant work per request.
pub const CONSTANT_APP: &str =
    "fn app(req: HttpRequest) -> Result[HttpResponse, String] = ok(http.response(200, \"ok\"))\n";

/// The app of the alloc and diamond probes: every reader, a header set
/// from a request header, a status outside the reason table, and an err.
/// Its Content-Type is its String body's (ADR-0032), never a header by name.
pub const PROBE_APP: &str = r#"fn app(req: HttpRequest) -> Result[HttpResponse, String] = {
  let path = http.path(req)
  let q = http.query_params(req) ?? []
  let keys = q |> list.map(((k, _)) => k) |> list.join(",")
  match path {
    "/missing" => err("no route ${path}"),
    "/a/b" => ok(http.response(200, http.body(req)) |> http.set_status(418) |> http.set_header("x-kind", "teapot")),
    _ => ok(http.with_headers(200, "${http.method(req)} ${path} [${keys}] ${http.body(req)}", [("x-token", http.header(req, "x-token") ?? "none")])),
  }
}
"#;

/// The serving call a probe makes: the function, and its arguments after
/// the port and the handler.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Call {
    pub func: &'static str,
    more: String,
}

impl Call {
    pub fn serve() -> Call {
        Call {
            func: "http.serve",
            more: String::new(),
        }
    }

    /// `http.serve_keep_alive` under the default limits on loopback.
    pub fn keep_alive(keep_alive_ms: i64) -> Call {
        Call::keep_alive_under(keep_alive_ms, "")
    }

    /// [`Call::keep_alive`] with `fields` (`, name: value` each) written
    /// after the default limits.
    pub fn keep_alive_under(keep_alive_ms: i64, fields: &str) -> Call {
        Call {
            func: "http.serve_keep_alive",
            more: format!(
                ", {{ ...http.serve_limits(), host: \"127.0.0.1\"{fields} }}, {keep_alive_ms}"
            ),
        }
    }
}

/// A function a handler calls on the request in hand, inspected inside the
/// server that calls the handler (ADR-0052).
#[derive(Debug, PartialEq, Eq)]
pub struct HandlerSide {
    /// `module.fn`.
    pub func: &'static str,
    /// Its parameters and result as declared: `effect fn <fn>(<params>) -> <result>`.
    pub params: &'static str,
    pub result: &'static str,
    /// The statement every handler opens with, `{}` standing for the
    /// function or a wrapper of it. It binds `req`, which the rest of the
    /// handler reads, from `head`, the request the server gives the handler.
    pub opening: &'static str,
    /// The `ServeLimits` fields (`, name: value` each) a server calling
    /// such a handler is given.
    pub limits: &'static str,
    /// More fields under which the function takes its err path on some
    /// request of the script.
    pub failing: &'static str,
    /// What the inspection does not cover, and what holds it instead.
    pub uncovered: &'static str,
}

impl HandlerSide {
    /// The statement a handler opens with, calling `callee`.
    pub fn opening_via(&self, callee: &str) -> String {
        self.opening.replace("{}", callee)
    }

    /// `pub effect fn call` with the function's parameters and result,
    /// calling `callee` with them: a diamond's wrapper.
    pub fn wrapper(&self, callee: &str) -> String {
        let args: Vec<&str> = self
            .params
            .split(", ")
            .map(|p| p.split(':').next().unwrap_or(p).trim())
            .collect();
        format!(
            "pub effect fn call({}) -> {} = {callee}({})\n",
            self.params,
            self.result,
            args.join(", ")
        )
    }
}

/// The head of every app above and of every generated handler.
const APP_HEAD: &str = "fn app(req: HttpRequest) -> Result[HttpResponse, String] = ";

/// `app` as a handler that opens with `side`'s statement through `callee`:
/// its parameter is `head`, and its own body reads the `req` the statement
/// binds.
pub fn opened(app: &str, side: &HandlerSide, callee: &str) -> String {
    let body: Vec<String> = app
        .strip_prefix(APP_HEAD)
        .unwrap_or_else(|| panic!("an app starts `{APP_HEAD}`:\n{app}"))
        .trim_end()
        .lines()
        .map(|l| format!("  {l}"))
        .collect();
    format!(
        "effect {}{{\n  {}\n{}\n}}\n",
        APP_HEAD.replace("(req: ", "(head: "),
        side.opening_via(callee),
        body.join("\n")
    )
}

/// The diamond of a handler-side function: `base.call` wraps it, `left` and
/// `right` wrap `base.call`, and each path's handler opens through its own
/// callee (`d`: the function itself) under the same server `call`.
pub fn handler_diamond_projects(
    header: &str,
    app: &str,
    call: &Call,
    side: &HandlerSide,
) -> Vec<super::Project> {
    let module = side.func.split('.').next().unwrap_or(side.func);
    let base = format!("import {module}\n\n{}", side.wrapper(side.func));
    let path = format!(
        "import {module}\nimport self.base\n\n{}",
        side.wrapper("base.call")
    );
    [
        (side.func, ""),
        ("left.call", "import self.left\n"),
        ("right.call", "import self.right\n"),
    ]
    .into_iter()
    .map(|(callee, uses)| super::Project {
        files: vec![
            (
                "app/almide.toml".to_string(),
                super::harness_manifest("permissions"),
            ),
            ("app/src/base.almd".to_string(), base.clone()),
            ("app/src/left.almd".to_string(), path.clone()),
            ("app/src/right.almd".to_string(), path.clone()),
            (
                "app/src/main.almd".to_string(),
                served_program_via(
                    header,
                    &opened(app, side, callee),
                    call.func,
                    &call.more,
                    uses,
                ),
            ),
        ],
        entry: "app/src/main.almd".to_string(),
    })
    .collect()
}

/// A served program: `header` (the session plan's line), `app` and the
/// serve-shaped `main` reading the port from [`crate::oracle::serve::PORT_ENV`].
pub fn served_program(header: &str, app: &str, call: &Call) -> String {
    served_program_via(header, app, call.func, &call.more, "")
}

fn served_program_via(header: &str, app: &str, callee: &str, more: &str, uses: &str) -> String {
    let body = format!(
        "{app}\neffect fn main() -> Unit = {{\n  let port = env.get(\"{}\") ?? \"0\"\n  {callee}(int.parse(port) ?? 0, app{more})!\n}}\n",
        crate::oracle::serve::PORT_ENV
    );
    let imports = super::catalogue::imports_for(&format!("env.get http.serve {body}"));
    format!("{header}// generated by xtarget-fuzz (served inspection)\n{imports}{uses}\n{body}")
}

/// The diamond's three projects, one per path (`d`: `call` itself, `l` /
/// `r`: through `left.call` / `right.call`, each a wrapper over `base.call`,
/// which makes `call`): a path never returns until the SIGTERM, so each runs
/// alone and is driven by the same session.
pub fn diamond_projects(header: &str, app: &str, call: &Call) -> Vec<super::Project> {
    let sig = "pub effect fn call(port: Int, f: effect (HttpRequest) -> HttpResponse) -> Unit";
    let base = format!(
        "import http\n\n{sig} = {}(port, f{})!\n",
        call.func, call.more
    );
    let path = format!("import http\nimport self.base\n\n{sig} = base.call(port, f)!\n");
    ["d", "l", "r"]
        .into_iter()
        .map(|p| {
            let main = match p {
                "d" => served_program(header, app, call),
                "l" => served_program_via(header, app, "left.call", "", "import self.left\n"),
                _ => served_program_via(header, app, "right.call", "", "import self.right\n"),
            };
            super::Project {
                files: vec![
                    (
                        "app/almide.toml".to_string(),
                        super::harness_manifest("permissions"),
                    ),
                    ("app/src/base.almd".to_string(), base.clone()),
                    ("app/src/left.almd".to_string(), path.clone()),
                    ("app/src/right.almd".to_string(), path.clone()),
                    ("app/src/main.almd".to_string(), main),
                ],
                entry: "app/src/main.almd".to_string(),
            }
        })
        .collect()
}

const READERS: &[(&str, &str, fn() -> GenType)] = &[
    ("method", "http.method(req)", || GenType::String),
    ("path", "http.path(req)", || GenType::String),
    ("body", "http.body(req)", || GenType::String),
    ("token", "http.header(req, \"x-token\") ?? \"none\"", || {
        GenType::String
    }),
    (
        "ctype",
        "http.header(req, \"Content-Type\") ?? \"\"",
        || GenType::String,
    ),
    ("query", "http.query_params(req) ?? []", || {
        GenType::List(Box::new(GenType::Tuple2(
            Box::new(GenType::String),
            Box::new(GenType::String),
        )))
    }),
];

fn extra_goal(rng: &mut SplitMix64) -> GenType {
    match rng.below(5) {
        0 => GenType::Int,
        1 => GenType::Bool,
        2 => GenType::List(Box::new(GenType::String)),
        _ => GenType::String,
    }
}

/// The catalogue a handler draws from: pure functions only. A handler's
/// effects are other functions' inspections (and a stock export refuses a
/// handler that reads files, C-375); a leg-dependent encoding or a
/// host-decided value would differ by contract, not by defect.
/// A host module's functions stay out even when declared pure: their
/// arguments are built from the fixtures (`net.tcp_is_open` over a
/// connection to the echo fixture), which only a socket host can reach.
pub fn handler_catalogue(catalogue: &[Signature]) -> Vec<Signature> {
    const HOST_MODULES: &[&str] = &["net", "process", "fs", "env", "io", "args", "random"];
    catalogue
        .iter()
        .filter(|s| {
            !s.effect
                && s.observed_through.is_none()
                && s.verdict.is_none()
                && !HOST_MODULES.contains(&s.module)
        })
        .cloned()
        .collect()
}

const STATUSES: &[i64] = &[
    200, 201, 204, 301, 304, 400, 404, 418, 422, 299, 500, 503, 599, 103,
];

const HEADER_NAMES: &[&str] = &[
    "x-a",
    "X-Token",
    "content-type",
    "Cache-Control",
    "x-é-not-token",
    "Content-Length",
];

fn gen_response(b: &mut Builder) -> String {
    let status = |b: &mut Builder| -> String {
        if b.rng.chance(1, 4) {
            b.fuel = START_FUEL;
            gen_expr(b, &GenType::Int)
        } else {
            b.rng.pick(STATUSES).to_string()
        }
    };
    let mut resp = match b.rng.below(3) {
        0 => {
            b.fuel = START_FUEL;
            gen_expr(b, &GenType::Nominal("HttpResponse"))
        }
        1 => {
            let s = status(b);
            b.fuel = START_FUEL;
            let body = gen_expr(b, &GenType::String);
            format!("http.response({s}, {body})")
        }
        _ => {
            let s = status(b);
            b.fuel = START_FUEL;
            let body = gen_expr(b, &GenType::String);
            b.fuel = START_FUEL;
            let headers = gen_expr(
                b,
                &GenType::List(Box::new(GenType::Tuple2(
                    Box::new(GenType::String),
                    Box::new(GenType::String),
                ))),
            );
            format!("http.with_headers({s}, {body}, {headers})")
        }
    };
    for _ in 0..b.rng.below(3) {
        if b.rng.chance(1, 4) {
            let s = status(b);
            resp = format!("http.set_status({resp}, {s})");
            continue;
        }
        let name = if b.rng.chance(3, 4) {
            format!("\"{}\"", b.rng.pick(HEADER_NAMES))
        } else {
            b.fuel = START_FUEL;
            gen_expr(b, &GenType::String)
        };
        b.fuel = START_FUEL;
        let value = gen_expr(b, &GenType::String);
        resp = format!("http.set_header({resp}, {name}, {value})");
    }
    resp
}

/// A generated handler: `fn app(req: HttpRequest) -> Result[HttpResponse, String]`.
pub fn synthesize_handler(rng: &mut SplitMix64, catalogue: &[Signature]) -> String {
    let mut b = Builder {
        rng,
        catalogue,
        scope: vec![ScopeVar {
            name: "req".into(),
            ty: GenType::Nominal("HttpRequest"),
        }],
        stmts: Vec::new(),
        fuel: 0,
        fresh: 0,
        effect: false,
    };
    for (name, expr, ty) in READERS {
        if b.rng.chance(1, 2) {
            let ty = ty();
            b.stmts
                .push(format!("let {name}: {} = {expr}", ty.render()));
            b.scope.push(ScopeVar {
                name: (*name).into(),
                ty,
            });
        }
    }
    for _ in 0..b.rng.below(3) {
        let goal = extra_goal(b.rng);
        b.fuel = START_FUEL;
        let e = gen_expr(&mut b, &goal);
        let name = format!("x{}", b.fresh);
        b.fresh += 1;
        b.stmts.push(format!("let {name}: {} = {e}", goal.render()));
        b.scope.push(ScopeVar { name, ty: goal });
    }
    let resp = gen_response(&mut b);
    b.stmts.push(format!("let resp: HttpResponse = {resp}"));
    let tail = if b.rng.chance(1, 4) {
        b.fuel = START_FUEL;
        let cond = gen_expr(&mut b, &GenType::Bool);
        b.fuel = START_FUEL;
        let msg = gen_expr(&mut b, &GenType::String);
        format!("if {cond} then err({msg}) else ok(resp)")
    } else {
        "ok(resp)".to_string()
    };
    let mut src = String::from("fn app(req: HttpRequest) -> Result[HttpResponse, String] = {\n");
    for s in &b.stmts {
        src.push_str("  ");
        src.push_str(s);
        src.push('\n');
    }
    src.push_str("  ");
    src.push_str(&tail);
    src.push_str("\n}\n");
    src
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::oracle::serve::{plan_of, Plan};

    #[test]
    fn a_served_program_is_serve_shaped_and_carries_its_plan() {
        let src = served_program(
            &Plan::Sized { k: 4, n: 64 }.header(),
            CONSTANT_APP,
            &Call::serve(),
        );
        assert_eq!(plan_of(&src), Some(Plan::Sized { k: 4, n: 64 }));
        assert!(
            src.contains("import env\n") && src.contains("import http\n"),
            "{src}"
        );
        assert!(src.ends_with("effect fn main() -> Unit = {\n  let port = env.get(\"XF_SERVE_PORT\") ?? \"0\"\n  http.serve(int.parse(port) ?? 0, app)!\n}\n"), "{src}");
        let kept = served_program(
            &Plan::KeptScript.header(),
            CONSTANT_APP,
            &Call::keep_alive(-1),
        );
        assert!(kept.ends_with("  http.serve_keep_alive(int.parse(port) ?? 0, app, { ...http.serve_limits(), host: \"127.0.0.1\" }, -1)!\n}\n"), "{kept}");
    }

    #[test]
    fn a_kept_diamond_passes_the_limits_where_the_call_is_made() {
        let ps = diamond_projects(&Plan::KeptScript.header(), PROBE_APP, &Call::keep_alive(9));
        for (i, p) in ps.iter().enumerate() {
            for (path, src) in &p.files {
                let calls = src.contains("http.serve_keep_alive(");
                let made = path.ends_with("base.almd") || (i == 0 && path.ends_with("main.almd"));
                assert_eq!(calls, made, "{i} {path}:\n{src}");
                assert!(
                    !calls || src.contains("host: \"127.0.0.1\" }, 9)!"),
                    "{src}"
                );
            }
        }
    }

    #[test]
    fn each_diamond_path_reaches_serve_through_its_own_wrapper() {
        let ps = diamond_projects(&Plan::Script.header(), PROBE_APP, &Call::serve());
        assert_eq!(ps.len(), 3);
        let main = |i: usize| {
            ps[i]
                .files
                .iter()
                .find(|(p, _)| p == "app/src/main.almd")
                .unwrap()
                .1
                .clone()
        };
        assert!(main(0).contains("  http.serve(int.parse(port) ?? 0, app)!\n"));
        assert!(
            main(1).contains("import self.left\n")
                && main(1).contains("  left.call(int.parse(port) ?? 0, app)!\n")
        );
        assert!(
            main(2).contains("import self.right\n")
                && main(2).contains("  right.call(int.parse(port) ?? 0, app)!\n")
        );
        for i in 0..3 {
            assert_eq!(plan_of(&main(i)), Some(Plan::Script));
        }
    }

    #[test]
    fn generated_handlers_are_deterministic_pure_and_answer_a_response() {
        let all = super::super::build_catalogue();
        let cat = handler_catalogue(&all);
        assert!(cat.iter().all(|s| !s.effect));
        assert!(
            cat.iter()
                .any(|s| s.module == "http" && s.func == "with_headers"),
            "the response builders are pure and drawn"
        );
        let gen = |seed| synthesize_handler(&mut SplitMix64::for_program(7, seed), &cat);
        assert_eq!(gen(3), gen(3));
        let many: Vec<String> = (0..400).map(gen).collect();
        for h in &many {
            assert!(
                !h.contains("env.") && !h.contains("http.start(") && !h.contains("net."),
                "an effect in a pure handler:\n{h}"
            );
        }
        assert!(many.iter().all(|h| h
            .starts_with("fn app(req: HttpRequest) -> Result[HttpResponse, String] = {\n")
            && h.contains("  let resp: HttpResponse = ")));
        assert!(
            many.iter().any(|h| h.contains(" then err(")),
            "some handlers take the err path"
        );
        assert!(
            many.iter().any(|h| h.contains("http.body(req)")),
            "handlers read the request"
        );
    }
}
