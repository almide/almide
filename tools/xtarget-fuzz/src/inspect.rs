use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::generator::{
    inspect_gen::{Target, ERR_PATH, OFF_DOMAIN},
    Engine, Family,
};
use crate::oracle::sandbox::{self, World};
use almide::stdlib_info::targets::{Targets, Wasm};

mod aborts;
mod buf;
mod declared;
mod serve;
mod sink;

const NOISE_FLOOR: Duration = Duration::from_millis(60);
const CALIBRATE_TARGET: Duration = Duration::from_millis(250);
const MAX_K: u64 = 1 << 22;

struct Ctx {
    almide: PathBuf,
    wasmtime: PathBuf,
    dir: PathBuf,
    icount: bool,
    memshim: Option<PathBuf>,
    max_k: u64,
    calibrate_scale: f64,
    targets: Targets,
    own_task_only: bool,
}

#[derive(Clone, Copy)]
enum Leg {
    Native,
    Wasm,
}

pub fn cmd_inspect(args: &[String]) {
    let Some(name) = args
        .iter()
        .find(|a| !a.starts_with("--") && a.contains('.'))
        .cloned()
    else {
        eprintln!("usage: xtarget-fuzz inspect <module.fn> [--order 1|log|n|nlogn|n2] [--order-rebind ..] [--n N] [--count C] [--seed S] [--emit DIR]");
        std::process::exit(2);
    };
    let repo = super::resolve_repo(args);
    let dir = std::env::temp_dir().join(format!("xtarget-inspect-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let icount = icount_available();
    let mut ctx = Ctx {
        almide: absolute(super::resolve_almide(&repo, args)),
        wasmtime: super::resolve_wasmtime(),
        memshim: if icount { build_memshim(&dir) } else { None },
        dir,
        icount,
        max_k: MAX_K,
        calibrate_scale: if crate::generator::needs_embedded(&format!("{name}(")) {
            10.0
        } else {
            1.0
        },
        targets: Targets::ALL,
        own_task_only: name == "process.spawn_detached",
    };
    let declared = declared::declared_targets(&repo, &name);
    let is_served = serve::SERVED.contains(&name.as_str());
    ctx.targets = declared;
    if !declared.is_all() && !is_served {
        ctx.max_k = crate::generator::inspect_max_k(&name, true).unwrap_or(MAX_K);
        return declared::inspect(&mut ctx, &name, args);
    }
    let engine = Engine::with_family(&repo, Family::Synthesis);
    if aborts::TESTED.contains(&name.as_str()) {
        return aborts::inspect(&mut ctx, &engine, &name, args);
    }
    if is_served {
        return serve::inspect(&mut ctx, &engine, &name, args);
    }
    if buf::BUFS.contains(&name.as_str()) {
        return buf::inspect(&mut ctx, &name, args);
    }
    if sink::SINKS.contains(&name.as_str()) {
        return sink::inspect(&mut ctx, &name, args);
    }
    let target = engine.inspect_target(&name).unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(2);
    });
    ctx.max_k = crate::generator::inspect_max_k(&name, target.is_effect()).unwrap_or(MAX_K);
    let heap = target.generic.then(|| engine.inspect_target_heap(&name));
    let order = super::flag_value(args, "--order");
    let default_n = match (order == Some("n2"), ctx.icount) {
        (true, true) => 500,
        (true, false) => 2000,
        (false, true) => 20_000,
        (false, false) => 200_000,
    };
    let n: u64 = super::flag_value(args, "--n")
        .and_then(|s| s.parse().ok())
        .unwrap_or(default_n);
    let order_rebind = super::flag_value(args, "--order-rebind");
    if let Some(out) = super::flag_value(args, "--emit") {
        let root = Path::new(out);
        let mut files = probe_files(&target, n);
        if let Some(Ok(h)) = &heap {
            files.extend(
                probe_files(h, n)
                    .into_iter()
                    .map(|(p, src)| (format!("heap/{p}"), src)),
            );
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

    let mut verdicts = Vec::new();
    verdicts.push(("parity", parity(&ctx, &name, args)));
    let per_inst = |f: &dyn Fn(&Target) -> String| -> String {
        match &heap {
            None if !target.pinned.is_empty() => {
                let v = f(&target);
                match v.split_once(": ") {
                    Some((verdict, body)) => format!("{verdict}: [vars={}] {body}", target.pinned),
                    None => v,
                }
            }
            None => f(&target),
            Some(Ok(h)) => both_labelled(&target.vars, &f(&target), &h.vars, &f(h)),
            Some(Err(e)) => {
                format!("FAIL: [vars=String] the heap instantiation does not build: {e}")
            }
        }
    };
    verdicts.push((
        "complexity",
        per_inst(&|t| complexity(&ctx, t, n, order, order_rebind)),
    ));
    verdicts.push(("alloc", per_inst(&|t| alloc(&ctx, t, n))));
    verdicts.push(("diamond", per_inst(&|t| diamond(&ctx, t, n))));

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
    crate::incomplete::print_report();
    let _ = std::fs::remove_dir_all(&ctx.dir);
    if !all_pass {
        std::process::exit(1);
    }
}

fn absolute(p: PathBuf) -> PathBuf {
    std::fs::canonicalize(&p).unwrap_or(p)
}

fn probe_files(t: &Target, n: u64) -> Vec<(String, String)> {
    let mut files = vec![("call.almd".to_string(), t.direct_program(n, 3, true))];
    files.extend(
        t.rebind_programs(n, 3)
            .into_iter()
            .map(|(shape, src)| (format!("{shape}.almd"), src)),
    );
    if t.diamond_runs_paths_alone() {
        for (path, project) in ["d", "l", "r"]
            .into_iter()
            .zip(t.diamond_path_projects(n.min(64)))
        {
            files.extend(
                project
                    .files
                    .into_iter()
                    .map(|(p, src)| (format!("diamond-{path}/{p}"), src)),
            );
        }
        return files;
    }
    files.extend(
        t.diamond_project(n.min(64))
            .files
            .into_iter()
            .map(|(p, src)| (format!("diamond/{p}"), src)),
    );
    files
}

fn both_instantiations(int: &str, heap: &str) -> String {
    both_labelled("Int", int, "String", heap)
}

fn both_labelled(a_vars: &str, a: &str, b_vars: &str, b: &str) -> String {
    let body = |v: &str| v.split_once(": ").map_or(v, |(_, r)| r).to_string();
    let ok = a.starts_with("PASS") && b.starts_with("PASS");
    format!(
        "{}: [vars={a_vars}] {} || [vars={b_vars}] {}",
        if ok { "PASS" } else { "FAIL" },
        body(a),
        body(b)
    )
}

fn toml_str(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

fn parity(ctx: &Ctx, name: &str, args: &[String]) -> String {
    let count = super::flag_value(args, "--count").unwrap_or("200");
    let seed = super::flag_value(args, "--seed")
        .map(String::from)
        .unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs().to_string())
                .unwrap_or_default()
        });
    let out = Command::new(std::env::current_exe().expect("self"))
        .args([
            "run",
            "--family",
            "synthesis",
            "--focus",
            name,
            "--count",
            count,
            "--seed",
            &seed,
            "--jobs",
            "4",
        ])
        .arg("--almide")
        .arg(&ctx.almide)
        .arg("--out")
        .arg(ctx.dir.join("findings"))
        .arg("--repo")
        .arg(super::resolve_repo(args))
        .output();
    let Ok(out) = out else {
        return "SKIP: could not start the campaign".into();
    };
    let err = String::from_utf8_lossy(&out.stderr);
    let findings = err
        .lines()
        .find_map(|l| {
            l.trim()
                .strip_prefix("unique findings")
                .map(|r| r.trim_start_matches([' ', '=']).trim().to_string())
        })
        .unwrap_or_else(|| "?".into());
    let focus = err
        .lines()
        .find(|l| l.contains("program(s) call it"))
        .and_then(|l| l.split_once('=').map(|(_, r)| r.trim().to_string()))
        .unwrap_or_else(|| "no program called it".into());
    let clean = focus
        .split(", ")
        .nth(1)
        .and_then(|c| c.split_whitespace().next()?.parse::<u64>().ok())
        .unwrap_or(0);
    let incomplete = err.lines().find_map(|l| {
        l.trim()
            .strip_prefix("INCOMPLETE")
            .map(|r| r.trim_start_matches([' ', '=']).trim().to_string())
    });
    let verdict = if findings.starts_with('0') && clean > 0 && incomplete.is_some() {
        "PASS"
    } else {
        "FAIL"
    };
    let incomplete = incomplete.unwrap_or_else(|| "not reported by the campaign".into());
    format!("{verdict}: seed {seed}, {count} programs; {focus}; unique findings {findings}; INCOMPLETE {incomplete}")
}

