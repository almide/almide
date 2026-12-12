//! `xtarget-fuzz inspect http.serve` (and `http.serve_keep_alive`): the
//! criteria for a function that serves until it is stopped. `http.serve(port, f)` makes no value a
//! program could print, and it returns only after a SIGTERM (ADR-0020
//! §5.6), so every probe is a served program the harness drives as a
//! client (`oracle/serve.rs`): start it at a port the harness chose, send
//! a fixed request sequence, SIGTERM it, and compare the client-side
//! transcript (each response's status, header set and de-framed body, the
//! verdicts on the host-managed fields, and a socket host's exit).
//!
//!   parity      a campaign of generated handlers over the fixed request
//!               set, on native, the embedded lane and `wasmtime serve`
//!               (the stock export, C-375): 0 unique findings
//!   complexity  n = the request body's bytes, k = requests per session:
//!               the counted judge's marginal k..2k requests at n..16n,
//!               on native and the embedded lane, a constant handler
//!   alloc       the embedded lane's live blocks after serve returned:
//!               the script and k sized requests served, then the SIGTERM
//!   diamond     the same session through `http.serve` and through two
//!               wrapper paths, on native and the embedded lane
//!
//! Every criterion has its own reading here; none is skipped.
//!
//! `http.serve_keep_alive` (C-475) is read the same way over ONE kept
//! connection: the parity and diamond scripts run on it and end with a
//! request that asks to close, a sized session sends its k bodies on it
//! (so k..2k is k kept requests and no connect), and the alloc session
//! leaves it open for the SIGTERM to close. `keep_alive_ms` is drawn per
//! parity program, a quarter of them at or below 0, where every answer must
//! close its connection. A session fails when the server closes a connection
//! it was to keep: nothing is measured over a second connect. The function is
//! declared `@targets(native, embedded)`, so those are its legs, the stock
//! build must refuse the call (E081), and each verdict names the
//! declaration. What these readings leave out is [`Served::uncovered`],
//! printed with every report.

use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use almide::stdlib_info::targets::Wasm;

use super::{alloc_part_exiting, judge, sandbox, toml_str, Ctx, World};
use crate::generator::serve_gen::{self, Call, CONSTANT_APP, PROBE_APP};
use crate::generator::Engine;
use crate::oracle::serve::{self as drv, Host, Plan, Session};
use crate::rng::SplitMix64;

/// The functions inspected as served sessions. A function here never
/// returns until its process is signalled; each one needs the readings
/// below, so a new entry is a new design, not a row to add.
pub const SERVED: &[&str] = &["http.serve", "http.serve_keep_alive"];

/// How the inspected function is called and driven.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Served {
    /// `http.serve`: one request per connection.
    Serve,
    /// `http.serve_keep_alive`: a session's requests on one connection.
    KeepAlive,
}

/// The `keep_alive_ms` of every probe that is not a parity program: longer
/// than any pause of the driver between two requests, so no connection
/// expires in a session.
const KEEP_MS: i64 = 60_000;

/// The `keep_alive_ms` a parity program draws from: values that keep the
/// connection for longer than a session, and values that keep none.
const KEEPING: &[i64] = &[30_000, KEEP_MS, 3_600_000, i64::MAX];
const NOT_KEEPING: &[i64] = &[0, -1, -i64::MAX];

impl Served {
    fn of(name: &str) -> Served {
        match name {
            "http.serve_keep_alive" => Served::KeepAlive,
            _ => Served::Serve,
        }
    }

    fn call(self) -> Call {
        match self {
            Served::Serve => Call::serve(),
            Served::KeepAlive => Call::keep_alive(KEEP_MS),
        }
    }

    /// The parity campaign's call and session for program `i` of `seed`.
    fn parity(self, seed: u64, i: u64) -> (Plan, Call) {
        if self == Served::Serve {
            return (Plan::Script, Call::serve());
        }
        let mut rng = SplitMix64::for_program(seed ^ 0x6b65_6570, i);
        if rng.chance(1, 4) {
            (Plan::UnkeptScript, Call::keep_alive(*rng.pick(NOT_KEEPING)))
        } else {
            (Plan::KeptScript, Call::keep_alive(*rng.pick(KEEPING)))
        }
    }

