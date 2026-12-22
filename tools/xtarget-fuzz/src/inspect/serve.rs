use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use almide::stdlib_info::targets::Wasm;

use super::{alloc_part_exiting, judge, sandbox, toml_str, Ctx, World};
use crate::generator::serve_gen::{self, Call, HandlerSide, CONSTANT_APP, PROBE_APP};
use crate::generator::Engine;
use crate::oracle::serve::{self as drv, Host, Plan, Session};
use crate::rng::SplitMix64;

/// The functions inspected as served sessions. A function here never
/// returns until its process is signalled; each one needs the readings
/// below, so a new entry is a new design, not a row to add. A function a
/// handler calls is a row of [`HANDLER_SIDE`] instead.
pub const SERVED: &[&str] = &["http.serve", "http.serve_keep_alive"];

/// The functions a handler calls on the request in hand, each inspected
/// inside `http.serve_keep_alive` with every handler opening with it
/// (ADR-0052). Unlike [`SERVED`], a new one is a row here.
pub const HANDLER_SIDE: &[HandlerSide] = &[HandlerSide {
    func: "http.receive",
    params: "req: HttpRequest",
    result: "Result[HttpRequest, String]",
    opening: "let req = {}(head)!",
    limits: ", handler_reads_body: true",
    failing: ", max_body_bytes: 8",
    uncovered: "not covered: a body that arrives after body_timeout_ms (408) or is framed wrongly (400), a second \
                receive of one request, an err the handler answers itself, and a handler that leaves the body \
                unread. The first two are timing or a malformed request; all are held on both servers by \
                tests/http_serve_receive_test.rs and crates/almide-rt-core/tests/http_server_receive.rs. \
                Keep-alive's own uncovered cases are http.serve_keep_alive's",
}];

/// Whether `name` is inspected as a served session.
pub fn inspects(name: &str) -> bool {
    SERVED.contains(&name) || HANDLER_SIDE.iter().any(|s| s.func == name)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Served {
    Serve,
    KeepAlive,
    Handler(&'static HandlerSide),
}

const KEEP_MS: i64 = 60_000;

const KEEPING: &[i64] = &[30_000, KEEP_MS, 3_600_000, i64::MAX];
const NOT_KEEPING: &[i64] = &[0, -1, -i64::MAX];

impl Served {
    fn of(name: &str) -> Served {
        if let Some(side) = HANDLER_SIDE.iter().find(|s| s.func == name) {
            return Served::Handler(side);
        }
        match name {
            "http.serve_keep_alive" => Served::KeepAlive,
            _ => Served::Serve,
        }
    }

    fn fields(self) -> &'static str {
        match self {
            Served::Handler(side) => side.limits,
            _ => "",
        }
    }

    fn call(self) -> Call {
        match self {
            Served::Serve => Call::serve(),
            _ => Call::keep_alive_under(KEEP_MS, self.fields()),
        }
    }

    fn parity(self, seed: u64, i: u64) -> (Plan, Call) {
        if self == Served::Serve {
            return (Plan::Script, Call::serve());
        }
        let mut rng = SplitMix64::for_program(seed ^ 0x6b65_6570, i);
        if rng.chance(1, 4) {
            let fields = match self {
                Served::Handler(side) => format!("{}{}", side.limits, side.failing),
                _ => String::new(),
            };
            (
                Plan::UnkeptScript,
                Call::keep_alive_under(*rng.pick(NOT_KEEPING), &fields),
            )
        } else {
            (
                Plan::KeptScript,
                Call::keep_alive_under(*rng.pick(KEEPING), self.fields()),
            )
        }
    }

    fn script(self) -> Plan {
        match self {
            Served::Serve => Plan::Script,
            _ => Plan::KeptScript,
        }
    }

    fn sized(self, k: u64, n: u64) -> Plan {
        match self {
            Served::Serve => Plan::Sized { k, n },
            _ => Plan::KeptSized { k, n },
        }
    }

    fn script_then_sized(self, k: u64, n: u64) -> Plan {
        match self {
            Served::Serve => Plan::ScriptThenSized { k, n },
            _ => Plan::KeptScriptThenSized { k, n },
        }
    }

    fn max_k(self) -> u64 {
        match self {
            Served::Serve => 256,
            _ => 4096,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Served::Serve => "serve(n=request body bytes, k=requests)",
            Served::KeepAlive => "serve(n=request body bytes, k=requests on one kept connection)",
            Served::Handler(_) => {
                "serve(n=request body bytes, k=requests on one kept connection, each handler opening with the function)"
            }
        }
    }

    fn app(self, app: &str) -> String {
        match self {
            Served::Handler(side) => serve_gen::opened(app, side, side.func),
            _ => app.to_string(),
        }
    }

    fn uncovered(self) -> Option<&'static str> {
        match self {
            Served::Serve => None,
            Served::Handler(side) => Some(side.uncovered),
            Served::KeepAlive => Some(
                "not covered: idle expiry (keep_alive_ms passing with no byte), eviction of the longest-waiting \
                 connection and `Connection: close` when max_in_flight runs out, several kept connections at once, \
                 pipelined requests, and the limits' own answers (413, 503; #5000). The first four are timing or \
                 concurrency between connections, held on both servers by \
                 crates/almide-rt-core/tests/http_server_keep_alive.rs",
            ),
        }
    }
}