fn grows_per_step(ctx: &Ctx, t: &Target) -> Option<String> {
    let at = |k: u64| -> Option<i64> {
        let src = t
            .rebind_programs(16, k)
            .into_iter()
            .find(|(s, _)| *s == "loop")?
            .1;
        let art = build(ctx, &src, Leg::Native).ok()?;
        run_artifact(ctx, &art, Leg::Native)
            .ok()?
            .trim()
            .parse()
            .ok()
    };
    let (Some(a), Some(b)) = (at(0), at(4)) else {
        return None;
    };
    (b > 2 * a + 8)
        .then(|| format!("the value grows geometrically per step ({a} -> {b} after 4 steps)"))
}

fn expected_ratio(order: &str) -> Option<f64> {
    Some(match order {
        "1" => 1.0,
        "log" => 1.15,
        "n" => 2.0,
        "nlogn" => 2.3,
        "n2" => 4.0,
        _ => return None,
    })
}

fn complexity(
    ctx: &Ctx,
    t: &Target,
    n: u64,
    order: Option<&str>,
    order_rebind: Option<&str>,
) -> String {
    let mut parts = Vec::new();
    let mut ok = true;
    if t.size_param.is_none() && !t.reads_stdin() {
        return "PASS: no size parameter — constant-size arguments only (the plain call is the parity campaign's)".into();
    }
    let direct = |n: u64, k: u64, on: bool| t.direct_program(n, k, on);
    match judge(ctx, "call", order, n, &|n, k| {
        (direct(n, k, true), direct(n, k, false))
    }) {
        Ok(s) => parts.push(s),
        Err(s) => {
            ok = false;
            parts.push(s)
        }
    }
    if let Some(why) = t.rebind_param.and_then(|_| grows_per_step(ctx, t)) {
        parts.push(format!("rebind shapes not timed: {why}"));
        return format!("{}: {}", if ok { "PASS" } else { "FAIL" }, parts.join("; "));
    }
    for shape in ["loop", "tail", "fold"] {
        if t.rebind_param.is_none() {
            break;
        }
        let pick = |n: u64, k: u64| {
            let p = t
                .rebind_programs(n, k)
                .into_iter()
                .find(|(s, _)| *s == shape)
                .map(|(_, p)| p)
                .unwrap_or_default();
            let base = t
                .rebind_programs(n, 0)
                .into_iter()
                .find(|(s, _)| *s == shape)
                .map(|(_, p)| p)
                .unwrap_or_default();
            (p, base)
        };
        match judge(ctx, shape, order_rebind, n, &pick) {
            Ok(s) => parts.push(s),
            Err(s) => {
                ok = false;
                parts.push(s)
            }
        }
    }
    format!("{}: {}", if ok { "PASS" } else { "FAIL" }, parts.join("; "))
}

fn judge(
    ctx: &Ctx,
    label: &str,
    order: Option<&str>,
    n: u64,
    programs: &dyn Fn(u64, u64) -> (String, String),
) -> Result<String, String> {
    if ctx.icount {
        return judge_counted(ctx, label, order, n, programs);
    }
    judge_timed(ctx, label, order, n, programs)
        .map_err(|e| format!("{e} [meter=wall-time, no PMU: not stampable]"))
        .and_then(|ok| Err(format!("{ok} [meter=wall-time, no PMU: not stampable]")))
}

fn judge_timed(
    ctx: &Ctx,
    label: &str,
    order: Option<&str>,
    n: u64,
    programs: &dyn Fn(u64, u64) -> (String, String),
) -> Result<String, String> {
    let mut k = 1u64;
    loop {
        let (p, b) = programs(n, k);
        let mut most = Duration::ZERO;
        for &leg in legs(ctx) {
            most = most.max(delta(ctx, &p, &b, leg).map_err(|e| format!("{label} {e}"))?);
        }
        if most >= CALIBRATE_TARGET || k >= ctx.max_k {
            break;
        }
        k = (k * 4).min(ctx.max_k);
    }
    let mut line = format!("{label} k={k}");
    let mut worst: f64 = 0.0;
    for &leg in legs(ctx) {
        let mut ds = Vec::new();
        for m in [n, 2 * n, 4 * n] {
            let (p, b) = programs(m, k);
            ds.push(delta(ctx, &p, &b, leg).map_err(|e| format!("{label} {e}"))?);
        }
        let r1 = ratio(ds[0], ds[1]);
        let r2 = ratio(ds[1], ds[2]);
        let tag = leg_tag(leg);
        line.push_str(&format!(
            " {tag} {:.3}/{:.3}/{:.3}s x{r1:.2} x{r2:.2}",
            ds[0].as_secs_f64(),
            ds[1].as_secs_f64(),
            ds[2].as_secs_f64()
        ));
        if ds[1] >= NOISE_FLOOR {
            worst = worst.max(r2);
        }
        if ds[0] >= NOISE_FLOOR {
            worst = worst.max(r1);
        }
    }
    if worst == 0.0 {
        let bound = NOISE_FLOOR.as_secs_f64() / k as f64 * 1e9;
        line.push_str(&format!(
            " (under the {}ms floor at every size: <= {bound:.1} ns/call)",
            NOISE_FLOOR.as_millis()
        ));
        return match order {
            Some("1" | "log") => Ok(format!("{line} (order {} ok)", order.unwrap_or("?"))),
            Some(o) => Err(format!(
                "{line} (declared order {o} is not visible at this n — raise --n)"
            )),
            None => Err(format!("{line} (order undeclared)")),
        };
    }
    match order.and_then(expected_ratio) {
        None => Err(format!(
            "{line} (order undeclared: measured worst x{worst:.2})"
        )),
        Some(e) if worst <= e * 1.35 + 0.15 => {
            Ok(format!("{line} (order {} ok)", order.unwrap_or("?")))
        }
        Some(_) => Err(format!(
            "{line} (order {} exceeded: worst x{worst:.2})",
            order.unwrap_or("?")
        )),
    }
}

fn ratio(a: Duration, b: Duration) -> f64 {
    b.as_secs_f64() / a.as_secs_f64().max(1e-4)
}

fn delta(ctx: &Ctx, prog: &str, base: &str, leg: Leg) -> Result<Duration, String> {
    let tp = best_time(ctx, prog, leg)?;
    let tb = best_time(ctx, base, leg)?;
    Ok(tp.saturating_sub(tb))
}

fn best_time(ctx: &Ctx, src: &str, leg: Leg) -> Result<Duration, String> {
    let art = build(ctx, src, leg)?;
    let mut best = Duration::MAX;
    let mut first: Option<String> = None;
    for _ in 0..3 {
        let start = Instant::now();
        let out = run_artifact(ctx, &art, leg)?;
        best = best.min(start.elapsed());
        if first.get_or_insert_with(|| out.clone()) != &out {
            return Err("nondeterministic output".into());
        }
    }
    if matches!(leg, Leg::Wasm) {
        let native = run_artifact(ctx, &build(ctx, src, Leg::Native)?, Leg::Native)?;
        if first.as_deref() != Some(native.as_str()) {
            return Err(format!("native and wasm differ: {native:?} vs {first:?}"));
        }
    }
    Ok(best)
}

