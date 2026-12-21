use std::fmt::Write as _;
use std::time::Duration;

use super::{alloc_part_exiting, build, build_as, diamond_verdict_exiting, judge, run_artifact, run_diamond, toml_str, Ctx, Leg, World};
use crate::generator::Project;
use crate::oracle::{run_ladder, sandbox, InterpOracle, Outcome, Toolchain};
use crate::rng::SplitMix64;

pub(super) const BUFS: &[&str] = &["bytes.try_grow", "bytes.zero"];

const TOO_LONG: i64 = 2_147_418_113;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Probe {
    TryGrow,
    Zero,
}

impl Probe {
    fn of(name: &str) -> Self {
        if name == "bytes.zero" { Probe::Zero } else { Probe::TryGrow }
    }

    fn shapes(self) -> [(&'static str, &'static str, bool); 2] {
        match self {
            Probe::TryGrow => [
                ("call(n=bytes added to a cleared Buf)", "bytes.clear(b)\n    let grown = bytes.try_grow(b, N)\n    acc = acc + (if grown then 1 else 0)", false),
                ("held(n=length of the Buf, one byte added then popped)", "let grown = bytes.try_grow(b, 1)\n    acc = acc + (if grown then 1 else 0) + (bytes.pop(b) ?? 9)", true),
            ],
            Probe::Zero => [
                ("call(n=bytes zeroed)", "bytes.zero(b, 0, N)\n    acc = acc + (bytes.get(b, N - 1) ?? 9)", false),
                ("held(n=length of the Buf, 8 bytes zeroed)", "bytes.zero(b, N / 2, 8)\n    acc = acc + (bytes.get(b, N / 2) ?? 9)", true),
            ],
        }
    }
}

fn shape_program(step: &str, n: u64, k: u64, with_call: bool) -> String {
    let mut s = format!("effect fn main() -> Unit = {{\n  var b = bytes.buf({n})\n  var acc = 0\n  var i = 0\n  while i < {k} {{\n");
    if with_call {
        let _ = writeln!(s, "    {}", step.replace('N', &n.to_string()));
    }
    s.push_str("    acc = acc + 1\n    i = i + 1\n  }\n  println(\"${acc} ${bytes.len(b)}\")\n}\n");
    s
}

fn shown(model: &[u8]) -> String {
    format!("[{}]", model.iter().map(u8::to_string).collect::<Vec<_>>().join(", "))
}

fn step(probe: Probe, rng: &mut SplitMix64, model: &mut Vec<u8>) -> (String, Option<bool>) {
    let len = model.len() as i64;
    match probe {
        Probe::TryGrow => {
            let n = match rng.below(8) {
                0 => -rng.in_range(1, 1_000_000),
                1 => 0,
                2 => rng.in_range(TOO_LONG, i64::MAX / 2),
                3 => i64::MIN,
                _ => rng.in_range(1, 40),
            };
            let grown = (0..TOO_LONG - len).contains(&n);
            if grown {
                model.resize(model.len() + n as usize, 0);
            }
            let n = if n == i64::MIN { "-9223372036854775807 - 1".to_string() } else { n.to_string() };
            (n, Some(grown))
        }
        Probe::Zero => {
            let at = rng.in_range(0, len);
            let n = rng.in_range(0, len - at);
            model[at as usize..(at + n) as usize].fill(0);
            (format!("{at}, {n}"), None)
        }
    }
}