    fn script(self) -> Plan {
        match self {
            Served::Serve => Plan::Script,
            Served::KeepAlive => Plan::KeptScript,
        }
    }

    fn sized(self, k: u64, n: u64) -> Plan {
        match self {
            Served::Serve => Plan::Sized { k, n },
            Served::KeepAlive => Plan::KeptSized { k, n },
        }
    }

    fn script_then_sized(self, k: u64, n: u64) -> Plan {
        match self {
            Served::Serve => Plan::ScriptThenSized { k, n },
            Served::KeepAlive => Plan::KeptScriptThenSized { k, n },
        }
    }

    /// k's ceiling. For `http.serve` each request is a connection, and a
    /// session's server holds every one it closed in TIME_WAIT on its own
    /// port. A kept session holds one connection at any k; its ceiling only
    /// bounds the transcript.
    fn max_k(self) -> u64 {
        match self {
            Served::Serve => 256,
            Served::KeepAlive => 4096,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Served::Serve => "serve(n=request body bytes, k=requests)",
            Served::KeepAlive => "serve(n=request body bytes, k=requests on one kept connection)",
        }
    }

    /// What the criteria do not observe, and what does.
    fn uncovered(self) -> Option<&'static str> {
        match self {
            Served::Serve => None,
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

/// A verdict as the ledger reads it: one measured on fewer than every target
/// names the declaration (`declared_targets_problem` in
/// tests/stdlib_inspection_test.rs).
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

/// The default body size: 16n stays under `http.serve`'s 1 MiB body limit
/// (a larger body is a 413 before the handler, ADR-0020 §5.7), with room.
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
    // The embedded lane compiles on every run (see `Ctx::calibrate_scale`).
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
    let src = serve_gen::served_program(&plan.header(), &engine.serve_handler(seed, i), &call);
    (plan, src)
}

fn complexity_program(served: Served, n: u64, k: u64) -> String {
    serve_gen::served_program(&served.sized(k, n).header(), CONSTANT_APP, &served.call())
}

const ALLOC_K: u64 = 8;

fn alloc_program(served: Served, app: &str, n: u64) -> String {
    let plan = served.script_then_sized(ALLOC_K, n);
    serve_gen::served_program(&plan.header(), app, &served.call())
}

fn diamond_projects(served: Served) -> Vec<crate::generator::Project> {
    serve_gen::diamond_projects(&served.script().header(), PROBE_APP, &served.call())
}

// ── complexity ─────────────────────────────────────────────────────────

/// Criterion 2. The size is the request body (n bytes); a "call" is one
/// request served, so k..2k is the marginal cost of k more requests. The
/// handler answers a constant, so the series is `http.serve`'s own work:
/// reading and framing the request, building the record, writing the
/// response. The counted judge (`judge_counted`) and its wall-time
/// fallback run unchanged: each run is a session (`run_artifact`,
/// `run_counted`), its output the transcript. On a kept connection every
/// program connects once, for the readiness request, so the marginal holds
/// no accept, no connection setup and no close.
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

// ── alloc ──────────────────────────────────────────────────────────────

/// Criterion "alloc". `http.serve` returns after the SIGTERM, so "the call
/// leaves nothing live" has its ordinary reading: the embedded lane's
/// live-block count at exit, after serve answered the script and k sized
/// requests and returned. Two handlers: the probe app (every reader, an
/// err) and the constant one.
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

// ── diamond ────────────────────────────────────────────────────────────

/// Criterion 5. Three projects serve the same app: through `http.serve`
/// itself and through `left.call` / `right.call`, each a wrapper over
/// `base.call`. Each is driven by the same session on native (`almide
/// run`, which execs the program, #2809) and on the embedded lane; the
/// three transcripts must be equal on each leg, and the legs equal.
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

// ── parity ─────────────────────────────────────────────────────────────

/// One generated program's outcome.
#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    /// The checker refused the generated handler: a generator miss, not a
    /// finding (the campaign's `generator_rejects`).
    Rejected(String),
    /// Every leg answered alike and every verdict held.
    Clean,
    /// The handler trapped on a socket host, the same way on native and the
    /// embedded lane. The stock export answers its own 500 and discards the
    /// instance there (C-375), so that leg is not compared.
    TrappedAlike,
    /// A divergence, keyed by its signature for de-duplication.
    Finding(String),
}