fn build(ctx: &Ctx, src: &str, leg: Leg) -> Result<PathBuf, String> {
    build_as(ctx, src, leg, false)
}

fn build_as(ctx: &Ctx, src: &str, leg: Leg, canonical: bool) -> Result<PathBuf, String> {
    let file = ctx.dir.join(format!("p{:016x}.almd", hash(src)));
    std::fs::write(&file, src).map_err(|e| e.to_string())?;
    let canonical = canonical && matches!(leg, Leg::Wasm);
    if crate::generator::aborts_gen::is_test_probe(src) {
        return aborts::test_art(ctx, &file, src, matches!(leg, Leg::Wasm));
    }
    if matches!(leg, Leg::Wasm)
        && (crate::generator::needs_embedded(src)
            || serve_plan(src).is_some()
            || ctx.targets.wasm == Wasm::Embedded)
    {
        let art = file.with_extension(if canonical {
            "canonical.embedded.almd"
        } else {
            "embedded.almd"
        });
        std::fs::write(&art, src).map_err(|e| e.to_string())?;
        return Ok(art);
    }
    let art = file.with_extension(match leg {
        Leg::Wasm if canonical => "canonical.wasm",
        Leg::Wasm => "wasm",
        _ => "bin",
    });
    if art.is_file() {
        return Ok(art);
    }
    let mut c = Command::new(&ctx.almide);
    c.arg("build").arg(&file).arg("-o").arg(&art);
    if matches!(leg, Leg::Wasm) {
        c.args(["--target", "wasm", crate::incomplete::FLAG]);
    }
    if canonical {
        c.env("ALMIDE_WASM_CANONICAL_ALLOC", "1");
    }
    let mut out = c.output().map_err(|e| e.to_string())?;
    crate::incomplete::take(&mut out.stderr);
    if !out.status.success() {
        return Err(format!("build failed: {}", first_error(&out.stderr)));
    }
    Ok(art)
}

const RUN_CAP: Duration = Duration::from_secs(60);

fn source_of(art: &Path) -> String {
    let stem = art
        .file_name()
        .map(|f| {
            f.to_string_lossy()
                .split('.')
                .next()
                .unwrap_or("")
                .to_string()
        })
        .unwrap_or_default();
    std::fs::read_to_string(art.with_file_name(format!("{stem}.almd"))).unwrap_or_default()
}

fn serve_plan(src: &str) -> Option<crate::oracle::serve::Plan> {
    crate::oracle::serve::plan_of(src)
}

fn is_embedded(art: &Path) -> bool {
    art.to_string_lossy().ends_with(".embedded.almd")
}

fn embedded_cmd(ctx: &Ctx, art: &Path) -> Command {
    let mut c = Command::new(&ctx.almide);
    c.arg("run").arg(art).args(["--target", "wasm", crate::incomplete::FLAG, "--"]);
    if art.to_string_lossy().ends_with(".canonical.embedded.almd") {
        c.env("ALMIDE_WASM_CANONICAL_ALLOC", "1");
    }
    c
}

fn run_artifact(ctx: &Ctx, art: &Path, leg: Leg) -> Result<String, String> {
    let src = source_of(art);
    let world = World::for_program(&ctx.dir, &src)?;
    if let Some(wasm) = aborts::test_art_leg(art) {
        return aborts::run_test_art(ctx, art, wasm, &world);
    }
    let make = || {
        let mut cmd = match leg {
            _ if is_embedded(art) => embedded_cmd(ctx, art),
            Leg::Native => Command::new(art),
            Leg::Wasm => {
                let mut c = Command::new(&ctx.wasmtime);
                c.arg("run").args(world.wasmtime_args(art)).arg(art);
                c
            }
        };
        cmd.args(sandbox::ARGS);
        world.enter(&mut cmd);
        cmd
    };
    if let Some(plan) = serve_plan(&src) {
        let s = crate::oracle::serve::drive_socket(&mut make(), &plan, false)?;
        if !s.output.status.success() {
            return Err(format!("after SIGTERM: {}", run_failure(&s.output)));
        }
        return Ok(s.transcript);
    }
    let mut cmd = make();
    let child = cmd
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let (out, _) = wait_capped(child, RUN_CAP)?;
    if !out.status.success() {
        return Err(run_failure(&out));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn wait_capped(
    mut child: std::process::Child,
    cap: Duration,
) -> Result<(std::process::Output, Duration), String> {
    use std::io::Read;
    let drain = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(mut p) = pipe {
                let _ = p.read_to_end(&mut buf);
            }
            buf
        })
    };
    let out_t = drain(
        child
            .stdout
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let err_t = {
        let pipe = child.stderr.take();
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(mut p) = pipe {
                let mut chunk = [0u8; 65536];
                while let Ok(got) = p.read(&mut chunk) {
                    if got == 0 {
                        break;
                    }
                    if buf.len() < (1 << 20) {
                        buf.extend_from_slice(&chunk[..got]);
                    }
                }
            }
            buf
        })
    };
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            break status;
        }
        if start.elapsed() > cap {
            let _ = child.kill();
            let _ = child.wait();
            let _ = (out_t.join(), err_t.join());
            return Err(format!("timed out ({}s cap)", cap.as_secs()));
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let wall = start.elapsed();
    let stdout = out_t
        .join()
        .map_err(|_| "stdout reader panicked".to_string())?;
    let mut stderr = err_t
        .join()
        .map_err(|_| "stderr reader panicked".to_string())?;
    crate::incomplete::take(&mut stderr);
    Ok((
        std::process::Output {
            status,
            stdout,
            stderr,
        },
        wall,
    ))
}

fn run_failure(out: &std::process::Output) -> String {
    format!(
        "exit {:?}: {}",
        out.status.code(),
        failure_reason(&out.stderr)
    )
}

fn failure_reason(stderr: &[u8]) -> String {
    let text = String::from_utf8_lossy(stderr);
    let reason = |rest: &str| {
        rest.split("__ALMD_")
            .next()
            .unwrap_or("")
            .trim_start_matches(':')
            .trim()
            .to_string()
    };
    let marked = |marker: &str| {
        text.lines().find_map(|l| {
            l.split_once(marker)
                .map(|(_, rest)| reason(rest).chars().take(160).collect::<String>())
        })
    };
    if let Some(why) = marked(ERR_PATH) {
        format!("took the error path (the probed call returned err: {why})")
    } else if let Some(what) = marked(OFF_DOMAIN) {
        format!("refused its in-domain input (the probed call returned {what})")
    } else {
        first_error(stderr)
    }
}

fn first_error(stderr: &[u8]) -> String {
    let text = String::from_utf8_lossy(stderr);
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let first = lines.clone().next().unwrap_or("");
    lines
        .find(|l| l.contains("error"))
        .unwrap_or(first)
        .chars()
        .take(200)
        .collect()
}

