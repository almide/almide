// The interpreter leg of the spec/wasm_cross corpus: lowers a fixture to
// linked IR in-process and runs the reference interpreter over it. Shared by
// tests/wasm_runtime_interp_oracle.rs (through corpus.rs) and by
// tests/wasm_runtime_interp_ledger.rs, which includes THIS file alone — the
// ledger is backend-free by design and must never touch the corpus table.
//
// Imports for the interp leg, which lowers source to linked IR in-process.
// The root package already depends on every one of these crates, which is why
// the wasm_runtime_* binaries can host the 3-way gate at all.
use almide_frontend::canonicalize;
use almide_frontend::check::Checker;
use almide_frontend::lower::lower_program;
use almide_interp::{Interpreter, RunStatus};
use almide_lang::lexer::Lexer;
use almide_lang::parser::Parser;

// ── Leg 4: the reference interpreter (no build — evaluates linked IR in-process) ──

/// The interp leg's outcome. Either an observable `(exit, stdout, stderr)`
/// 3-tuple to vote with, or a `Skip(reason)` meaning the interpreter cannot run
/// this fixture — NOT a divergence.
enum InterpLeg {
    Ran(i32, String, String),
    Skip(String),
}

/// Lower `source` to a linked `IrProgram` at the interpreter's cut point
/// (`lower → optimize → mono → ir_link`) with NO stdlib bodies loaded — the same
/// lightweight `canonicalize(.., iter::empty())` recipe the interp's eval_test
/// uses. Returns `Err(reason)` (rather than panicking) when the program does not
/// parse / typecheck at this cut point, so the harness can record it as a clean,
/// reasoned skip (e.g. `import json` is unresolved without the json module
/// source). All of parse / check / lower run under `catch_unwind` so an internal
/// `assert`/`unwrap` in the frontend on an out-of-scope construct degrades to a
/// skip instead of crashing the whole gate.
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

        // The BUNDLED pure-Almide modules the fixture imports, loaded the way
        // the DRIVER's resolve loads them (parse the embedded source, register
        // as a user module, lower into `ir.modules`) — so `args.*` bodies land
        // in the interp's tier-(i) module dispatch instead of falling through
        // to `Unsupported` (#1217). Allowlisted per module and expanded by
        // MEASUREMENT (the abstain ledger names what each addition closes):
        // a module whose fns reach unfloored effect prims would lower fine
        // here and then abstain per call anyway, so listing it buys nothing.
        //   args — #1217 (the argv floor).
        //   html — #1844: closes availability_pure_batch (`html.escape`); its
        //          `mod type SafeHtml = String` newtype is the interp's
        //          identity ctor + pass-through pattern (#1835).
        //   path — #1844: the next stop of availability_pure_batch after html
        //          (`path.join`).
        //   url  — #1844: closes stdlib_type_shadow (`url.parse`); pure
        //          string arithmetic over the bridge, no prim reached.
        //   secret — #4107: `secret.new` / `secret.reveal` and the type's
        //          declared `Secret.repr`, pure Almide (the declared-repr
        //          walkers are frontend IR, so the interp runs them as is).
        //   env / hash — row 20 (C-438, C-422): `env.secret` and the Secret
        //          HMAC cells are pure Almide over the env floor and
        //          sha256/sha512; lowered as modules, their effect fns carry
        //          the Result their callers' `!` reads.
        //   http   — row 22 (C-436): `http.decode_json[T]` is generic over the
        //          caller's input type, so the self-host pool (lowered without
        //          mono) has no body for it; lowered as a module here it is
        //          monomorphized per input type like any user generic.
        //   bigint — C-419 (bigint_text_and_pow_limits): the whole module is
        //          pure Almide over a `{ neg, limbs }` record, and `from[S:
        //          Numeric]` wants the per-type mono only a module lowering
        //          gives, so the registry pool has no body for any of it.
        //   uuid — C-441: v7's bundled body uses the existing clock, entropy
        //          and per-run stamp floors; loading it supplies the third vote.
        //   kv   — C-467: the module is pure Almide over six `@intrinsic`
        //          leaves, and `kv.store(name)` reaches its body only through
        //          the lowering's caller-package rewrite, so the registry pool
        //          has no body for it. Lowered as a module, its public fns run
        //          as written and the leaves are the interp's own restatement
        //          of the store (crates/almide-interp/src/kv_bridge.rs). Its
        //          fixtures are on the embedded lane (spec/embedded_cross —
        //          no stock artifact carries a store), read by
        //          tests/embedded_cross_test.rs.
        //   jsonschema — #5126: pure Almide over value and regex; a
        //          module that needs `import jsonschema` has no body in the
        //          registry pool.
        //   toml — #5124 (toml_parse_document): the whole module is pure
        //          Almide over bytes, value and map, and a module that needs
        //          `import toml` has no body in the registry pool.
        //   wasm — #5125: pure Almide over bytes; a module that needs
        //          `import wasm` has no body in the registry pool.
        const INTERP_BUNDLED_MODULES: &[&str] = &["args", "bigint", "env", "hash", "html", "http", "jsonschema", "kv", "path", "secret", "toml", "url", "uuid", "wasm"];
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
            // The common case: an `import json|regex|…` fixture whose module
            // source is not loaded by the empty-stdlib recipe. A reasoned skip,
            // not a divergence.
            return Err(format!("type errors at interp cut point: {:?}", errors));
        }

        let mut ir = lower_program(&prog, &checker.env, &checker.type_map);
        // Mirror `lower_one_user_module`'s essentials (compile_driver.rs): infer
        // the module body, swap in ITS import table for lowering, push the
        // lowered IrModule. A module type error is a reasoned skip, not a crash.
        for (name, mod_prog) in &mut bundled {
            // The DRIVER swallows a bundled module's own check diagnostics (its
            // reporting path is keyed by user source files, which a bundled
            // module does not have) and lowers anyway — mirror that exactly;
            // the 3-way voting gate is the arbiter of whether the result is
            // faithful, not this recipe.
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

/// Run the fixture through the interpreter. Maps the interpreter's own
/// self-reported scope limits to a `Skip`; everything else is a real third vote.
/// stdout/stderr are `.trim()`-ed to match the native/wasm legs' comparison.
fn run_interp_capture(source: &str) -> InterpLeg {
    run_interp_capture_with_fallbacks(source).0
}

/// [`run_interp_capture`] plus the module calls the hand-mirrored bridge
/// answered as the lowered body's FALLBACK (#2185: `(module.func, why the
/// body abstained)`), the residue `interp_bridge_fallback_ledger` audits.
fn run_interp_capture_with_fallbacks(source: &str) -> (InterpLeg, Vec<(String, String)>) {
    let ir = match lower_for_interp(source) {
        Ok(ir) => ir,
        Err(reason) => return (InterpLeg::Skip(reason), Vec::new()),
    };
    // The interpreter is single-shot per program; catch a defensive panic so an
    // evaluator bug surfaces as a loud skip rather than poisoning the gate.
    let outcome = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        Interpreter::new(&ir).run_main()
    })) {
        Ok(o) => o,
        Err(_) => return (InterpLeg::Skip("interp evaluation panicked".to_string()), Vec::new()),
    };
    let fallbacks = outcome.bridge_fallbacks.clone();
    let leg = match &outcome.status {
        // `Exited(n)` RAN — it is an explicit `process.exit(n)`, a real
        // observable outcome the backends reproduce exactly, so it casts a
        // vote like Ok and Aborted. Folding it into a skip would have hidden
        // #1124's fixture from the third judge, which is the one that catches
        // a bug both backends share.
        RunStatus::Ok | RunStatus::Aborted | RunStatus::Exited(_) => InterpLeg::Ran(
            outcome.exit_code(),
            outcome.stdout.trim().to_string(),
            outcome.stderr.trim().to_string(),
        ),
        RunStatus::Unsupported(what) => {
            InterpLeg::Skip(format!("out-of-interp-scope capability: {what}"))
        }
        // `StackExhausted` is C-196's defined abort at the INTERPRETER's
        // declared threshold (MAX_DEPTH), and the thresholds are per target:
        // where the backends recurse deeper (or TCO) and finish, an exit-1
        // vote would raise a false BOTH-BACKENDS-WRONG banner. This leg cannot
        // see the other legs, so it abstains under the same reason the old
        // depth-as-fuel outcome gave (the abstain ledger and classes carry it).
        RunStatus::FuelExhausted | RunStatus::StackExhausted => {
            InterpLeg::Skip("interp fuel/recursion budget exhausted".to_string())
        }
    };
    (leg, fallbacks)
}