/// Criteria 1 and 4: `--count` generated handlers (default 200) from
/// `--seed`, each served on native, the embedded lane and `wasmtime serve`
/// and driven by the fixed script. Findings are written under the temp dir
/// with the program and each leg's transcript. A function declared without
/// the stock target has no stock leg; its stock build must refuse the call.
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
        match stock_refuses(ctx, &parity_program(served, engine, seed, 0).1) {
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
    // A rerun of the seed must not show the last run's findings as its own.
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
        Served::KeepAlive => {
            let unkept = (0..count)
                .filter(|i| served.parity(seed, *i).0 == Plan::UnkeptScript)
                .count();
            format!(
                "programs (generated handlers, keep_alive_ms drawn): {} over a {}-request script on one kept connection, {unkept} with keep_alive_ms <= 0 over a {}-request script whose every answer closes",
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

/// The stock leg of a parity campaign.
enum Stock {
    Runs,
    /// This host cannot run it: the campaign cannot pass.
    Missing(String),
    /// The function is declared without it.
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

/// The stock build refuses `src` at check time with E081.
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

/// `wasmtime` runs p3 components by default from 46 on (the pin policy's
/// floor, `proofs/wasi-pin-policy.toml`); below it the stock leg cannot run.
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

/// Build and serve one generated program on every leg, and judge it.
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
    // Both socket hosts failed alike: a trap in the handler (the same
    // request, the same exit). A session that hung is a finding either way.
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
    // A handler that aborted is answered by the socket host's own 500 (the
    // same on native and embedded, checked above); on the stock export the
    // abort is a trap, which answers wasmtime's page and discards the
    // instance (C-375). That is the trap case under another name: the stock
    // leg is not compared (coordinator ruling 2026-11-16). A function with no
    // stock leg was compared on all of its legs.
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

/// Keep a finding's program and transcripts, and name it by its signature.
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

/// The part of a [`drv::first_difference`] (its last word): what a finding
/// is de-duplicated on, so one cause met at different requests counts once.
fn part_of(what: &str) -> &str {
    what.rsplit(' ').next().unwrap_or(what)
}

/// The first failed verdict of a transcript: `<name> FAILED: <why>`.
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

/// The socket host answered some request with its own handler-abort 500:
/// `500 [content-type: text/plain; x-content-type-options: nosniff]` and the
/// body `Internal Server Error (request <8 hex>)`. A handler cannot write the
/// host's request id, so the exact shape names the host's answer.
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

/// What native answered at the first differing request, in the terms a
/// cause is told apart by: a status outside 100..=599, a response native's
/// core refused (#2822: a 500 whose body names the refused field), or
/// neither.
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
        // A handler's own 500, even with the same words, carries no request id.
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
        // The served readings assume a server: a port, a handler, and no
        // value of its own. A SERVED entry that stops being one is caught.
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
            };
            assert_eq!(
                sig,
                format!("effect fn {func}(port: Int, handler: HttpHandler{more}"),
                "{f}"
            );
            assert_eq!(Served::of(f).call().func, *f);
        }
    }

    /// The stamp of a function declared on fewer targets names them, in the
    /// form tests/stdlib_inspection_test.rs reads.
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

    /// Both sides of `keep_alive_ms` are drawn, each with the session that
    /// asks for its behaviour.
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

    /// A session against the real server: `app` built natively by the
    /// workspace `almide`. None without a built `almide` (as
    /// `every_in_domain_probe_takes_the_success_path`).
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

    /// The driver against the real server: the probe app answers the script,
    /// returns from `http.serve` on the SIGTERM (exit 0), and every verdict
    /// holds.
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

    /// The kept sessions against the real server: the script on one
    /// connection answers what it answers on eight, a connection still open
    /// does not hold the stop, and a `keep_alive_ms` of 0 closes after every
    /// answer.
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