fn hash(s: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

fn alloc(ctx: &Ctx, t: &Target, n: u64) -> String {
    let mut progs = vec![("call", t.direct_program(n, 3, true))];
    if t.rebind_param.is_some() && grows_per_step(ctx, t).is_none() {
        progs.extend(t.rebind_programs(n, 50));
    }
    let mut parts = Vec::new();
    let mut ok = true;
    for (label, src) in progs {
        let file = ctx.dir.join(format!("a{:016x}.almd", hash(&src)));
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
        let out = cmd.output();
        let Ok(mut out) = out else {
            return "SKIP: could not run almide".into();
        };
        crate::incomplete::take(&mut out.stderr);
        let (pass, part) = alloc_part_exiting(label, &out, t.expected_exit());
        ok &= pass;
        parts.push(part);
    }
    format!("{}: {}", if ok { "PASS" } else { "FAIL" }, parts.join(", "))
}

#[cfg(test)]
fn alloc_part(label: &str, out: &std::process::Output) -> (bool, String) {
    alloc_part_exiting(label, out, 0)
}

fn alloc_part_exiting(label: &str, out: &std::process::Output, expected: i32) -> (bool, String) {
    if out.status.code() != Some(expected) {
        return (
            false,
            format!(
                "{label} exit {:?} ({})",
                out.status.code(),
                failure_reason(&out.stderr)
            ),
        );
    }
    let err = String::from_utf8_lossy(&out.stderr);
    let live = err.lines().find_map(|l| {
        l.split_whitespace()
            .find_map(|w| w.strip_prefix("live="))
            .map(String::from)
    });
    match live.as_deref() {
        Some("0") => (true, format!("{label} live=0")),
        Some(v) => (false, format!("{label} live={v}")),
        None => (
            false,
            format!("{label} no count ({})", first_error(&out.stderr)),
        ),
    }
}

fn diamond(ctx: &Ctx, t: &Target, n: u64) -> String {
    if !t.ret_is_observable() {
        return "SKIP: the return type is not printable".into();
    }
    let projects = if t.diamond_runs_paths_alone() {
        t.diamond_path_projects(n.min(64))
    } else {
        vec![t.diamond_project(n.min(64))]
    };
    let root = ctx.dir.join("diamond");
    let mut legs = [Vec::new(), Vec::new()];
    for project in projects {
        let entry = match project.write_granted(&root, &ctx.almide) {
            Ok(entry) => entry,
            Err(e) => return format!("SKIP: {e}"),
        };
        for (i, wasm) in [false, true].into_iter().enumerate() {
            let Ok(out) = run_diamond(ctx, &root, &entry, wasm) else {
                return "SKIP: could not run almide".into();
            };
            legs[i].push(out);
        }
    }
    let expected = t.expected_exit();
    let [nat, was] = legs.map(|outs| joined(outs, expected));
    diamond_verdict_exiting(&nat, &was, expected)
}

fn run_diamond(
    ctx: &Ctx,
    root: &Path,
    entry: &Path,
    wasm: bool,
) -> std::io::Result<std::process::Output> {
    let world = World::for_program_named(
        &ctx.dir,
        &std::fs::read_to_string(entry).unwrap_or_default(),
        "diamond-world",
    )
    .map_err(std::io::Error::other)?;
    let mut c = Command::new(&ctx.almide);
    c.arg("run").arg(entry);
    if wasm {
        c.args(["--target", "wasm", crate::incomplete::FLAG]);
    }
    c.arg("--").args(sandbox::ARGS);
    world.enter(&mut c);
    let mut out = c.current_dir(root.join("app")).output()?;
    crate::incomplete::take(&mut out.stderr);
    Ok(out)
}

fn joined(outs: Vec<std::process::Output>, expected: i32) -> std::process::Output {
    let mut all = outs
        .iter()
        .find(|o| o.status.code() != Some(expected))
        .unwrap_or(&outs[0])
        .clone();
    all.stdout = outs.iter().flat_map(|o| o.stdout.clone()).collect();
    all
}

#[cfg(test)]
fn diamond_verdict(nat: &std::process::Output, was: &std::process::Output) -> String {
    diamond_verdict_exiting(nat, was, 0)
}

fn diamond_verdict_exiting(
    nat: &std::process::Output,
    was: &std::process::Output,
    expected: i32,
) -> String {
    if nat.status.code() != Some(expected) || was.status.code() != Some(expected) {
        return format!(
            "FAIL: native exit {:?} ({}), wasm exit {:?} ({})",
            nat.status.code(),
            failure_reason(&nat.stderr),
            was.status.code(),
            failure_reason(&was.stderr)
        );
    }
    let (a, b) = (
        String::from_utf8_lossy(&nat.stdout).into_owned(),
        String::from_utf8_lossy(&was.stdout).into_owned(),
    );
    let lines: Vec<&str> = a
        .lines()
        .map(|l| l.split_once(" = ").map(|(_, v)| v).unwrap_or(l))
        .collect();
    let thirds = lines.len() / 3;
    let same_three = thirds > 0
        && lines.len() % 3 == 0
        && lines[..thirds] == lines[thirds..2 * thirds]
        && lines[..thirds] == lines[2 * thirds..];
    match (same_three, a == b) {
        (true, true) if expected != 0 => format!("PASS: direct = via left = via right on both legs ({thirds} line(s) each, each path exit {expected})"),
        (true, true) => format!("PASS: direct = via left = via right on both legs ({} line(s) each)", thirds),
        (false, _) => format!("FAIL: the three calls differ on native: {a:?}"),
        (true, false) => format!("FAIL: native {a:?} vs wasm {b:?}"),
    }
}

const CLASSES: &[(&str, fn(f64) -> f64)] = &[
    ("1", |_| 1.0),
    ("log", |n| n.ln()),
    ("n", |n| n),
    ("nlogn", |n| n * n.ln()),
    ("n2", |n| n * n),
    ("n3", |n| n * n * n),
];

const FIT_TOLERANCE: f64 = 0.03;

fn judge_counted(
    ctx: &Ctx,
    label: &str,
    order: Option<&str>,
    n: u64,
    programs: &dyn Fn(u64, u64) -> (String, String),
) -> Result<String, String> {
    let marginal = |m: u64, k: u64| (programs(m, 2 * k).0, programs(m, k).0);
    let calibrate = |leg: Leg| -> Result<u64, String> {
        calibrate_k(n, ctx.max_k, ctx.calibrate_scale, &mut |m, k| {
            let (p, b) = marginal(m, k);
            counted_delta(ctx, &p, &b, leg)
                .map_err(|e| format!("{label} {} calibrating k={k} at n={m}: {e}", leg_tag(leg)))
        })
    };
    let mut ks = Vec::new();
    for &leg in legs(ctx) {
        ks.push((leg, calibrate(leg)?));
    }
    let env_u = |k: &str, d: u64| {
        std::env::var(k)
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .filter(|v| *v >= 1)
            .unwrap_or(d)
    };
    let steps = env_u("XF_SIZE_STEPS", 5).max(5);
    let reps = env_u("XF_REPS", 1);
    let sizes: Vec<u64> = (0..steps).map(|i| n << i).collect();
    let k_both = ks.iter().map(|(_, k)| *k).min().unwrap_or(1);
    for &m in sizes.iter().filter(|_| legs(ctx).len() == 2) {
        legs_agree(ctx, &programs(m, k_both).0)
            .map_err(|e| format!("{label} k={k_both} n={m}: {e}"))?;
    }
    let mut line = format!(
        "{label} meter=instructions:u+bytes-moved{} n={n}..{}",
        if legs(ctx).iter().any(|l| matches!(l, Leg::Wasm)) { " alloc=canonical(wasm)" } else { "" },
        n << (steps - 1)
    );
    if steps != 5 || reps != 1 {
        line.push_str(&format!(" sizes={steps} median-of={reps}"));
    }
    let mut worst = 0usize;
    let mut unexplained = false;
    for (leg, k) in ks {
        let mut ys = Vec::new();
        let mut bs = Vec::new();
        let mut ts = Vec::new();
        for &m in &sizes {
            let (p, b) = marginal(m, k);
            let mut runs = Vec::new();
            for _ in 0..reps {
                runs.push(
                    counted_delta(ctx, &p, &b, leg)
                        .map_err(|e| format!("{label} {} k={k} n={m}: {e}", leg_tag(leg)))?,
                );
            }
            let median = |f: &dyn Fn(&Delta) -> f64| {
                let mut v: Vec<f64> = runs.iter().map(f).collect();
                v.sort_by(|a, b| a.total_cmp(b));
                v[v.len() / 2]
            };
            ys.push(median(&|d| d.instructions));
            bs.push(median(&|d| d.moved));
            let mut walls: Vec<_> = runs.iter().map(|d| d.wall).collect();
            walls.sort();
            ts.push(walls[walls.len() / 2]);
        }
        if std::env::var("XF_SUBTRACT_FIXED").as_deref() == Ok("1") {
            let (p, b) = marginal(0, k);
            let mut runs = Vec::new();
            for _ in 0..reps {
                runs.push(
                    counted_delta(ctx, &p, &b, leg)
                        .map_err(|e| format!("{label} {} k={k} n=0 (fixed cost): {e}", leg_tag(leg)))?,
                );
            }
            let median = |f: &dyn Fn(&Delta) -> f64| {
                let mut v: Vec<f64> = runs.iter().map(f).collect();
                v.sort_by(|a, b| a.total_cmp(b));
                v[v.len() / 2]
            };
            let (y0, b0) = (median(&|d| d.instructions), median(&|d| d.moved));
            line.push_str(&format!(
                " {} fixed(n=0) {:.3e} instr {:.3e}B subtracted;",
                leg_tag(leg),
                y0,
                b0
            ));
            ys.iter_mut().for_each(|y| *y -= y0);
            bs.iter_mut().for_each(|y| *y -= b0);
        }
        let (class, rms) = fit_series(&sizes, &ys, k);
        let (bclass, brms) = fit_series(&sizes, &bs, k);
        worst = worst.max(class).max(bclass);
        unexplained |= rms > FIT_TOLERANCE || brms > FIT_TOLERANCE;
        let tag = leg_tag(leg);
        let sci = |v: &[f64]| {
            v.iter()
                .map(|y| format!("{:.3e}", y))
                .collect::<Vec<_>>()
                .join("/")
        };
        let times: Vec<String> = ts
            .iter()
            .map(|t| format!("{:.3}", t.as_secs_f64()))
            .collect();
        line.push_str(&format!(
            " {tag} k={k}..{} {} fit {} (rms {:.1}%) moved {}B fit {} (rms {:.1}%) wall {}s",
            2 * k,
            sci(&ys),
            CLASSES[class].0,
            rms * 100.0,
            sci(&bs),
            CLASSES[bclass].0,
            brms * 100.0,
            times.join("/")
        ));
    }
    if unexplained {
        return Err(format!(
            "{line} (unexplained: a series fits no class within {:.0}%)",
            FIT_TOLERANCE * 100.0
        ));
    }
    if ctx.memshim.is_none() {
        return Err(format!(
            "{line} [meter=instructions only, no bytes-moved meter: not stampable]"
        ));
    }
    let measured = CLASSES[worst].0;
    match order.and_then(|o| CLASSES.iter().position(|(c, _)| *c == o)) {
        None => Err(format!("{line} (order undeclared: measured {measured})")),
        Some(declared) if worst <= declared => {
            Ok(format!("{line} (order {} ok)", CLASSES[declared].0))
        }
        Some(declared) => Err(format!(
            "{line} (order {} exceeded: measured {measured})",
            CLASSES[declared].0
        )),
    }
}

fn legs(ctx: &Ctx) -> &'static [Leg] {
    match (ctx.targets.on_leg("native"), ctx.targets.wasm != Wasm::None) {
        (true, true) => &[Leg::Native, Leg::Wasm],
        (true, false) => &[Leg::Native],
        (false, _) => &[Leg::Wasm],
    }
}