fn parity_program(probe: Probe, seed: u64, index: u64) -> (String, String) {
    let mut rng = SplitMix64::for_program(seed, index);
    let global = rng.below(3) == 0;
    let (call, ret) = match probe {
        Probe::TryGrow => ("bytes.try_grow", "Bool"),
        Probe::Zero => ("bytes.zero", "Unit"),
    };
    let (params, pass) = match probe {
        Probe::TryGrow => ("n: Int", "n"),
        Probe::Zero => ("at: Int, n: Int", "at, n"),
    };
    let mut s = format!("fn through(mut lent: Buf, {params}) -> {ret} = {call}(lent, {pass})\n\n");
    if global {
        s.push_str("var b: Buf = bytes.buf(0)\n\n");
    }
    s.push_str("effect fn main() -> Unit = {\n");
    if !global {
        s.push_str("  var b = bytes.buf(0)\n");
    }
    let (mut model, mut out): (Vec<u8>, String) = (Vec::new(), String::new());
    for _ in 0..rng.below(12) {
        let x = rng.in_range(1, 255);
        let _ = writeln!(s, "  bytes.push(b, {x})");
        model.push(x as u8);
    }
    for i in 0..2 + rng.below(6) {
        let (args, grown) = step(probe, &mut rng, &mut model);
        let f = if rng.below(2) == 0 { "through" } else { call };
        match grown {
            Some(g) => {
                let _ = writeln!(s, "  let g{i} = {f}(b, {args})\n  println(\"${{g{i}}} ${{bytes.len(b)}}\")");
                let _ = writeln!(out, "{g} {}", model.len());
            }
            None => {
                let _ = writeln!(s, "  {f}(b, {args})");
            }
        }
        if rng.below(2) == 0 {
            let x = rng.in_range(1, 255);
            let _ = writeln!(s, "  let kept{i} = bytes.to_list(b)\n  bytes.push(b, {x})\n  println(\"${{kept{i}}}\")");
            let _ = writeln!(out, "{}", shown(&model));
            model.push(x as u8);
        }
    }
    s.push_str("  println(\"${bytes.to_list(b)}\")\n}\n");
    let _ = writeln!(out, "{}", shown(&model));
    (s, out)
}

fn stop_program(seed: u64, index: u64) -> (String, String) {
    let mut rng = SplitMix64::for_program(seed ^ 0x5706, index);
    let len = rng.in_range(0, 20);
    let (at, n) = match rng.below(4) {
        0 => (-rng.in_range(1, 9), rng.in_range(0, 4)),
        1 => (rng.in_range(0, len), -rng.in_range(1, 9)),
        2 => (rng.in_range(0, len), i64::MAX),
        _ => (rng.in_range(0, len), len + rng.in_range(1, 9)),
    };
    let src = format!("effect fn main() -> Unit = {{\n  var b = bytes.buf({len})\n  bytes.zero(b, {at}, {n})\n  println(\"${{bytes.len(b)}}\")\n}}\n");
    (src, format!("bytes.zero: {n}-byte write at {at} is out of range for length {len}"))
}

fn one_stop(ctx: &Ctx, src: &str, why: &str) -> Option<String> {
    let run = |leg: Leg| {
        let art = match leg {
            Leg::Native => build(ctx, src, leg),
            Leg::Wasm => build_as(ctx, src, leg, false),
        }?;
        run_artifact(ctx, &art, leg)
    };
    let (nat, was) = (run(Leg::Native), run(Leg::Wasm));
    let stops = |r: &Result<String, String>| r.as_ref().is_err_and(|e| e.starts_with("exit Some(1)") && e.contains(why));
    (nat != was || !stops(&nat)).then(|| format!("expected a stop with {why:?}; native {nat:?} vs wasm {was:?}"))
}

fn one_parity(ctx: &Ctx, tc: &Toolchain, interp: &InterpOracle, src: &str, expected: &str) -> Option<String> {
    let file = ctx.dir.join("buf-parity.almd");
    if let Err(e) = std::fs::write(&file, src) {
        return Some(format!("scratch write failed: {e}"));
    }
    match run_ladder(tc, src, &file, &ctx.dir.join("buf-parity.wasm"), Some(interp), Some(expected)) {
        Outcome::Clean { .. } => None,
        Outcome::Finding(f) => Some(format!("{:?}: {}", f.kind, f.summary)),
        Outcome::GeneratorReject { diagnostics } => Some(format!("the check refused it: {diagnostics}")),
        Outcome::Walled { reason } | Outcome::Skipped { reason } => Some(format!("not judged: {reason}")),
    }
}