fn marked(ctx: &Ctx, v: String) -> String {
    if ctx.targets.is_all() {
        return v;
    }
    match v.split_once(": ") {
        Some((verdict, rest)) => {
            format!("{verdict} (targets: {}): {rest}", ctx.targets.spelling())
        }
        None => v,
    }
}

fn default_n(counted: bool) -> u64 {
    if counted {
        16_384
    } else {
        65_536
    }
}

pub(super) fn inspect(ctx: &mut Ctx, engine: &Engine, name: &str, args: &[String]) {
    let served = Served::of(name);
    ctx.max_k = served.max_k();
    ctx.calibrate_scale = 10.0;
    let n: u64 = super::super::flag_value(args, "--n")
        .and_then(|s| s.parse().ok())
        .unwrap_or(default_n(ctx.icount));
    if 16 * n > 1 << 20 {
        eprintln!(
            "--n {n}: 16n passes the 1 MiB body limit, where serve answers 413 without the handler"
        );
        std::process::exit(2);
    }
    if let Some(out) = super::super::flag_value(args, "--emit") {
        let root = Path::new(out);
        let mut files = vec![
            ("call.almd".to_string(), complexity_program(served, n, 3)),
            (
                "alloc.almd".to_string(),
                alloc_program(served, PROBE_APP, n),
            ),
        ];
        for (i, p) in diamond_projects(served).into_iter().enumerate() {
            files.extend(
                p.files
                    .into_iter()
                    .map(|(f, s)| (format!("diamond-{}/{f}", ["d", "l", "r"][i]), s)),
            );
        }
        for i in 0..3 {
            files.push((
                format!("parity-{i}.almd"),
                parity_program(served, engine, 0, i).1,
            ));
        }
        for (path, src) in files {
            let file = root.join(path);
            if let Err(e) = file
                .parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|_| std::fs::write(&file, src))
            {
                eprintln!("{}: {e}", file.display());
                std::process::exit(2);
            }
        }
        let _ = std::fs::remove_dir_all(&ctx.dir);
        return;
    }
    let order = super::super::flag_value(args, "--order");
    let verdicts = [
        ("parity", parity(ctx, served, engine, args)),
        ("complexity", complexity(ctx, served, n, order)),
        ("alloc", alloc(ctx, served, n)),
        ("diamond", diamond(ctx, served)),
    ]
    .into_iter()
    .map(|(k, v)| (k, marked(ctx, v)))
    .collect::<Vec<_>>();
    let all_pass = verdicts.iter().all(|(_, v)| v.starts_with("PASS"));
    println!(
        "# {name} — {}",
        if all_pass {
            "all criteria PASS (stampable)"
        } else {
            "NOT stampable"
        }
    );
    for (k, v) in &verdicts {
        println!("{k} = {}", toml_str(v));
    }
    if let Some(u) = served.uncovered() {
        println!("# {u}");
    }
    crate::incomplete::print_report();
    let _ = std::fs::remove_dir_all(&ctx.dir);
    if !all_pass {
        std::process::exit(1);
    }
}

fn parity_program(served: Served, engine: &Engine, seed: u64, i: u64) -> (Plan, String) {
    let (plan, call) = served.parity(seed, i);
    let app = served.app(&engine.serve_handler(seed, i));
    let src = serve_gen::served_program(&plan.header(), &app, &call);
    (plan, src)
}

fn complexity_program(served: Served, n: u64, k: u64) -> String {
    serve_gen::served_program(
        &served.sized(k, n).header(),
        &served.app(CONSTANT_APP),
        &served.call(),
    )
}

const ALLOC_K: u64 = 8;

fn alloc_program(served: Served, app: &str, n: u64) -> String {
    let plan = served.script_then_sized(ALLOC_K, n);
    serve_gen::served_program(&plan.header(), &served.app(app), &served.call())
}

fn diamond_projects(served: Served) -> Vec<crate::generator::Project> {
    let header = served.script().header();
    match served {
        Served::Handler(side) => {
            serve_gen::handler_diamond_projects(&header, PROBE_APP, &served.call(), side)
        }
        _ => serve_gen::diamond_projects(&header, PROBE_APP, &served.call()),
    }
}

fn complexity(ctx: &Ctx, served: Served, n: u64, order: Option<&str>) -> String {
    let programs = |m: u64, k: u64| {
        (
            complexity_program(served, m, k),
            complexity_program(served, m, 0),
        )
    };
    match judge(ctx, served.label(), order, n, &programs) {
        Ok(s) => format!("PASS: {s}"),
        Err(s) => format!("FAIL: {s}"),
    }
}