fn leg_tag(leg: Leg) -> &'static str {
    if matches!(leg, Leg::Native) {
        "native"
    } else {
        "wasm"
    }
}

fn counted_calibrated(d: &Delta, scale: f64) -> bool {
    const CALIBRATE_INSTRUCTIONS: f64 = 2.0e7;
    const CALIBRATE_BYTES: f64 = 2.0e8;
    const CALIBRATE_WALL: Duration = Duration::from_secs(2);
    d.instructions >= CALIBRATE_INSTRUCTIONS * scale
        || d.moved >= CALIBRATE_BYTES * scale
        || d.wall >= CALIBRATE_WALL
}

const SIZE_SPAN: u64 = 16;

const CALIBRATE_TOP_WALL: Duration = Duration::from_secs(RUN_CAP.as_secs() / 2);

fn calibrate_k(
    n: u64,
    max_k: u64,
    scale: f64,
    measure: &mut dyn FnMut(u64, u64) -> Result<Delta, String>,
) -> Result<u64, String> {
    let mut k = 1u64;
    loop {
        let d = measure(n, k)?;
        if counted_calibrated(&d, scale) || k >= max_k {
            return Ok(k);
        }
        let next = (k * 4).min(max_k);
        let grow = next / k;
        if projected_top_wall(&d, grow, SIZE_SPAN) > CALIBRATE_TOP_WALL {
            let top = measure(n * SIZE_SPAN, k)?;
            if projected_top_wall(&top, grow, 1) > CALIBRATE_TOP_WALL {
                return Ok(k);
            }
        }
        k = next;
    }
}

fn projected_top_wall(d: &Delta, grow: u64, span: u64) -> Duration {
    let fixed = d.base_wall.saturating_sub(d.wall);
    let factor = u32::try_from(2 * grow * span).unwrap_or(u32::MAX);
    fixed.saturating_add(d.wall.saturating_mul(factor))
}

fn fit_series(sizes: &[u64], ys: &[f64], k: u64) -> (usize, f64) {
    let floor = sizes[0] as f64 / COUNT_FLOOR_DIVISOR * k as f64;
    if ys.iter().all(|&y| y < floor) {
        return (0, 0.0);
    }
    fit_class(sizes, ys)
}

const COUNT_FLOOR_DIVISOR: f64 = 16.0;

fn fit_class(sizes: &[u64], ys: &[f64]) -> (usize, f64) {
    let top = ys.iter().cloned().fold(0.0f64, f64::max);
    if top < 5.0e3 {
        return (0, 0.0);
    }
    let floor = top * 0.01;
    let mut best = (0usize, f64::MAX);
    for (i, (name, f)) in CLASSES.iter().enumerate() {
        let xs: Vec<f64> = sizes.iter().map(|&m| f(m as f64)).collect();
        let rms = if *name == "nlogn" {
            fit_nlogn(sizes, ys, floor)
        } else {
            fit_rms(&xs, ys, floor)
        };
        if rms <= FIT_TOLERANCE {
            return (i, rms);
        }
        if rms < best.1 {
            best = (i, rms);
        }
    }
    best
}

fn fit_nlogn(sizes: &[u64], ys: &[f64], floor: f64) -> f64 {
    let ns: Vec<f64> = sizes.iter().map(|&m| m as f64).collect();
    let (n0, n1) = (ns[0], ns[ns.len() - 1]);
    let cols = |n: f64| [1.0, n / n0, (n * n.ln()) / (n0 * n0.ln())];
    let Some([a, b, c]) = least_squares_3(&ns, ys, cols) else {
        return f64::MAX;
    };
    let curve = |n: f64| {
        let x = cols(n);
        b * x[1] + c * x[2]
    };
    let span = (n1 / n0).ln();
    let cap = ((n1 * n1.ln()) / (n0 * n0.ln())).ln() / span + NLOGN_SLOPE_MARGIN;
    if curve(n0) <= 0.0 || curve(n1) <= 0.0 || (curve(n1) / curve(n0)).ln() / span > cap {
        return f64::MAX;
    }
    let sq: f64 = ns
        .iter()
        .zip(ys)
        .map(|(&n, y)| ((y - (a + curve(n))) / y.abs().max(floor)).powi(2))
        .sum();
    (sq / ns.len() as f64).sqrt()
}

const NLOGN_SLOPE_MARGIN: f64 = 0.03;

fn least_squares_3(ns: &[f64], ys: &[f64], cols: impl Fn(f64) -> [f64; 3]) -> Option<[f64; 3]> {
    let mut m = [[0.0f64; 4]; 3];
    for (&n, &y) in ns.iter().zip(ys) {
        let x = cols(n);
        for i in 0..3 {
            for j in 0..3 {
                m[i][j] += x[i] * x[j];
            }
            m[i][3] += x[i] * y;
        }
    }
    for i in 0..3 {
        let p = (i..3).max_by(|&r, &q| m[r][i].abs().total_cmp(&m[q][i].abs()))?;
        m.swap(i, p);
        if m[i][i].abs() < f64::MIN_POSITIVE {
            return None;
        }
        for r in 0..3 {
            if r != i {
                let f = m[r][i] / m[i][i];
                for j in i..4 {
                    m[r][j] -= f * m[i][j];
                }
            }
        }
    }
    Some([m[0][3] / m[0][0], m[1][3] / m[1][1], m[2][3] / m[2][2]])
}

