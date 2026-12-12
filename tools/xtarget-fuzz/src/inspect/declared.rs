//! The inspection of a function declared on fewer than every target: its
//! `@targets(...)` in `stdlib/<module>.almd` names the targets it exists on
//! (owner ruling 2026-12-09), and the criteria are measured on exactly those
//! legs: `native` the native leg, `linux` the native leg on a Linux host, `embedded` the wasm leg on Almide's host,
//! `wasm` the wasm leg as for every function.
//!
//! - parity: each generated program states its expected stdout in its own
//!   source (`// @expect` lines), and every declared leg must print exactly
//!   that, so the legs also agree with each other. The line names the seed
//!   and the program count, as a campaign's does.
//! - complexity: the counted judge (or the timed fallback, never stampable)
//!   on each declared leg.
//! - diamond: on each declared leg the three paths agree with each other and
//!   print the expected lines.
//! - alloc: the wasm allocator's live-block count, on Almide's host, when the
//!   declaration has a wasm target; else `n/a: no wasm target declared`.
//!
//! Every evidence line names the declaration (`PASS (targets: native): ...`),
//! and tests/stdlib_inspection_test.rs reads a stamp against the declaration
//! the function has. The probes are `generator/declared_gen.rs`.

use std::path::Path;
use std::process::Command;

use almide::stdlib_info::targets::{declarations_in, Targets, Wasm};

use super::{build, judge, judge_less_setup, legs, run_artifact, run_diamond, toml_str, Ctx, Leg};
use crate::generator::declared_gen as gen;
use crate::generator::identity::expected_from_source;

/// The alloc verdict of a declaration with no wasm target: the criterion's
/// meter is the wasm allocator's.
pub(super) const ALLOC_NO_WASM: &str = "n/a: no wasm target declared";

/// The parity programs built at once: a native build of a wasmhost program
/// links wasmtime and already keeps several cores busy.
const JOBS: usize = 2;

/// The targets `name` is declared on in `repo`'s stdlib source
/// (`stdlib/<module>.almd`), else every target.
pub(super) fn declared_targets(repo: &Path, name: &str) -> Targets {
    let Some((module, func)) = name.split_once('.') else {
        return Targets::ALL;
    };
    let src = std::fs::read_to_string(repo.join("stdlib").join(format!("{module}.almd"))).unwrap_or_default();
    declarations_in(&src)
        .into_iter()
        .find(|(f, _)| f == func)
        .and_then(|(_, t)| t.ok())
        .unwrap_or(Targets::ALL)
}

fn tag(leg: Leg) -> &'static str {
    super::leg_tag(leg)
}

/// A verdict from a judge, marked with the declaration it was measured on.
fn marked(t: Targets, v: Result<String, String>) -> String {
    if t.is_all() {
        return v.map_or_else(|s| format!("FAIL: {s}"), |s| format!("PASS: {s}"));
    }
    match v {
        Ok(s) => format!("PASS (targets: {}): {s}", t.spelling()),
        Err(s) => format!("FAIL (targets: {}): {s}", t.spelling()),
    }
}

/// One parity program, built and run on every declared leg: `None` when
/// each printed exactly its expected stdout.
fn one_parity(ctx: &Ctx, src: &str) -> Option<String> {
    let Some(want) = expected_from_source(src) else {
        return Some("the program states no expected stdout".into());
    };
    for &leg in legs(ctx) {
        // A parity program runs once: its artifact goes when it has run. A
        // native wasmhost program links wasmtime, and 200 of them kept until
        // the campaign ends filled a 96 GB disk.
        let ran = build(ctx, src, leg).and_then(|art| {
            let out = run_artifact(ctx, &art, leg);
            let _ = std::fs::remove_file(&art);
            out
        });
        match ran {
            Ok(out) if out == want => {}
            Ok(out) => return Some(format!("{}: expected {want:?}, printed {out:?}", tag(leg))),
            Err(e) => return Some(format!("{}: {e}", tag(leg))),
        }
    }
    None
}

fn parity(ctx: &Ctx, name: &str, args: &[String]) -> String {
    let count: u64 = super::super::flag_value(args, "--count").and_then(|s| s.parse().ok()).unwrap_or(200);
    let seed: u64 = super::super::flag_value(args, "--seed").and_then(|s| s.parse().ok()).unwrap_or_else(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or_default()
    });
    let next = std::sync::atomic::AtomicU64::new(0);
    let findings = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..JOBS {
            s.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if i >= count {
                    break;
                }
                if let Some(f) = one_parity(ctx, &gen::parity_program(name, seed, i)) {
                    findings.lock().unwrap_or_else(|p| p.into_inner()).push((i, f));
                }
            });
        }
    });
    let mut findings = findings.into_inner().unwrap_or_else(|p| p.into_inner());
    findings.sort_by_key(|(i, _)| *i);
    let clean = count - findings.len() as u64;
    let on: Vec<&str> = legs(ctx).iter().map(|l| tag(*l)).collect();
    let line = format!(
        "self-check on {}, seed {seed}, {count} programs; {count} program(s) call it, {clean} of them print their expected stdout",
        on.join(" and ")
    );
    match findings.first() {
        None if count > 0 => marked(ctx.targets, Ok(format!("{line}; unique findings 0"))),
        None => marked(ctx.targets, Err(line)),
        Some((i, f)) => marked(ctx.targets, Err(format!("{line}; {} finding(s), first #{i}: {f}", findings.len()))),
    }
}