fn alloc(ctx: &Ctx, served: Served, n: u64) -> String {
    let mut parts = Vec::new();
    let mut ok = true;
    for (label, app) in [("probe-app", PROBE_APP), ("constant-app", CONSTANT_APP)] {
        let src = alloc_program(served, app, n);
        let file = ctx.dir.join(format!("a{:016x}.almd", super::hash(&src)));
        if std::fs::write(&file, &src).is_err() {
            return "SKIP: scratch write failed".into();
        }
        let world = match World::for_program(&ctx.dir, &src) {
            Ok(w) => w,
            Err(e) => return format!("SKIP: {e}"),
        };
        let mut cmd = Command::new(&ctx.almide);
        cmd.arg("run")
            .arg(&file)
            .args(["--target", "wasm", crate::incomplete::FLAG, "--"])
            .args(sandbox::ARGS)
            .env("ALMIDE_WASM_ALLOC_COUNT", "1");
        world.enter(&mut cmd);
        let plan = served.script_then_sized(ALLOC_K, n);
        match drv::drive_socket(&mut cmd, &plan, false) {
            Ok(s) => {
                let (pass, part) = alloc_part_exiting(label, &s.output, 0);
                ok &= pass;
                parts.push(format!(
                    "{part} after {} requests and the SIGTERM",
                    plan.requests().len()
                ));
            }
            Err(e) => {
                ok = false;
                parts.push(format!("{label} session failed: {e}"));
            }
        }
    }
    format!("{}: {}", if ok { "PASS" } else { "FAIL" }, parts.join(", "))
}

fn diamond(ctx: &Ctx, served: Served) -> String {
    let mut legs: [Vec<String>; 2] = [Vec::new(), Vec::new()];
    for (p, project) in ["d", "l", "r"].into_iter().zip(diamond_projects(served)) {
        let root = ctx.dir.join(format!("diamond-serve-{p}"));
        let entry = match project.write_granted(&root, &ctx.almide) {
            Ok(entry) => entry,
            Err(e) => return format!("SKIP: {e}"),
        };
        for (i, wasm) in [false, true].into_iter().enumerate() {
            let world = match World::for_program(&ctx.dir, "") {
                Ok(w) => w,
                Err(e) => return format!("SKIP: {e}"),
            };
            let mut c = Command::new(&ctx.almide);
            c.arg("run").arg(&entry);
            if wasm {
                c.args(["--target", "wasm", crate::incomplete::FLAG]);
            }
            c.arg("--").args(sandbox::ARGS);
            world.enter(&mut c);
            c.current_dir(root.join("app"));
            match drv::drive_socket(&mut c, &served.script(), false) {
                Ok(s) => legs[i].push(s.transcript),
                Err(e) => {
                    return format!(
                        "FAIL: path {p} on {}: {e}",
                        if wasm { "wasm" } else { "native" }
                    )
                }
            }
        }
    }
    diamond_verdict(&legs[0], &legs[1])
}