fn parity(ctx: &Ctx, probe: Probe, args: &[String]) -> String {
    let flag = |k: &str, d: u64| super::super::flag_value(args, k).and_then(|s| s.parse().ok()).unwrap_or(d);
    let (count, seed) = (flag("--count", 200), flag("--seed", 1));
    let tc = Toolchain {
        almide: ctx.almide.clone(),
        wasmtime: ctx.wasmtime.clone(),
        scratch: ctx.dir.join("buf-build"),
        timeout: Duration::from_secs(60),
        leak_check: true,
    };
    let interp = InterpOracle::new();
    let mut findings: Vec<(u64, String)> = (0..count)
        .filter_map(|i| {
            let (src, expected) = parity_program(probe, seed, i);
            one_parity(ctx, &tc, &interp, &src, &expected).map(|f| (i, f))
        })
        .collect();
    let stops = if probe == Probe::Zero { count / 10 } else { 0 };
    findings.extend((0..stops).filter_map(|i| {
        let (src, why) = stop_program(seed, i);
        one_stop(ctx, &src, &why).map(|f| (count + i, f))
    }));
    let stopping = if stops > 0 { format!(" and {stops} programs that stop on a window outside the Buf, with the same exit and message on both legs") } else { String::new() };
    match findings.first() {
        None => format!("PASS: seed {seed}, {count} programs{stopping}; {count} program(s) call it, {count} of them clean on every leg and equal to the stdout the program is built to print; unique findings 0"),
        Some((i, f)) => format!("FAIL: seed {seed}, {count} programs{stopping}; {} finding(s), first #{i}: {f}", findings.len()),
    }
}

fn diamond_project(probe: Probe) -> Project {
    let (sig, call) = match probe {
        Probe::TryGrow => ("(mut b: Buf, n: Int) -> Bool", "bytes.try_grow(b, n)"),
        Probe::Zero => ("(mut b: Buf, n: Int) -> Unit", "bytes.zero(b, 1, n)"),
    };
    let base = format!("pub fn call{sig} = {call}\n");
    let path = format!("import self.base\n\npub fn call{sig} = base.call(b, n)\n");
    let mut main = String::from("import self.base\nimport self.left\nimport self.right\n\neffect fn main() -> Unit = {\n");
    for (v, f) in [("d", call), ("l", "left.call(b, n)"), ("r", "right.call(b, n)")] {
        for n in [0, 1, 3] {
            let call = f.replace("n)", &format!("{n})")).replace("(b", &format!("({v}{n}"));
            let _ = writeln!(main, "  var {v}{n} = bytes.buf(4)\n  bytes.fill({v}{n}, 7)");
            match probe {
                Probe::TryGrow => {
                    let _ = writeln!(main, "  let {v}{n}_ok = {call}\n  println(\"{v} = ${{{v}{n}_ok}} ${{bytes.to_list({v}{n})}}\")");
                }
                Probe::Zero => {
                    let _ = writeln!(main, "  {call}\n  println(\"{v} = ${{bytes.to_list({v}{n})}}\")");
                }
            }
        }
    }
    main.push_str("}\n");
    Project {
        files: vec![
            ("app/almide.toml".into(), crate::generator::harness_manifest("permissions")),
            ("app/src/base.almd".into(), base),
            ("app/src/left.almd".into(), path.clone()),
            ("app/src/right.almd".into(), path),
            ("app/src/main.almd".into(), main),
        ],
        entry: "app/src/main.almd".into(),
    }
}

fn diamond(ctx: &Ctx, probe: Probe) -> String {
    let root = ctx.dir.join("diamond-buf");
    let entry = match diamond_project(probe).write_granted(&root, &ctx.almide) {
        Ok(entry) => entry,
        Err(e) => return format!("SKIP: {e}"),
    };
    let (Ok(nat), Ok(was)) = (run_diamond(ctx, &root, &entry, false), run_diamond(ctx, &root, &entry, true)) else {
        return "SKIP: could not run almide".into();
    };
    diamond_verdict_exiting(&nat, &was, 0)
}

fn complexity(ctx: &Ctx, probe: Probe, n: u64, order: Option<&str>) -> String {
    let mut ok = true;
    let parts: Vec<String> = probe
        .shapes()
        .iter()
        .map(|(label, step, held)| {
            let declared = if *held { Some("1") } else { order };
            let programs = |m: u64, k: u64| (shape_program(step, m, k, true), shape_program(step, m, k, false));
            judge(ctx, label, declared, n, &programs).unwrap_or_else(|s| {
                ok = false;
                s
            })
        })
        .collect();
    format!("{}: {}", if ok { "PASS" } else { "FAIL" }, parts.join("; "))
}