fn complexity(ctx: &Ctx, name: &str, n: u64, order: Option<&str>) -> String {
    let programs = |m: u64, k: u64| (gen::call_program(name, m, k, true), gen::call_program(name, m, k, false));
    // A probe whose loop sets up more than the call on each turn has that
    // set-up's marginal taken off (`judge_less_setup`).
    let judge = if crate::generator::declared_wasmhost::sets_up_each_turn(name) { judge_less_setup } else { judge };
    marked(ctx.targets, judge(ctx, if crate::generator::declared_wasmhost::RECIPES.contains(&name) { crate::generator::declared_wasmhost::meter(name) } else if name.starts_with("process.") { "call(n=stdin bytes, k=calls)" } else if name.starts_with("http.") { "call(n=body bytes, k=calls)" } else if name.starts_with("linux.") { "call(no size, k=calls)" } else if name.starts_with("fs.") { "call(n=text bytes appended, k=calls)" } else { "call(n=guest payload bytes, k=runs)" }, order, n, &programs))
}

fn diamond(ctx: &Ctx, name: &str) -> String {
    let root = ctx.dir.join("diamond-declared");
    let entry = match gen::diamond_project(name).write_granted(&root, &ctx.almide) {
        Ok(entry) => entry,
        Err(e) => return format!("SKIP (targets: {}): {e}", ctx.targets.spelling()),
    };
    let mut runs = Vec::new();
    for &leg in legs(ctx) {
        let Ok(out) = run_diamond(ctx, &root, &entry, matches!(leg, Leg::Wasm)) else {
            return format!("SKIP (targets: {}): could not run almide", ctx.targets.spelling());
        };
        runs.push((leg, out));
    }
    marked(ctx.targets, diamond_verdict(&runs, &gen::diamond_expected(name)))
}

/// The diamond's runs, one per declared leg: each exits 0, its three paths
/// are equal (the shared verdict, given the run as both of its legs), and
/// its lines are the expected ones.
fn diamond_verdict(runs: &[(Leg, std::process::Output)], want: &str) -> Result<String, String> {
    let mut rest = String::new();
    for (leg, out) in runs {
        if !out.status.success() {
            return Err(format!("{} exit {:?} ({})", tag(*leg), out.status.code(), super::failure_reason(&out.stderr)));
        }
        let shared = super::diamond_verdict_exiting(out, out, 0);
        let Some(r) = shared.strip_prefix("PASS: ") else {
            let why = shared.split_once(": ").map_or(shared.as_str(), |(_, r)| r);
            return Err(format!("{}: {}", tag(*leg), why.replace("on both legs", "").replace("on native", "").trim_end()));
        };
        let got = String::from_utf8_lossy(&out.stdout);
        if got != want {
            return Err(format!("{}: the paths agree but differ from the expected lines: expected {want:?}, printed {got:?}", tag(*leg)));
        }
        rest = r.replace(" on both legs", "");
    }
    let on: Vec<&str> = runs.iter().map(|(l, _)| tag(*l)).collect();
    Ok(format!("{rest} on {}, each the expected line", on.join(" and ")))
}

/// Live wasm blocks at exit of the call program, on Almide's host.
fn alloc(ctx: &Ctx, name: &str, n: u64) -> String {
    let src = gen::call_program(name, n, 3, true);
    let file = ctx.dir.join(format!("a{:016x}.almd", super::hash(&src)));
    if std::fs::write(&file, &src).is_err() {
        return format!("SKIP (targets: {}): scratch write failed", ctx.targets.spelling());
    }
    let world = match super::World::for_program(&ctx.dir, &src) {
        Ok(w) => w,
        Err(e) => return format!("SKIP (targets: {}): {e}", ctx.targets.spelling()),
    };
    let mut cmd = Command::new(&ctx.almide);
    cmd.arg("run")
        .arg(&file)
        .args(["--target", "wasm", crate::incomplete::FLAG, "--"])
        .args(super::sandbox::ARGS)
        .env("ALMIDE_WASM_ALLOC_COUNT", "1");
    world.enter(&mut cmd);
    let Ok(mut out) = cmd.output() else {
        return format!("SKIP (targets: {}): could not run almide", ctx.targets.spelling());
    };
    crate::incomplete::take(&mut out.stderr);
    let (pass, part) = super::alloc_part_exiting("call", &out, 0);
    marked(ctx.targets, if pass { Ok(part) } else { Err(part) })
}