fn fit_rms(xs: &[f64], ys: &[f64], floor: f64) -> f64 {
    let n = xs.len() as f64;
    let (mx, my) = (xs.iter().sum::<f64>() / n, ys.iter().sum::<f64>() / n);
    let sxx: f64 = xs.iter().map(|x| (x - mx) * (x - mx)).sum();
    let sxy: f64 = xs.iter().zip(ys).map(|(x, y)| (x - mx) * (y - my)).sum();
    let c = if sxx > 0.0 { sxy / sxx } else { 0.0 };
    let a = my - c * mx;
    let sq: f64 = xs
        .iter()
        .zip(ys)
        .map(|(x, y)| ((y - (a + c * x)) / y.abs().max(floor)).powi(2))
        .sum();
    (sq / n).sqrt()
}

struct Delta {
    instructions: f64,
    moved: f64,
    wall: Duration,
    base_wall: Duration,
}

fn counted_delta(ctx: &Ctx, prog: &str, base: &str, leg: Leg) -> Result<Delta, String> {
    let p = counted(ctx, prog, leg)?;
    let b = counted(ctx, base, leg)?;
    Ok(Delta {
        instructions: (p.instructions as f64 - b.instructions as f64).max(0.0),
        moved: (p.moved as f64 - b.moved as f64).max(0.0),
        wall: p.wall.saturating_sub(b.wall),
        base_wall: b.wall,
    })
}

struct Counts {
    instructions: u64,
    moved: u64,
    wall: Duration,
}

fn counted(ctx: &Ctx, src: &str, leg: Leg) -> Result<Counts, String> {
    let art = build_as(ctx, src, leg, true)?;
    let mut best = Counts {
        instructions: u64::MAX,
        moved: u64::MAX,
        wall: Duration::MAX,
    };
    let mut first: Option<String> = None;
    for _ in 0..2 {
        let (out, c) = run_counted(ctx, &art, leg)?;
        best = Counts {
            instructions: best.instructions.min(c.instructions),
            moved: best.moved.min(c.moved),
            wall: best.wall.min(c.wall),
        };
        if first.get_or_insert_with(|| out.clone()) != &out {
            return Err("nondeterministic output".into());
        }
    }
    Ok(best)
}

fn legs_agree(ctx: &Ctx, src: &str) -> Result<(), String> {
    let native = run_artifact(ctx, &build(ctx, src, Leg::Native)?, Leg::Native)?;
    let wasm = run_artifact(ctx, &build_as(ctx, src, Leg::Wasm, true)?, Leg::Wasm)?;
    if native != wasm {
        return Err(format!("native and wasm differ: {native:?} vs {wasm:?}"));
    }
    Ok(())
}

const MEMSHIM_C: &str = include_str!("memshim.c");

fn build_memshim(dir: &Path) -> Option<PathBuf> {
    let src = dir.join("memshim.c");
    let so = dir.join("memshim.so");
    std::fs::write(&src, MEMSHIM_C).ok()?;
    let ok = Command::new("cc")
        .args([
            "-O2",
            "-fno-tree-loop-distribute-patterns",
            "-fno-builtin",
            "-shared",
            "-fPIC",
            "-o",
        ])
        .arg(&so)
        .arg(&src)
        .arg("-ldl")
        .output()
        .is_ok_and(|o| o.status.success());
    ok.then_some(so)
}

fn run_counted(ctx: &Ctx, art: &Path, leg: Leg) -> Result<(String, Counts), String> {
    let stat = ctx.dir.join(format!("stat-{}.csv", std::process::id()));
    let moved_file = ctx.dir.join(format!("moved-{}.txt", std::process::id()));
    let _ = std::fs::remove_file(&moved_file);
    let world = World::for_program(&ctx.dir, &source_of(art))?;
    let mut cmd = Command::new("perf");
    cmd.arg("stat");
    if ctx.own_task_only {
        cmd.arg("--no-inherit");
    }
    cmd.args(["-x", ",", "-e", "instructions:u", "-o"])
        .arg(&stat)
        .arg("--");
    if let Some(shim) = &ctx.memshim {
        cmd.arg("env")
            .arg(format!("LD_PRELOAD={}", shim.display()))
            .arg(format!("MEMSHIM_OUT={}", moved_file.display()));
    }
    let test_leg = aborts::test_art_leg(art);
    match leg {
        _ if test_leg.is_some() => {
            let e = aborts::test_art_cmd(ctx, art, test_leg == Some(true), &world.dir);
            cmd.arg(e.get_program()).args(e.get_args());
            for (k, v) in e.get_envs() {
                if let Some(v) = v {
                    cmd.env(k, v);
                }
            }
            &mut cmd
        }
        _ if is_embedded(art) => {
            let e = embedded_cmd(ctx, art);
            cmd.arg(e.get_program()).args(e.get_args());
            for (k, v) in e.get_envs() {
                if let Some(v) = v {
                    cmd.env(k, v);
                }
            }
            &mut cmd
        }
        Leg::Native => cmd.arg(art),
        Leg::Wasm => cmd
            .arg(&ctx.wasmtime)
            .args(["run", "-C", "cache=n", "-C", "parallel-compilation=n"])
            .args(world.wasmtime_args(art))
            .arg(art),
    };
    if test_leg.is_none() {
        cmd.args(sandbox::ARGS);
    }
    world.enter(&mut cmd);
    let (out, wall) = match serve_plan(&source_of(art)) {
        Some(plan) => {
            let s = crate::oracle::serve::drive_socket(&mut cmd, &plan, true)?;
            (
                std::process::Output {
                    stdout: s.transcript.into_bytes(),
                    ..s.output
                },
                s.wall,
            )
        }
        None => {
            let child = cmd
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .map_err(|e| e.to_string())?;
            wait_capped(child, RUN_CAP)?
        }
    };
    if !out.status.success() {
        return Err(run_failure(&out));
    }
    let out = match test_leg {
        Some(_) => std::process::Output {
            stdout: aborts::output_transcript(&out).into_bytes(),
            ..out
        },
        None => out,
    };
    let instructions = parse_instructions(&std::fs::read_to_string(&stat).unwrap_or_default())
        .ok_or_else(|| "perf reported no instructions:u count".to_string())?;
    let moved = match &ctx.memshim {
        None => 0,
        Some(_) => std::fs::read_to_string(&moved_file)
            .ok()
            .and_then(|t| t.trim().parse().ok())
            .ok_or_else(|| {
                "the bytes-moved shim wrote no count (is the binary dynamically linked?)"
                    .to_string()
            })?,
    };
    Ok((
        String::from_utf8_lossy(&out.stdout).into_owned(),
        Counts {
            instructions,
            moved,
            wall,
        },
    ))
}

fn parse_instructions(csv: &str) -> Option<u64> {
    csv.lines()
        .find(|l| l.contains("instructions"))
        .and_then(|l| l.split(',').next())
        .and_then(|c| c.trim().parse().ok())
}

