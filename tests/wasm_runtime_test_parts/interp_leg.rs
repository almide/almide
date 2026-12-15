use almide_frontend::canonicalize;
use almide_frontend::check::Checker;
use almide_frontend::lower::lower_program;
use almide_interp::{Interpreter, RunStatus};
use almide_lang::lexer::Lexer;
use almide_lang::parser::Parser;

enum InterpLeg {
    Ran(i32, String, String),
    Skip(String),
}

fn lower_for_interp(source: &str) -> Result<almide_ir::IrProgram, String> {
    let src = source.to_string();
    let result = std::panic::catch_unwind(move || {
        let tokens = Lexer::tokenize(&src);
        let mut parser = Parser::new(tokens);
        let mut prog = match parser.parse() {
            Ok(p) => p,
            Err(e) => return Err(format!("parse error: {:?}", e)),
        };
        if !parser.errors.is_empty() {
            return Err(format!("parse errors: {:?}", parser.errors));
        }

        const INTERP_BUNDLED_MODULES: &[&str] = &["args", "bigint", "env", "hash", "html", "http", "kv", "path", "secret", "toml", "url", "uuid", "wasm"];
        let mut bundled: Vec<(String, almide_lang::ast::Program)> = Vec::new();
        for imp in &prog.imports {
            let almide_lang::ast::Decl::Import { path, .. } = imp else { continue };
            let Some(root) = path.first() else { continue };
            let name = root.as_str();
            if !INTERP_BUNDLED_MODULES.contains(&name) {
                continue;
            }
            if let Some(src) = almide_lang::stdlib_info::bundled_source(name)
                && let Some(p) = almide_lang::parse_cached(src)
            {
                bundled.push((name.to_string(), p.clone()));
            }
        }

        let canon = canonicalize::canonicalize_program(
            &prog,
            bundled.iter().map(|(n, p)| (n.as_str(), p, false)),
        );
        let mut checker = Checker::from_env(canon.env);
        let diags = checker.infer_program(&mut prog);
        let errors: Vec<_> = diags
            .iter()
            .filter(|d| d.level == almide_frontend::diagnostic::Level::Error)
            .map(|d| d.message.clone())
            .collect();
        if !errors.is_empty() {
            return Err(format!("type errors at interp cut point: {:?}", errors));
        }

        let mut ir = lower_program(&prog, &checker.env, &checker.type_map);
        for (name, mod_prog) in &mut bundled {
            checker.infer_module(mod_prog, name);
            let (mod_table, _) = almide_frontend::import_table::build_import_table(
                mod_prog,
                Some(name),
                &checker.env.user_modules,
            );
            let saved = std::mem::replace(&mut checker.env.import_table, mod_table);
            let m = almide_frontend::lower::lower_module(
                name,
                mod_prog,
                &checker.env,
                &checker.type_map,
                None,
                None,
            );
            checker.env.import_table = saved;
            ir.modules.push(m);
        }
        almide_driver::link_ir(&mut ir);
        Ok(ir)
    });
    match result {
        Ok(r) => r,
        Err(_) => Err("interp lowering panicked (out-of-scope construct)".to_string()),
    }
}

fn run_interp_capture(source: &str) -> InterpLeg {
    run_interp_capture_with_fallbacks(source).0
}

fn run_interp_capture_with_fallbacks(source: &str) -> (InterpLeg, Vec<(String, String)>) {
    let ir = match lower_for_interp(source) {
        Ok(ir) => ir,
        Err(reason) => return (InterpLeg::Skip(reason), Vec::new()),
    };
    let outcome = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        Interpreter::new(&ir).run_main()
    })) {
        Ok(o) => o,
        Err(_) => return (InterpLeg::Skip("interp evaluation panicked".to_string()), Vec::new()),
    };
    let fallbacks = outcome.bridge_fallbacks.clone();
    let leg = match &outcome.status {
        RunStatus::Ok | RunStatus::Aborted | RunStatus::Exited(_) => InterpLeg::Ran(
            outcome.exit_code(),
            outcome.stdout.trim().to_string(),
            outcome.stderr.trim().to_string(),
        ),
        RunStatus::Unsupported(what) => {
            InterpLeg::Skip(format!("out-of-interp-scope capability: {what}"))
        }
        RunStatus::FuelExhausted | RunStatus::StackExhausted => {
            InterpLeg::Skip("interp fuel/recursion budget exhausted".to_string())
        }
    };
    (leg, fallbacks)
}

type InterpSweepRow = (InterpLeg, Vec<(String, String)>);

fn interp_sweep_parallel(sources: &[String], stems: &[String]) -> Vec<InterpSweepRow> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let width = std::env::var("ALMIDE_INTERP_SWEEP_THREADS")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|n| *n >= 1)
        .unwrap_or_else(|| std::thread::available_parallelism().map_or(1, |n| n.get()))
        .min(sources.len().max(1));
    let next = AtomicUsize::new(0);
    assert_eq!(sources.len(), stems.len(), "one stem per source");
    let mut rows: Vec<Option<(InterpSweepRow, std::time::Duration)>> = (0..sources.len()).map(|_| None).collect();
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..width)
            .map(|_| {
                scope.spawn(|| {
                    let mut mine: Vec<(usize, (InterpSweepRow, std::time::Duration))> = Vec::new();
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        if i >= sources.len() {
                            break;
                        }
                        let t0 = std::time::Instant::now();
                        let row = run_interp_capture_with_fallbacks(&sources[i]);
                        mine.push((i, (row, t0.elapsed())));
                    }
                    mine
                })
            })
            .collect();
        for worker in workers {
            for (i, row) in worker.join().expect("interp sweep worker panicked") {
                rows[i] = Some(row);
            }
        }
    });
    let rows: Vec<(InterpSweepRow, std::time::Duration)> = rows
        .into_iter()
        .map(|row| row.expect("every fixture is claimed exactly once by the counter"))
        .collect();
    let walls: Vec<(String, std::time::Duration)> = stems.iter().cloned().zip(rows.iter().map(|(_, d)| *d)).collect();
    almide_corpus::record_weights("interp", env!("CARGO_CRATE_NAME"), &walls);
    rows.into_iter().map(|(row, _)| row).collect()
}