fn diamond_verdict(native: &[String], wasm: &[String]) -> String {
    let same_three = |t: &[String]| t.len() == 3 && t[0] == t[1] && t[0] == t[2];
    let lines = native.first().map_or(0, |t| t.lines().count());
    match (same_three(native), same_three(wasm), native == wasm) {
        _ if !native.iter().chain(wasm).all(|t| drv::verdicts_hold(t)) => format!("FAIL: a host-field verdict failed: {native:?} / {wasm:?}"),
        _ if !native.iter().chain(wasm).all(|t| t.ends_with("exit 0\n")) => format!("FAIL: a path did not return from serve on the SIGTERM: {native:?} / {wasm:?}"),
        (true, true, true) => format!("PASS: direct = via left = via right on both legs ({lines} transcript line(s) per path: {} responses and exit 0)", lines - 1),
        (false, _, _) => format!("FAIL: the three paths differ on native: {}", drv::first_difference(&native[0], native.get(1).unwrap_or(&String::new())).unwrap_or_else(|| "right".into())),
        (_, false, _) => format!("FAIL: the three paths differ on wasm: {}", drv::first_difference(&wasm[0], wasm.get(1).unwrap_or(&String::new())).unwrap_or_else(|| "right".into())),
        (true, true, false) => format!("FAIL: native vs wasm: {}", drv::first_difference(&native[0], &wasm[0]).unwrap_or_default()),
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    Rejected(String),
    Clean,
    TrappedAlike,
    Finding(String),
}

fn parity(ctx: &Ctx, served: Served, engine: &Engine, args: &[String]) -> String {
    let count: u64 = super::super::flag_value(args, "--count")
        .and_then(|s| s.parse().ok())
        .unwrap_or(200);
    let jobs: u64 = super::super::flag_value(args, "--jobs")
        .and_then(|s| s.parse().ok())
        .unwrap_or(4)
        .max(1);
    let seed: u64 = super::super::flag_value(args, "--seed")
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or_default()
        });
    let stock = if ctx.targets.wasm == Wasm::All {
        Stock::of(stock_serves_p3(&ctx.wasmtime))
    } else {
        let checked = (0..count)
            .map(|i| parity_program(served, engine, seed, i).1)
            .find(|src| checks_natively(ctx, src))
            .unwrap_or_else(|| parity_program(served, engine, seed, 0).1);
        match stock_refuses(ctx, &checked) {
            Ok(()) => Stock::Undeclared,
            Err(e) => {
                return format!(
                    "FAIL: declared @targets({}), and {e}",
                    ctx.targets.spelling()
                )
            }
        }
    };
    let findings_dir = std::env::temp_dir().join(format!("xtarget-serve-findings-{seed}"));
    let _ = std::fs::remove_dir_all(&findings_dir);
    let next = AtomicU64::new(0);
    let results: Mutex<Vec<(u64, Outcome)>> = Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..jobs {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                if i >= count {
                    break;
                }
                let (plan, src) = parity_program(served, engine, seed, i);
                let out = one_program(ctx, &plan, &src, i, &stock, &findings_dir);
                results.lock().unwrap().push((i, out));
            });
        }
    });
    let results = results.into_inner().unwrap();
    let rejected: Vec<&String> = results
        .iter()
        .filter_map(|(_, o)| {
            if let Outcome::Rejected(e) = o {
                Some(e)
            } else {
                None
            }
        })
        .collect();
    let clean = results.iter().filter(|(_, o)| *o == Outcome::Clean).count();
    let trapped = results
        .iter()
        .filter(|(_, o)| *o == Outcome::TrappedAlike)
        .count();
    let mut sigs: Vec<(String, u64)> = Vec::new();
    for (i, o) in &results {
        if let Outcome::Finding(sig) = o {
            if !sigs.iter().any(|(s, _)| s == sig) {
                sigs.push((sig.clone(), *i));
            }
        }
    }
    sigs.sort();
    let answered = results.len() - rejected.len();
    let legs = match &stock {
        Stock::Runs => "native, embedded, stock (wasmtime serve)".to_string(),
        Stock::Missing(why) => format!("native, embedded; stock NOT run: {why}"),
        Stock::Undeclared => "native, embedded (stock is not declared: E081)".to_string(),
    };
    let what = match served {
        Served::Serve => format!(
            "generated handlers over a {}-request script",
            Plan::Script.requests().len()
        ),
        Served::KeepAlive | Served::Handler(_) => {
            let unkept = (0..count)
                .filter(|i| served.parity(seed, *i).0 == Plan::UnkeptScript)
                .count();
            let (opening, failing) = match served {
                Served::Handler(side) => (
                    format!(" opening with `{}`", side.opening_via(side.func)),
                    format!(" and{}", side.failing.trim_start_matches(',')),
                ),
                _ => (String::new(), String::new()),
            };
            format!(
                "programs (generated handlers{opening}, keep_alive_ms drawn): {} over a {}-request script on one kept connection, {unkept} with keep_alive_ms <= 0{failing} over a {}-request script whose every answer closes",
                count as usize - unkept,
                Plan::KeptScript.requests().len(),
                Plan::UnkeptScript.requests().len()
            )
        }
    };
    let uncompared = match stock {
        Stock::Undeclared => "",
        _ => " (stock not compared, C-375)",
    };
    let reject_note = rejected
        .first()
        .map(|e| format!(" (first: {e})"))
        .unwrap_or_default();
    let mut line = format!(
        "seed {seed}, {count} {what}; legs {legs}; {answered} served, {clean} clean on every leg, {trapped} trapped alike on the socket hosts{uncompared}; {} generator rejects{reject_note}; unique findings {}",
        rejected.len(),
        sigs.len()
    );
    if !sigs.is_empty() {
        let shown: Vec<String> = sigs
            .iter()
            .map(|(s, i)| format!("[{s}] e.g. #{i}"))
            .collect();
        line.push_str(&format!(
            ": {} — programs and transcripts in {}",
            shown.join("; "),
            findings_dir.display()
        ));
    }
    let pass = sigs.is_empty() && clean > 0 && !matches!(stock, Stock::Missing(_));
    format!("{}: {line}", if pass { "PASS" } else { "FAIL" })
}

enum Stock {
    Runs,
    Missing(String),
    Undeclared,
}

impl Stock {
    fn of(r: Result<(), String>) -> Stock {
        match r {
            Ok(()) => Stock::Runs,
            Err(why) => Stock::Missing(why),
        }
    }
}

fn checks_natively(ctx: &Ctx, src: &str) -> bool {
    let file = ctx.dir.join("stock-probe.almd");
    std::fs::write(&file, src).is_ok()
        && Command::new(&ctx.almide)
            .arg("check")
            .arg(&file)
            .output()
            .is_ok_and(|o| o.status.success())
}

fn stock_refuses(ctx: &Ctx, src: &str) -> Result<(), String> {
    let file = ctx.dir.join("stock-refused.almd");
    std::fs::write(&file, src).map_err(|e| format!("scratch write failed: {e}"))?;
    let o = Command::new(&ctx.almide)
        .arg("check")
        .arg(&file)
        .args(["--target", "wasm"])
        .output()
        .map_err(|e| format!("almide check did not run: {e}"))?;
    if !o.status.success() && String::from_utf8_lossy(&o.stderr).contains("E081") {
        return Ok(());
    }
    Err(format!(
        "`almide check --target wasm` does not refuse it with E081: {}",
        super::first_error(&o.stderr)
    ))
}

fn stock_serves_p3(wasmtime: &Path) -> Result<(), String> {
    let v = Command::new(wasmtime)
        .arg("--version")
        .output()
        .map_err(|e| format!("no wasmtime: {e}"))?;
    let text = String::from_utf8_lossy(&v.stdout).into_owned();
    let major = text
        .split_whitespace()
        .nth(1)
        .and_then(|v| v.split('.').next()?.parse::<u32>().ok())
        .unwrap_or(0);
    if major < 46 {
        return Err(format!("{} is below the p3 floor (46)", text.trim()));
    }
    Ok(())
}