/// One fixture's interp outcome plus the bridge fallbacks it reached — what
/// [`run_interp_capture_with_fallbacks`] returns, computed once per fixture.
type InterpSweepRow = (InterpLeg, Vec<(String, String)>);

/// Evaluate every source through the interp leg on a scoped thread pool and
/// return the rows in INPUT order (#2381). The sweep is the whole cost of the
/// ledger gates (~1650 s serial on CI) and a quarter of the oracle's; the leg
/// is backend-free — no `almide` spawn, no wasmtime, no build scratch — and the
/// interpreter is thread-confined by construction (`run_main` already moves
/// each evaluation onto its own big-stack thread, so the worker's stack is
/// never the recursion bound; the only process statics are the `OnceLock`/
/// `RwLock` caches in stdlib_pool.rs, bundled_sigs.rs and parse_cache.rs and
/// the `ThreadedRodeo` interner), so N fixtures at a time is the same
/// computation as one at a time.
///
/// Rows are collected BY INDEX, never by completion order: a worker takes the
/// next unclaimed index from a shared counter (fixtures are uneven, so a
/// static split would idle threads), returns `(index, row)` pairs, and the
/// caller places them — every report and ledger line stays in sorted corpus
/// order, byte-identical to the serial sweep. A worker panic (there is none
/// today: both the lowering and the evaluation are under `catch_unwind`)
/// propagates through `join` rather than leaving a hole.
///
/// `ALMIDE_INTERP_SWEEP_THREADS=<n>` overrides the pool width (`1` reproduces
/// the serial sweep exactly — the A/B lever); the default is
/// `available_parallelism`, capped at the fixture count.
///
/// `stems` names each source (same order); the wall of every evaluation is
/// recorded under `ALMIDE_CORPUS_WEIGHTS_DIR` as the `interp` column of
/// proofs/corpus-weights.txt (#2457), which the corpus slices balance on.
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