pub(super) fn inspect(ctx: &mut Ctx, name: &str, args: &[String]) {
    let decl = ctx.targets.spelling();
    let default_n = if ctx.icount { 20_000 } else { 200_000 };
    let n: u64 = super::super::flag_value(args, "--n").and_then(|s| s.parse().ok()).unwrap_or(default_n);
    if !gen::RECIPES.contains(&name) {
        let why = format!("FAIL (targets: {decl}): no probe for this function (generator/declared_gen.rs RECIPES)");
        println!("# {name} — NOT stampable");
        for k in ["parity", "complexity", "diamond", "alloc"] {
            println!("{k} = {}", toml_str(&why));
        }
        let _ = std::fs::remove_dir_all(&ctx.dir);
        std::process::exit(1);
    }
    if let Some(out) = super::super::flag_value(args, "--emit") {
        let root = Path::new(out);
        let mut files = gen::diamond_project(name).files;
        files.push(("call.almd".into(), gen::call_program(name, n, 3, true)));
        files.push(("parity-0.almd".into(), gen::parity_program(name, 0, 0)));
        for (p, s) in files {
            let f = root.join(p);
            let _ = std::fs::create_dir_all(f.parent().unwrap_or(root));
            let _ = std::fs::write(&f, s);
        }
        let _ = std::fs::remove_dir_all(&ctx.dir);
        return;
    }
    let order = super::super::flag_value(args, "--order");
    let verdicts = [
        ("parity", parity(ctx, name, args)),
        ("complexity", complexity(ctx, name, n, order)),
        ("alloc", if ctx.targets.wasm == Wasm::None { ALLOC_NO_WASM.to_string() } else { alloc(ctx, name, n) }),
        ("diamond", diamond(ctx, name)),
    ];
    let all_pass = verdicts.iter().all(|(k, v)| v.starts_with("PASS") || (*k == "alloc" && v == ALLOC_NO_WASM));
    println!(
        "# {name} — {}",
        if all_pass { format!("all criteria PASS on its declared targets ({decl}), stampable") } else { "NOT stampable".to_string() }
    );
    for (k, v) in &verdicts {
        println!("{k} = {}", toml_str(v));
    }
    let _ = std::fs::remove_dir_all(&ctx.dir);
    if !all_pass {
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output(code: i32, stdout: &str) -> std::process::Output {
        use std::os::unix::process::ExitStatusExt;
        std::process::Output { status: std::process::ExitStatus::from_raw(code << 8), stdout: stdout.as_bytes().to_vec(), stderr: Vec::new() }
    }

    #[test]
    fn a_judge_verdict_names_the_declaration() {
        let native = Targets::parse_args("native").unwrap();
        let host = Targets::parse_args("native, embedded").unwrap();
        assert_eq!(marked(native, Ok("call ok".into())), "PASS (targets: native): call ok");
        assert_eq!(marked(host, Ok("call ok".into())), "PASS (targets: native, embedded): call ok");
        assert!(marked(native, Err("x [meter=wall-time, no PMU: not stampable]".into())).starts_with("FAIL (targets: native): "));
    }

    #[test]
    fn the_diamond_passes_only_on_the_expected_lines_on_every_leg() {
        let want = gen::diamond_expected("wasmhost.run");
        let v = diamond_verdict(&[(Leg::Native, output(0, &want))], &want).unwrap();
        assert!(v.starts_with("direct = via left = via right (3 line(s) each) on native"), "{v}");
        assert!(!v.contains("both legs"), "{v}");
        let both = diamond_verdict(&[(Leg::Native, output(0, &want)), (Leg::Wasm, output(0, &want))], &want).unwrap();
        assert!(both.ends_with("on native and wasm, each the expected line"), "{both}");
        let other = want.replace("guest ran", "guest RAN");
        assert!(diamond_verdict(&[(Leg::Native, output(0, &other))], &want).unwrap_err().starts_with("native: the paths agree"));
        assert!(diamond_verdict(&[(Leg::Native, output(0, &want)), (Leg::Wasm, output(0, &other))], &want).unwrap_err().starts_with("wasm: "));
        assert!(diamond_verdict(&[(Leg::Native, output(1, &want))], &want).is_err());
    }

    /// The mode reads the declaration from the repo's stdlib source; with no
    /// declaration a function is on every target, and so inspected as before.
    #[test]
    fn the_mode_follows_the_declaration_in_the_stdlib_source() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for f in ["list.map", "unix.listen", "process.pid", "no_such_module.f"] {
            assert!(declared_targets(&repo, f).is_all(), "{f}");
        }
        let dir = std::env::temp_dir().join(format!("xtarget-declared-{}", std::process::id()));
        let _ = std::fs::create_dir_all(dir.join("stdlib"));
        std::fs::write(dir.join("stdlib/os.almd"), "/// Reap.\n@targets(native)\neffect fn reap() -> Int = 0\n\nfn other() -> Int = 1\n").unwrap();
        assert_eq!(declared_targets(&dir, "os.reap"), Targets::parse_args("native").unwrap());
        assert!(declared_targets(&dir, "os.other").is_all());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