fn one_program(
    ctx: &Ctx,
    plan: &Plan,
    src: &str,
    i: u64,
    stock: &Stock,
    findings: &Path,
) -> Outcome {
    let dir = ctx.dir.join(format!("serve-{i}"));
    let _ = std::fs::create_dir_all(&dir);
    let file = dir.join("app.almd");
    if std::fs::write(&file, src).is_err() {
        return Outcome::Finding("scratch write failed".into());
    }
    let check = Command::new(&ctx.almide).arg("check").arg(&file).output();
    match check {
        Ok(o) if o.status.success() => {}
        Ok(o) => return Outcome::Rejected(super::first_error(&o.stderr)),
        Err(e) => return Outcome::Finding(format!("almide check did not run: {e}")),
    }
    let bin = dir.join("app.bin");
    match Command::new(&ctx.almide)
        .arg("build")
        .arg(&file)
        .arg("-o")
        .arg(&bin)
        .output()
    {
        Ok(o) if o.status.success() => {}
        Ok(o) => {
            return record(
                findings,
                i,
                src,
                &[],
                "native build failed".into(),
                &super::first_error(&o.stderr),
            )
        }
        Err(e) => return Outcome::Finding(format!("almide build did not run: {e}")),
    }
    let socket = |native: bool| -> Result<Session, String> {
        let world = World::for_program(&ctx.dir, src)?;
        let mut c = if native {
            Command::new(&bin)
        } else {
            let mut c = Command::new(&ctx.almide);
            c.arg("run")
                .arg(&file)
                .args(["--target", "wasm", crate::incomplete::FLAG, "--"]);
            c
        };
        c.args(sandbox::ARGS);
        world.enter(&mut c);
        drv::drive_socket(&mut c, plan, false)
    };
    let native = socket(true);
    let embedded = socket(false);
    let (nv, ev) = (drv::leg_view(&native), drv::leg_view(&embedded));
    let mut views = vec![("native", nv.clone()), ("embedded", ev.clone())];
    if nv != ev {
        let what = drv::first_difference(&nv, &ev).unwrap_or_default();
        return record(
            findings,
            i,
            src,
            &views,
            format!("native vs embedded: {}", part_of(&what)),
            &what,
        );
    }
    for (leg, v) in &views {
        if !drv::verdicts_hold(v) {
            let what = failed_verdict(v);
            return record(
                findings,
                i,
                src,
                &views,
                format!(
                    "{leg}: the {} verdict failed",
                    what.split(' ').next().unwrap_or("")
                ),
                &what,
            );
        }
    }
    if native.is_err() {
        if nv.contains("exited before answering") {
            return Outcome::TrappedAlike;
        }
        let what = nv.trim().to_string();
        return record(
            findings,
            i,
            src,
            &views,
            format!(
                "both socket hosts: {}",
                what.split(" (").next().unwrap_or("")
            ),
            &what,
        );
    }
    if !nv.ends_with("exit 0\n") {
        return record(
            findings,
            i,
            src,
            &views,
            "serve did not return 0 after the SIGTERM on either socket host".into(),
            nv.lines().last().unwrap_or(""),
        );
    }
    if matches!(stock, Stock::Undeclared) {
        let _ = std::fs::remove_dir_all(&dir);
        return Outcome::Clean;
    }
    if handler_aborted(&nv) {
        return Outcome::TrappedAlike;
    }
    if !matches!(stock, Stock::Runs) {
        return Outcome::Clean;
    }
    let wasm = dir.join("app.wasm");
    match Command::new(&ctx.almide)
        .arg("build")
        .arg(&file)
        .args(["--target", "wasm", crate::incomplete::FLAG, "-o"])
        .arg(&wasm)
        .output()
        .map(|mut o| {
            crate::incomplete::take(&mut o.stderr);
            o
        }) {
        Ok(o) if o.status.success() => {}
        Ok(o) => {
            return record(
                findings,
                i,
                src,
                &views,
                "stock build refused a serve-shaped program".into(),
                &super::first_error(&o.stderr),
            )
        }
        Err(e) => return Outcome::Finding(format!("almide build did not run: {e}")),
    }
    let wasmtime = ctx.wasmtime.clone();
    let stock_run = drv::drive_fresh(
        &mut |port| {
            let mut c = Command::new(&wasmtime);
            c.arg("serve")
                .arg("--addr")
                .arg(format!("127.0.0.1:{port}"))
                .arg(&wasm);
            c
        },
        Host::Stock,
        &Plan::Script,
        false,
    );
    let sv = drv::leg_view(&stock_run);
    views.push(("stock", sv.clone()));
    let nr = drv::responses(&nv);
    if nr != sv {
        let what = drv::first_difference(&nr, &sv).unwrap_or_default();
        let cause = native_cause(&nr, &what);
        return record(
            findings,
            i,
            src,
            &views,
            format!("native vs stock: {} ({cause})", part_of(&what)),
            &what,
        );
    }
    if !drv::verdicts_hold(&sv) {
        let what = failed_verdict(&sv);
        return record(
            findings,
            i,
            src,
            &views,
            format!(
                "stock: the {} verdict failed",
                what.split(' ').next().unwrap_or("")
            ),
            &what,
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
    Outcome::Clean
}

fn record(
    findings: &Path,
    i: u64,
    src: &str,
    views: &[(&str, String)],
    sig: String,
    detail: &str,
) -> Outcome {
    let dir = findings.join(format!("{i:04}"));
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join("app.almd"), src);
    for (leg, v) in views {
        let _ = std::fs::write(dir.join(format!("{leg}.txt")), v);
    }
    let _ = std::fs::write(dir.join("signature.txt"), format!("{sig}\n{detail}\n"));
    Outcome::Finding(sig)
}

fn part_of(what: &str) -> &str {
    what.rsplit(' ').next().unwrap_or(what)
}

fn failed_verdict(t: &str) -> String {
    t.lines()
        .find_map(|l| {
            l.find(" FAILED: ").map(|at| {
                format!(
                    "{}{}",
                    l[..at].rsplit(['(', ' ']).next().unwrap_or(""),
                    &l[at..]
                )
            })
        })
        .or_else(|| {
            t.lines()
                .find(|l| l.contains("-> UNPARSEABLE"))
                .map(|l| format!("parse {l}"))
        })
        .unwrap_or_default()
}

fn handler_aborted(view: &str) -> bool {
    const HEAD: &str =
        " -> HTTP/1.1 500 [content-type: text/plain; x-content-type-options: nosniff] body=Internal Server Error (request ";
    view.lines().any(|l| {
        l.find(HEAD).is_some_and(|at| {
            let id = &l[at + HEAD.len()..];
            id.len() > 9
                && id[..8].bytes().all(|b| b.is_ascii_hexdigit())
                && id[8..].starts_with(')')
        })
    })
}

fn native_cause(native: &str, what: &str) -> &'static str {
    let at = what.split(' ').next().unwrap_or("");
    let Some(line) = native.lines().find(|l| l.split(' ').next() == Some(at)) else {
        return "native line missing";
    };
    let status = line
        .split(" -> ")
        .nth(1)
        .and_then(|r| r.split(' ').nth(1))
        .and_then(|s| s.parse::<i64>().ok());
    let headers = line
        .split_once(" [")
        .and_then(|(_, h)| h.split_once("] body="))
        .map_or("", |(h, _)| h);
    let control = (0u8..0x20)
        .filter(|b| *b != b'\t')
        .chain([0x7f])
        .any(|b| headers.contains(&format!("\\x{b:02x}")));
    match status {
        Some(s) if !(100..=599).contains(&s) => "native wrote a status outside 100..=599",
        Some(s) if (100..200).contains(&s) => "native wrote a 1xx as the final response",
        Some(500) if line.contains("body=Internal error: response header") => {
            "native refused a response header, #2822"
        }
        Some(_) if control => "native wrote a header value holding a control byte",
        Some(_) => "native status in 200..=599",
        None => "native wrote no parseable status line",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(body: &str) -> String {
        format!("#0 GET / -> HTTP/1.1 200 [] body={body} (status ok, fields ok, date ok, framing ok, connection ok, reason ok)\nexit 0\n")
    }

    #[test]
    fn only_the_hosts_own_abort_500_reads_as_a_handler_abort() {
        let abort = "#0 GET / -> HTTP/1.1 500 [content-type: text/plain; x-content-type-options: nosniff] body=Internal Server Error (request 94979fac) (status ok, fields ok, date ok, framing ok, connection ok, reason ok)\nexit 0\n";
        assert!(handler_aborted(abort));
        assert!(!handler_aborted(&t("Internal Server Error")));
        let own = abort.replace("(request 94979fac)", "(request nothex!)");
        assert!(!handler_aborted(&own));
        assert!(!handler_aborted(&t("ok")));
    }

    #[test]
    fn the_diamond_passes_only_when_three_paths_and_both_legs_agree() {
        let same = vec![t("a"), t("a"), t("a")];
        assert!(diamond_verdict(&same, &same).starts_with("PASS: direct = via left = via right on both legs (2 transcript line(s) per path: 1 responses and exit 0)"));
        assert!(diamond_verdict(&[t("a"), t("b"), t("a")], &same)
            .starts_with("FAIL: the three paths differ on native: #0 GET body"));
        assert!(diamond_verdict(&same, &[t("b"), t("b"), t("b")])
            .starts_with("FAIL: native vs wasm: #0 GET body"));
        let not_returned: Vec<String> =
            same.iter().map(|s| s.replace("exit 0", "exit 1")).collect();
        assert!(diamond_verdict(&not_returned, &not_returned)
            .starts_with("FAIL: a path did not return"));
    }

    #[test]
    fn every_served_function_is_declared_with_a_function_parameter_and_a_unit_return() {
        const HTTP: &str = include_str!("../../../../stdlib/http.almd");
        for f in SERVED {
            let (module, func) = f.split_once('.').unwrap();
            assert_eq!(
                module, "http",
                "{f}: only http's declarations are read here"
            );
            let sig = HTTP
                .lines()
                .find(|l| l.starts_with(&format!("effect fn {func}(")))
                .unwrap_or_else(|| panic!("{f}: not declared in stdlib/http.almd"));
            let more = match Served::of(f) {
                Served::Serve => ") -> Unit = _",
                Served::KeepAlive => {
                    ", limits: ServeLimits, keep_alive_ms: Int) -> Unit = http.__serve_keep_alive("
                }
                Served::Handler(_) => unreachable!("{f} is served"),
            };
            assert_eq!(
                sig,
                format!("effect fn {func}(port: Int, handler: HttpHandler{more}"),
                "{f}"
            );
            assert_eq!(Served::of(f).call().func, *f);
        }
    }

    const SIDE: HandlerSide = HandlerSide {
        func: "http.receive",
        params: "req: HttpRequest",
        result: "Result[HttpRequest, String]",
        opening: "let req = {}(head)!",
        limits: ", handler_reads_body: true",
        failing: ", max_body_bytes: 8",
        uncovered: "not covered: x",
    };

    #[test]
    fn every_handler_side_function_is_declared_as_its_row_says_and_is_not_served() {
        for side in HANDLER_SIDE {
            let (module, func) = side.func.split_once('.').unwrap();
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(format!("../../stdlib/{module}.almd"));
            let src = std::fs::read_to_string(&path).unwrap();
            let decl = format!("effect fn {func}({}) -> {} = ", side.params, side.result);
            assert!(
                src.lines().any(|l| l.starts_with(&decl)),
                "{}: no `{decl}`",
                side.func
            );
            assert!(!SERVED.contains(&side.func), "{}", side.func);
            assert!(
                side.opening.contains("{}") && side.opening.contains("(head"),
                "{}",
                side.func
            );
            assert!(inspects(side.func) && Served::of(side.func) == Served::Handler(side));
        }
        assert!(!inspects("http.response") && inspects("http.serve"));
    }

    #[test]
    fn a_handler_side_inspection_opens_every_handler_with_the_function_under_its_limits() {
        let served = Served::Handler(&SIDE);
        let opened = served.app(CONSTANT_APP);
        assert_eq!(opened, "effect fn app(head: HttpRequest) -> Result[HttpResponse, String] = {\n  let req = http.receive(head)!\n  ok(http.response(200, \"ok\"))\n}\n");
        assert!(served.app(PROBE_APP).starts_with("effect fn app(head: HttpRequest) -> Result[HttpResponse, String] = {\n  let req = http.receive(head)!\n  {\n    let path = http.path(req)\n"));
        assert_eq!(
            served.call(),
            Call::keep_alive_under(KEEP_MS, ", handler_reads_body: true")
        );
        let drawn: Vec<(Plan, Call)> = (0..200).map(|i| served.parity(7, i)).collect();
        assert!(drawn.contains(&(
            Plan::KeptScript,
            Call::keep_alive_under(KEEP_MS, SIDE.limits)
        )));
        assert!(drawn.contains(&(
            Plan::UnkeptScript,
            Call::keep_alive_under(0, ", handler_reads_body: true, max_body_bytes: 8")
        )));
        for (i, (plan, _)) in drawn.iter().enumerate() {
            assert_eq!(
                *plan,
                Served::KeepAlive.parity(7, i as u64).0,
                "the plans are keep-alive's"
            );
        }
        let (_, src) = parity_program(
            served,
            &crate::generator::Engine::with_family(
                std::path::Path::new("/nonexistent"),
                crate::generator::Family::Synthesis,
            ),
            7,
            1,
        );
        assert!(src.contains("effect fn app(head: HttpRequest) -> Result[HttpResponse, String] = {\n  let req = http.receive(head)!\n  {\n"), "{src}");
        assert!(src.contains(", handler_reads_body: true"), "{src}");
    }

    #[test]
    fn a_handler_side_diamond_wraps_the_function_and_serves_each_path_alike() {
        let served = Served::Handler(&SIDE);
        let ps = diamond_projects(served);
        assert_eq!(ps.len(), 3);
        let file = |i: usize, f: &str| {
            ps[i]
                .files
                .iter()
                .find(|(p, _)| p.ends_with(f))
                .unwrap()
                .1
                .clone()
        };
        assert_eq!(file(0, "base.almd"), "import http\n\npub effect fn call(req: HttpRequest) -> Result[HttpRequest, String] = http.receive(req)\n");
        assert_eq!(file(0, "left.almd"), "import http\nimport self.base\n\npub effect fn call(req: HttpRequest) -> Result[HttpRequest, String] = base.call(req)\n");
        for (i, callee) in ["http.receive", "left.call", "right.call"]
            .into_iter()
            .enumerate()
        {
            let main = file(i, "main.almd");
            assert!(
                main.contains(&format!("  let req = {callee}(head)!\n")),
                "{main}"
            );
            assert!(main.contains("  http.serve_keep_alive(int.parse(port) ?? 0, app, { ...http.serve_limits(), host: \"127.0.0.1\", handler_reads_body: true }, 60000)!\n"), "{main}");
            assert_eq!(crate::oracle::serve::plan_of(&main), Some(Plan::KeptScript));
        }
    }

    #[test]
    fn a_verdict_on_declared_targets_names_them() {
        use almide::stdlib_info::targets::Targets;
        let ctx = |targets| Ctx {
            almide: Default::default(),
            wasmtime: Default::default(),
            memshim: None,
            dir: Default::default(),
            icount: false,
            max_k: 1,
            calibrate_scale: 1.0,
            targets,
            own_task_only: false,
        };
        let all = ctx(Targets::ALL);
        assert_eq!(marked(&all, "PASS: seed 1".into()), "PASS: seed 1");
        let host = ctx(Targets::parse_args("native, embedded").unwrap());
        assert_eq!(
            marked(&host, "PASS: seed 1: x".into()),
            "PASS (targets: native, embedded): seed 1: x"
        );
        assert!(marked(&host, "FAIL: why".into()).starts_with("FAIL (targets: "));
    }

    #[test]
    fn a_kept_parity_draws_both_sides_of_keep_alive_ms() {
        let drawn: Vec<(Plan, Call)> = (0..200).map(|i| Served::KeepAlive.parity(7, i)).collect();
        for (ms, plan) in KEEPING
            .iter()
            .map(|m| (m, Plan::KeptScript))
            .chain(NOT_KEEPING.iter().map(|m| (m, Plan::UnkeptScript)))
        {
            assert!(
                drawn.contains(&(plan.clone(), Call::keep_alive(*ms))),
                "{ms} {plan:?}"
            );
        }
        assert!(drawn
            .iter()
            .all(|(p, _)| matches!(p, Plan::KeptScript | Plan::UnkeptScript)));
        assert_eq!(drawn[3], Served::KeepAlive.parity(7, 3));
    }

    fn native_session(tag: &str, app: &str, plan: &Plan, call: &Call) -> Option<Session> {
        let bin =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/release/almide");
        if !bin.exists() {
            eprintln!("skipping: no workspace almide binary");
            return None;
        }
        let dir =
            std::env::temp_dir().join(format!("xtarget-serve-e2e-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = serve_gen::served_program(&plan.header(), app, call);
        let file = dir.join("app.almd");
        std::fs::write(&file, &src).unwrap();
        let exe = dir.join("app.bin");
        let built = Command::new(&bin)
            .arg("build")
            .arg(&file)
            .arg("-o")
            .arg(&exe)
            .output()
            .unwrap();
        assert!(
            built.status.success(),
            "{}",
            String::from_utf8_lossy(&built.stderr)
        );
        let s = drv::drive_socket(&mut Command::new(&exe), plan, false).expect("session");
        let _ = std::fs::remove_dir_all(&dir);
        Some(s)
    }

    #[test]
    fn the_probe_app_answers_the_script_natively_and_returns_from_serve() {
        let Some(s) = native_session("serve", PROBE_APP, &Plan::Script, &Call::serve()) else {
            return;
        };
        let lines: Vec<&str> = s.transcript.lines().collect();
        assert_eq!(
            lines.len(),
            Plan::Script.requests().len() + 1,
            "{}",
            s.transcript
        );
        assert!(drv::verdicts_hold(&s.transcript), "{}", s.transcript);
        assert_eq!(*lines.last().unwrap(), "exit 0");
        assert!(lines[2].starts_with("#2 POST /echo -> HTTP/1.1 200 [content-type: text/plain; charset=utf-8; x-content-type-options: nosniff; x-token: abc] body=POST /echo [] \\xe6\\x97\\xa5"), "{}", lines[2]);
        assert!(lines[3].starts_with("#3 PUT /a/b -> HTTP/1.1 418 [content-type: text/plain; charset=utf-8; x-content-type-options: nosniff; x-kind: teapot] body=a\\xef\\xbf\\xbdb"), "{}", lines[3]);
        assert!(lines[7].starts_with("#7 GET /missing -> HTTP/1.1 500 [content-type: text/plain; x-content-type-options: nosniff] body=Internal Server Error (request "), "{}", lines[7]);
    }

    #[test]
    fn the_kept_sessions_answer_natively_as_the_closing_ones_do() {
        let keep = Served::KeepAlive;
        let Some(kept) = native_session("kept", PROBE_APP, &keep.script(), &keep.call()) else {
            return;
        };
        let own = native_session("own", PROBE_APP, &Plan::Script, &Call::serve()).unwrap();
        let lines = |s: &Session| -> Vec<String> {
            assert!(drv::verdicts_hold(&s.transcript), "{}", s.transcript);
            assert!(s.transcript.ends_with("exit 0\n"), "{}", s.transcript);
            s.transcript.lines().map(str::to_string).collect()
        };
        let (kept, own) = (lines(&kept), lines(&own));
        assert_eq!(kept.len(), own.len() + 1);
        assert_eq!(kept[..7], own[..7]);
        let sized = keep.sized(4, 100_000);
        let s = native_session("sized", CONSTANT_APP, &sized, &keep.call()).unwrap();
        assert_eq!(lines(&s).len(), 6);
        let unkept = Call::keep_alive(0);
        let s = native_session("unkept", PROBE_APP, &Plan::UnkeptScript, &unkept).unwrap();
        assert_eq!(lines(&s)[..7], own[..7]);
    }

    #[test]
    fn the_default_sizes_stay_under_the_body_limit() {
        for counted in [true, false] {
            let n = default_n(counted);
            let top = if counted { 16 * n } else { 4 * n };
            assert!(
                top < 1 << 20,
                "n={n}: the largest body {top} would be a 413"
            );
        }
    }
}