fn icount_available() -> bool {
    let dir = std::env::temp_dir().join(format!("xtarget-icount-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let stat = dir.join("probe.csv");
    let ok = Command::new("perf")
        .args(["stat", "-x", ",", "-e", "instructions:u", "-o"])
        .arg(&stat)
        .args(["--", "true"])
        .output()
        .is_ok_and(|o| o.status.success())
        && parse_instructions(&std::fs::read_to_string(&stat).unwrap_or_default())
            .is_some_and(|c| c > 0);
    let _ = std::fs::remove_dir_all(&dir);
    ok
}

#[cfg(test)]
mod run_tests {
    use super::*;

    #[test]
    fn a_run_that_writes_more_than_a_pipe_holds_finishes() {
        let child = Command::new("sh")
            .args([
                "-c",
                "head -c 300000 /dev/zero; head -c 200000 /dev/zero >&2",
            ])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("sh");
        let (out, _) = wait_capped(child, Duration::from_secs(20)).expect("finishes under the cap");
        assert!(out.status.success());
        assert_eq!(out.stdout.len(), 300_000);
        assert_eq!(out.stderr.len(), 200_000);
    }

    #[test]
    fn a_run_past_the_cap_is_a_timeout() {
        let child = Command::new("sh")
            .args(["-c", "sleep 5"])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("sh");
        let e = wait_capped(child, Duration::from_millis(200)).expect_err("killed at the cap");
        assert!(e.contains("timed out"), "{e}");
    }

    #[test]
    fn calibration_stops_on_bytes_moved_as_well_as_instructions() {
        let counted_calibrated_t = |d: &Delta| counted_calibrated(d, 1.0);
        let d = |instructions: f64, moved: f64| Delta {
            instructions,
            moved,
            wall: Duration::ZERO,
            base_wall: Duration::ZERO,
        };
        assert!(!counted_calibrated_t(&d(1e3, 1e3)));
        assert!(counted_calibrated_t(&d(3e7, 0.0)));
        assert!(counted_calibrated_t(&d(1e3, 3e8)));
        assert!(counted_calibrated_t(&Delta {
            instructions: 1e3,
            moved: 0.0,
            wall: Duration::from_secs(3),
            base_wall: Duration::ZERO
        }));
    }

    fn synthetic(
        instr: fn(u64) -> f64,
        secs: fn(u64) -> f64,
        fixed: f64,
    ) -> impl FnMut(u64, u64) -> Result<Delta, String> {
        move |m, k| {
            let marginal = secs(m) * k as f64;
            Ok(Delta {
                instructions: instr(m) * k as f64,
                moved: 2.0,
                wall: Duration::from_secs_f64(marginal),
                base_wall: Duration::from_secs_f64(fixed + marginal),
            })
        }
    }

    fn top_run(k: u64, n: u64, secs: fn(u64) -> f64, fixed: f64) -> f64 {
        fixed + 2.0 * k as f64 * secs(n * SIZE_SPAN)
    }

    #[test]
    fn a_kernel_bound_call_keeps_its_longest_run_under_the_cap() {
        let n = 20_000;
        let secs: fn(u64) -> f64 = |m| 0.764 / 262_144.0 * m as f64 / 20_000.0;
        let mut measure = synthetic(|_| 70.0, secs, 0.05);
        let k = calibrate_k(n, MAX_K, 1.0, &mut measure).unwrap();
        let top = top_run(k, n, secs, 0.05);
        assert!(
            top < CALIBRATE_TOP_WALL.as_secs_f64(),
            "k={k}: the 2k run at 16n takes {top:.1}s"
        );
        assert_eq!(k, 262_144, "the last k whose longest run fits the budget");
    }

    #[test]
    fn a_kernel_bound_call_with_flat_wall_keeps_its_threshold_k() {
        let n = 20_000;
        let mut sizes = Vec::new();
        let mut inner = synthetic(|_| 2.0e4, |m| 6.7e-4 + 8.5e-10 * m as f64, 10.0);
        let mut measure = |m: u64, k: u64| {
            sizes.push(m);
            inner(m, k)
        };
        let k = calibrate_k(n, MAX_K, 1.0, &mut measure).unwrap();
        assert_eq!(k, 1024, "the instruction threshold's k (2e4 x 1024 >= 2e7)");
        assert!(
            sizes.contains(&(n * SIZE_SPAN)),
            "the 16n probe read the true growth: {sizes:?}"
        );
    }

    #[test]
    fn a_counted_call_keeps_its_threshold_k_and_is_never_probed_at_16n() {
        let n = 20_000;
        for (instr, want) in [(3.0, 1024u64), (300.0, 4), (0.5, 4096)] {
            let mut sizes = Vec::new();
            let per_call = move |m: u64| instr * m as f64;
            let mut measure = |m: u64, k: u64| {
                sizes.push(m);
                let i = per_call(m) * k as f64;
                Ok(Delta {
                    instructions: i,
                    moved: 0.0,
                    wall: Duration::from_secs_f64(i * 1e-9),
                    base_wall: Duration::from_secs_f64(0.002 + i * 1e-9),
                })
            };
            let k = calibrate_k(n, MAX_K, 1.0, &mut measure).unwrap();
            assert_eq!(k, want, "{instr} instructions per element");
            assert!(sizes.iter().all(|&m| m == n), "probed beyond n: {sizes:?}");
        }
    }

    #[test]
    fn the_shims_forward_and_backward_copies_count_alike() {
        if !icount_available() {
            eprintln!("skipping: no instructions:u counter here");
            return;
        }
        let dir = std::env::temp_dir().join(format!("xtarget-memshim-dir-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let shim = build_memshim(&dir).expect("cc builds the shim");
        let driver = dir.join("driver.c");
        std::fs::write(
            &driver,
            "#include <stdlib.h>\n#include <string.h>\nint main(int c, char **v) {\n  size_t n = 1 << 20;\n  \
             unsigned char *b = malloc(n + 128);\n  for (size_t i = 0; i < n + 128; i++) b[i] = (unsigned char)i;\n  \
             int up = v[1][0] == 'u';\n  for (int r = 0; r < 64; r++) {\n    if (up) memmove(b + 64, b, n); else memmove(b, b + 64, n);\n  }\n  \
             return b[n / 2] == 7;\n}\n",
        )
        .unwrap();
        let exe = dir.join("driver");
        let ok = Command::new("cc")
            .args(["-O0", "-o"])
            .arg(&exe)
            .arg(&driver)
            .status()
            .is_ok_and(|s| s.success());
        assert!(ok, "cc builds the driver");
        let count = |dirn: &str| -> u64 {
            let stat = dir.join(format!("{dirn}.csv"));
            let st = Command::new("perf")
                .args(["stat", "-x", ",", "-e", "instructions:u", "-o"])
                .arg(&stat)
                .arg("--")
                .arg("env")
                .arg(format!("LD_PRELOAD={}", shim.display()))
                .arg(&exe)
                .arg(dirn)
                .status()
                .expect("perf");
            assert!(st.code().is_some(), "driver ran");
            parse_instructions(&std::fs::read_to_string(&stat).unwrap()).expect("a count")
        };
        let (down, up) = (count("down"), count("up"));
        let _ = std::fs::remove_dir_all(&dir);
        let diff = down.abs_diff(up) as f64 / down.max(up) as f64;
        assert!(
            diff < 0.01,
            "forward copy {down} instructions, backward {up}: the directions differ by {:.1}%",
            diff * 100.0
        );
    }
}

#[cfg(test)]
mod verdict_tests {
    use super::*;
    use std::os::unix::process::ExitStatusExt;

    fn output(code: i32, stdout: &str, stderr: &str) -> std::process::Output {
        std::process::Output {
            status: std::process::ExitStatus::from_raw(code << 8),
            stdout: stdout.as_bytes().to_vec(),
            stderr: stderr.as_bytes().to_vec(),
        }
    }

    #[test]
    fn alloc_reports_the_exit_of_a_failed_run_not_its_live_count() {
        let (ok, part) = alloc_part(
            "call",
            &output(
                1,
                "",
                "error: matrix shape mismatch\nalloc: live=3 peak=9\n",
            ),
        );
        assert!(!ok);
        assert!(!part.contains("live="), "{part}");
        assert!(
            part.contains("exit Some(1)") && part.contains("matrix shape mismatch"),
            "{part}"
        );
        assert_eq!(
            alloc_part("call", &output(0, "1\n", "alloc: live=0 peak=9\n")),
            (true, "call live=0".to_string())
        );
        assert_eq!(
            alloc_part("loop", &output(0, "1\n", "alloc: live=2 peak=9\n")),
            (false, "loop live=2".to_string())
        );
    }

    #[test]
    fn a_run_that_took_the_error_path_is_reported_as_such() {
        let stderr = format!("PANIC: {ERR_PATH}: invalid base64 character\nalloc: live=0 peak=9\n");
        let want = "took the error path (the probed call returned err: invalid base64 character)";
        assert_eq!(
            run_failure(&output(1, "", &stderr)),
            format!("exit Some(1): {want}")
        );
        let (ok, part) = alloc_part("call", &output(1, "", &stderr));
        assert!(
            !ok && part.contains(want) && !part.contains("live="),
            "{part}"
        );
        let wasm = format!("PANIC: {ERR_PATH}: invalid base64 character__ALMD_WASM_ALLOC allocs=5 reused=0 live=3\n");
        let (ok, part) = alloc_part("call", &output(1, "", &wasm));
        assert!(
            !ok && part.ends_with(&format!("({want})")) && !part.contains("live="),
            "{part}"
        );
        let v = diamond_verdict(&output(1, "", &stderr), &output(1, "", &stderr));
        assert!(v.starts_with("FAIL: ") && v.contains(want), "{v}");
        assert_eq!(
            run_failure(&output(2, "", "warning: x\nerror: boom\n")),
            "exit Some(2): error: boom"
        );
    }

    #[test]
    fn a_run_that_refused_its_in_domain_input_is_reported_as_such() {
        let stderr = format!("PANIC: {OFF_DOMAIN}: none\nalloc: live=0 peak=9\n");
        let want = "refused its in-domain input (the probed call returned none)";
        assert_eq!(
            run_failure(&output(1, "", &stderr)),
            format!("exit Some(1): {want}")
        );
        let wasm =
            format!("PANIC: {OFF_DOMAIN}: false__ALMD_WASM_ALLOC allocs=5 reused=0 live=3\n");
        let (ok, part) = alloc_part("call", &output(1, "", &wasm));
        assert!(
            !ok && part.ends_with("(refused its in-domain input (the probed call returned false))")
                && !part.contains("live="),
            "{part}"
        );
        let v = diamond_verdict(&output(1, "", &stderr), &output(1, "", &stderr));
        assert!(v.starts_with("FAIL: ") && v.contains(want), "{v}");
    }

    #[test]
    fn emit_writes_every_probe_program() {
        let t = crate::generator::inspect_gen::tests::target("result.map");
        let files = probe_files(&t, 100);
        let paths: Vec<&str> = files.iter().map(|(p, _)| p.as_str()).collect();
        for want in [
            "call.almd",
            "loop.almd",
            "tail.almd",
            "fold.almd",
            "diamond/app/almide.toml",
            "diamond/app/src/main.almd",
        ] {
            assert!(paths.contains(&want), "{want}: {paths:?}");
        }
    }

    #[test]
    fn a_unit_diamond_prints_its_value_on_each_path() {
        let t = crate::generator::inspect_gen::tests::target("testing.assert_gt");
        let project = t.diamond_project(10);
        let main = project
            .files
            .iter()
            .find(|(p, _)| p.ends_with("main.almd"))
            .map(|(_, s)| s.clone())
            .unwrap();
        for v in ["d", "l", "r"] {
            assert!(main.contains(&format!("println(\"{v} = ()\")")), "{main}");
        }
        let three = "d = ()\nl = ()\nr = ()\n";
        let v = diamond_verdict(&output(0, three, ""), &output(0, three, ""));
        assert!(v.starts_with("PASS: "), "{v}");
        let v = diamond_verdict(&output(1, "", "error: boom"), &output(0, three, ""));
        assert!(v.starts_with("FAIL: "), "{v}");
        let v = diamond_verdict(&output(0, "", ""), &output(0, "", ""));
        assert!(v.starts_with("FAIL: "), "{v}");
    }
}

#[cfg(test)]
mod fit_tests {
    use super::*;

    fn sizes() -> Vec<u64> {
        (0..5).map(|i| 20_000u64 << i).collect()
    }

    fn class_of(f: impl Fn(f64) -> f64) -> &'static str {
        let ys: Vec<f64> = sizes().iter().map(|&n| 1.0e6 + f(n as f64)).collect();
        CLASSES[fit_class(&sizes(), &ys).0].0
    }

    #[test]
    fn each_curve_is_classified_as_itself_or_cheaper_never_dearer() {
        assert_eq!(class_of(|_| 3.0e7), "1");
        assert_eq!(class_of(|n| 40.0 * n), "n");
        assert_eq!(class_of(|n| 0.05 * n * n), "n2");
        assert_eq!(class_of(|n| 1.0e-6 * n * n * n), "n3");
        assert!(matches!(class_of(|n| 40.0 * n * n.ln()), "n" | "nlogn"));
    }

    fn class_of_exact(f: impl Fn(f64) -> f64) -> &'static str {
        let ys: Vec<f64> = sizes().iter().map(|&n| f(n as f64)).collect();
        CLASSES[fit_class(&sizes(), &ys).0].0
    }

    fn explained(f: impl Fn(f64) -> f64) -> bool {
        let ys: Vec<f64> = sizes().iter().map(|&n| f(n as f64)).collect();
        fit_class(&sizes(), &ys).1 <= FIT_TOLERANCE
    }

    #[test]
    fn a_sort_plus_linear_work_reads_as_nlogn() {
        assert_eq!(class_of_exact(|n| 20.0 * n + n * n.ln()), "nlogn");
        assert_eq!(class_of_exact(|n| -1.0e5 + 20.0 * n + n * n.ln()), "nlogn");
    }

    #[test]
    fn the_linear_term_does_not_let_a_steeper_curve_pass_as_nlogn() {
        for f in [|n: f64| n.powf(1.2), |n: f64| n * n.ln() * n.ln()] {
            assert!(!explained(f) || !matches!(class_of_exact(f), "1" | "log" | "n" | "nlogn"));
        }
    }

    #[test]
    fn a_single_cache_step_does_not_read_as_a_higher_order() {
        let ys: Vec<f64> = sizes()
            .iter()
            .enumerate()
            .map(|(i, &n)| 40.0 * n as f64 * if i >= 2 { 1.05 } else { 1.0 })
            .collect();
        assert_eq!(CLASSES[fit_class(&sizes(), &ys).0].0, "n");
    }

    #[test]
    fn a_series_no_class_explains_reports_its_residual_above_tolerance() {
        let ys = [2.617e5, 2.409e5, 2.015e5, 1.213e5, 0.0];
        assert!(fit_class(&sizes(), &ys).1 > FIT_TOLERANCE);
    }

    #[test]
    fn under_the_per_call_floor_is_constant() {
        let ys = [7.811e5, 1.47e2, 5.79e2, 8.2e1, 4.8e1];
        assert_eq!(fit_series(&sizes(), &ys, 1 << 20), (0, 0.0));
        assert_eq!(fit_series(&sizes(), &ys, 1024), (0, 0.0));
        assert!(fit_series(&sizes(), &ys, 64).1 > FIT_TOLERANCE);
        let drop = [2.826e3, 2.550e3, 2.036e3, 3.894e3, 5.355e3];
        assert_eq!(fit_series(&sizes(), &drop, 16), (0, 0.0));
        let drop_end = [3.622e4, 4.002e4, 3.883e4, 3.743e4, 4.045e4];
        assert_eq!(fit_series(&sizes(), &drop_end, 64), (0, 0.0));
    }

    #[test]
    fn the_floor_never_hides_a_linear_series() {
        for k in [1u64, 64, 1 << 20] {
            let ys: Vec<f64> = sizes()
                .iter()
                .map(|&m| (m as f64 / 64.0 + 100.0) * k as f64)
                .collect();
            assert_ne!(fit_series(&sizes(), &ys, k), (0, 0.0), "k = {k}");
            assert_eq!(CLASSES[fit_series(&sizes(), &ys, k).0].0, "n", "k = {k}");
        }
    }

    #[test]
    fn perf_csv_is_parsed() {
        assert_eq!(
            parse_instructions("135023,,instructions:u,362206,100.00,,\n"),
            Some(135023)
        );
        assert_eq!(
            parse_instructions("<not counted>,,instructions:u,0,0.00,,\n"),
            None
        );
    }
}