fn alloc(ctx: &Ctx, probe: Probe) -> String {
    let mut ok = true;
    let mut parts = Vec::new();
    for (label, step, _) in probe.shapes() {
        let src = shape_program(step, 64, 3, true);
        let file = ctx.dir.join(format!("a{:016x}.almd", super::hash(&src)));
        if std::fs::write(&file, &src).is_err() {
            return "SKIP: scratch write failed".into();
        }
        let world = match World::for_program(&ctx.dir, &src) {
            Ok(w) => w,
            Err(e) => return format!("SKIP: {e}"),
        };
        let mut cmd = std::process::Command::new(&ctx.almide);
        cmd.arg("run").arg(&file).args(["--target", "wasm", crate::incomplete::FLAG, "--"]).args(sandbox::ARGS).env("ALMIDE_WASM_ALLOC_COUNT", "1");
        world.enter(&mut cmd);
        let Ok(mut out) = cmd.output() else {
            return "SKIP: could not run almide".into();
        };
        crate::incomplete::take(&mut out.stderr);
        let (pass, part) = alloc_part_exiting(label.split('(').next().unwrap_or(label), &out, 0);
        ok &= pass;
        parts.push(part);
    }
    format!("{}: {}", if ok { "PASS" } else { "FAIL" }, parts.join(", "))
}

fn emit(root: &std::path::Path, probe: Probe, n: u64) {
    let mut files = diamond_project(probe).files;
    for (i, (_, step, _)) in probe.shapes().iter().enumerate() {
        files.push((format!("shape-{i}.almd"), shape_program(step, n, 3, true)));
    }
    files.push(("parity-0.almd".into(), parity_program(probe, 0, 0).0));
    for (p, s) in files {
        let f = root.join(p);
        let _ = std::fs::create_dir_all(f.parent().unwrap_or(root));
        let _ = std::fs::write(&f, s);
    }
}

pub(super) fn inspect(ctx: &mut Ctx, name: &str, args: &[String]) {
    let probe = Probe::of(name);
    let n: u64 = super::super::flag_value(args, "--n").and_then(|s| s.parse().ok()).unwrap_or(20_000);
    if let Some(out) = super::super::flag_value(args, "--emit") {
        return emit(std::path::Path::new(out), probe, n);
    }
    let order = super::super::flag_value(args, "--order");
    let verdicts = [
        ("parity", parity(ctx, probe, args)),
        ("complexity", complexity(ctx, probe, n, order)),
        ("alloc", alloc(ctx, probe)),
        ("diamond", diamond(ctx, probe)),
    ];
    let all_pass = verdicts.iter().all(|(_, v)| v.starts_with("PASS"));
    println!("# {name} — {}", if all_pass { "all criteria PASS (stampable)" } else { "NOT stampable" });
    for (k, v) in &verdicts {
        println!("{k} = {}", toml_str(v));
    }
    crate::incomplete::print_report();
    let _ = std::fs::remove_dir_all(&ctx.dir);
    if !all_pass {
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_parity_program_is_reproducible_and_states_its_output() {
        for probe in [Probe::TryGrow, Probe::Zero] {
            let (p, out) = parity_program(probe, 1115001, 3);
            assert_eq!((p.clone(), out.clone()), parity_program(probe, 1115001, 3));
            assert_ne!(p, parity_program(probe, 1115001, 4).0);
            assert!(out.ends_with("]\n"), "{out}");
        }
    }

    #[test]
    fn a_grow_past_the_longest_buf_leaves_the_model_as_it_was() {
        let mut seen = false;
        for i in 0..64 {
            let mut rng = SplitMix64::for_program(7, i);
            let mut model = vec![1, 2, 3];
            let (_, grown) = step(Probe::TryGrow, &mut rng, &mut model);
            if grown == Some(false) {
                seen = true;
                assert_eq!(model, [1, 2, 3]);
            }
        }
        assert!(seen);
    }

    #[test]
    fn a_stop_program_always_asks_for_a_window_outside_the_buf() {
        for i in 0..64 {
            let (src, why) = stop_program(9, i);
            assert!(src.contains("bytes.zero(b, ") && why.starts_with("bytes.zero: "), "{src}");
        }
    }
}
