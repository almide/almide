use std::time::Instant;

use crate::err;

pub fn cmd_bench(file: &str, runs: u32, target: Option<&str>, args: &[String]) {
    let runs = runs.max(1);
    match target {
        None | Some("rust") | Some("native") => bench_native(file, runs, args),
        Some("wasm") | Some("wasm32") | Some("wasi") => bench_wasm(file, runs, args),
        Some(other) => {
            err(&format!("error: unknown bench target '{other}' (native, wasm)"));
            std::process::exit(2);
        }
    }
}

fn bench_native(file: &str, runs: u32, args: &[String]) {
    let source = match super::run::native_program_source(file) {
        Ok(s) => s,
        Err(e) => {
            err(&format!("Compile error:\n{e}"));
            std::process::exit(1);
        }
    };
    let Some(rs_code) = inject_main_timer(&source.rs_code) else {
        err("error: the generated program has no `fn main` to time");
        std::process::exit(1);
    };
    err("bench: building native release binary…");
    let (native_deps, source_root) = (source.native_deps, source.source_root);
    let bin = match super::run::build_native_cached(&rs_code, false, true, None, &native_deps, source_root.as_deref()) {
        Ok(b) => b,
        Err(e) => {
            err(&format!("Compile error:\n{e}"));
            std::process::exit(1);
        }
    };
    let ns_file = super::private_path(&format!("bench-main-{}.ns", std::process::id()));
    let run_once = || -> Result<(Vec<u8>, Timing), String> {
        let _ = std::fs::remove_file(&ns_file);
        let started = Instant::now();
        let out = std::process::Command::new(&bin)
            .args(args)
            .env("ALMIDE_BENCH_MAIN_NS", &ns_file)
            .output()
            .map_err(|e| format!("execution failed: {e}"))?;
        let cold = started.elapsed().as_secs_f64();
        if !out.status.success() {
            return Err(format!(
                "workload exited {} — bench only times a clean run:\n{}",
                out.status.code().unwrap_or(-1),
                String::from_utf8_lossy(&out.stderr)
            ));
        }
        let main_ns: u128 = std::fs::read_to_string(&ns_file)
            .ok()
            .and_then(|t| t.trim().parse().ok())
            .ok_or("the program's `main` did not return normally, so its run cannot be timed (a `process.exit` skips the timer)")?;
        Ok((out.stdout, Timing { main: main_ns as f64 / 1e9, cold }))
    };
    run_bench(file, "native (release)", "spawn + run", runs, run_once);
    let _ = std::fs::remove_file(&ns_file);
}

fn inject_main_timer(rs_code: &str) -> Option<String> {
    const TIMER: &str = "    struct __AlmideBenchMain(std::time::Instant);\n    impl Drop for __AlmideBenchMain {\n        fn drop(&mut self) {\n            if let Some(p) = std::env::var_os(\"ALMIDE_BENCH_MAIN_NS\") {\n                let _ = std::fs::write(p, self.0.elapsed().as_nanos().to_string());\n            }\n        }\n    }\n    let __almide_bench_main = __AlmideBenchMain(std::time::Instant::now());\n";
    let at = rs_code.find("\nfn main() {\n")? + "\nfn main() {\n".len();
    Some(format!("{}{TIMER}{}", &rs_code[..at], &rs_code[at..]))
}

struct Timing {
    main: f64,
    cold: f64,
}

fn bench_wasm(file: &str, runs: u32, args: &[String]) {
    let (bytes, _host_ops) = match super::verify::certified(file, || super::wasm_compile::compile_to_wasm_bytes(file, false, true, false, true)) {
        Ok(b) => b,
        Err(()) => std::process::exit(1),
    };
    let args = args.to_vec();
    let run_once = move || -> Result<(Vec<u8>, Timing), String> {
        let started = Instant::now();
        let r = almide_wasm_run::run_wasm_unbounded_args(&bytes, &args).map_err(|e| format!("embedded wasm host: {e}"))?;
        let cold = started.elapsed().as_secs_f64();
        if r.exit != 0 {
            return Err(format!("workload exited {} — bench only times a clean run:\n{}", r.exit, r.stderr));
        }
        Ok((r.stdout.into_bytes(), Timing { main: r.main_secs, cold }))
    };
    run_bench(file, "wasm (embedded host)", "compile + instantiate + run", runs, run_once);
}

fn run_bench<F>(file: &str, leg: &str, cold_what: &str, runs: u32, mut run_once: F)
where
    F: FnMut() -> Result<(Vec<u8>, Timing), String>,
{
    let (reference, _) = match run_once() {
        Ok(r) => r,
        Err(e) => {
            err(&format!("error: {e}"));
            std::process::exit(1);
        }
    };
    let mut mains: Vec<f64> = Vec::with_capacity(runs as usize);
    let mut colds: Vec<f64> = Vec::with_capacity(runs as usize);
    for i in 0..runs {
        match run_once() {
            Ok((stdout, t)) => {
                if stdout != reference {
                    err(&format!(
                        "error: run {} produced different output than the reference — the workload is nondeterministic, and a benchmark whose output changes is measuring different work. Pin the workload (seed / fixed input) and retry.",
                        i + 1
                    ));
                    std::process::exit(1);
                }
                mains.push(t.main);
                colds.push(t.cold);
            }
            Err(e) => {
                err(&format!("error: {e}"));
                std::process::exit(1);
            }
        }
    }
    for v in [&mut mains, &mut colds] {
        v.sort_by(|a, b| a.partial_cmp(b).expect("times are finite"));
    }
    let ms = |s: f64| s * 1000.0;
    err(&format!(
        "bench {file} [{leg}]: median {:.2} ms (min {:.2}, max {:.2}, {} run(s) + 1 warmup, main() only, output verified identical across all runs); cold start median {:.2} ms (min {:.2}, {cold_what})",
        ms(mains[mains.len() / 2]),
        ms(mains[0]),
        ms(mains[mains.len() - 1]),
        runs,
        ms(colds[colds.len() / 2]),
        ms(colds[0]),
    ));
}
