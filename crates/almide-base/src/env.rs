//! The `ALMIDE_*` environment switches — ONE registry (#2205).
//!
//! The tree reads behaviour switches from the environment: which wasm leg
//! renders, whether a gate is bypassed, which pass is ablated, which trace
//! channel prints. Each used to be its own `std::env::var("…")` somewhere,
//! so the set of switches existed only as a grep, two sites could disagree on
//! what "set" means (`ALMIDE_FUEL_PROBE=0` forced a leg at one site and armed
//! nothing at another), and a run could produce its verdict under a forced
//! route without the log saying so.
//!
//! [`SWITCHES`] is the roster: every name the compiler, the runtime, the test
//! harness, the scripts and the workflows read, with what it does. The
//! compiler-proper crates read ONLY through [`flag`] / [`var`], which give every
//! switch one boolean semantics and print one stderr line the first time a
//! route-forcing or gate-bypassing switch is found ON. `scripts/check-env-
//! switches.sh` refuses an unregistered name anywhere in the tree, a direct
//! `std::env::var("ALMIDE_…")` outside the crates that cannot depend on this one
//! (`runtime/rs`, `almide-rt-core`), and drift between this table and the one
//! rendered into `docs/specs/cli.md` (`almide switches --md`).
//!
//! The NAMES are a compatibility surface — they are what someone debugging
//! types on the command line — so a rename is a documented change, never a
//! refactor.

/// How a switch's value is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// On/off: set to anything but an OFF spelling (see [`is_on`]).
    Flag,
    /// Carries a value (a substring filter, a number, a path, a list).
    Value,
}

/// What a switch changes — the axis the stderr announcement and the docs table
/// sort by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// Forces which compiler leg / emission route runs. ANNOUNCED on stderr
    /// when on: a verdict produced under a forced route must say so.
    Route,
    /// Bypasses or relaxes a check the default run performs. ANNOUNCED.
    Gate,
    /// Turns a pass or an optimisation off for measurement (ablation).
    Ablation,
    /// Arms a runtime trap the shipped artifact leaves off.
    Trap,
    /// Adds instrumentation to the emitted artifact — allocation counters, a
    /// fixed or poisoning allocator — that a harness reads back. The program
    /// computes the same values, but the artifact is not the shipped one.
    Instrument,
    /// Adds stderr output only (a trace channel, a dump, a profile).
    Debug,
    /// A CLI / tooling knob that changes where things go or how much is kept,
    /// never what a program computes.
    Tool,
    /// Read by the COMPILED PROGRAM (the native runtime, the stdlib, the
    /// embedded wasm host) at its own run time.
    Runtime,
    /// A test-harness hook: read by `tests/`, `crates/*/tests`, `tools/`.
    Harness,
    /// Set or read only by CI workflows and `scripts/`.
    Ci,
}

/// One registered switch.
#[derive(Debug)]
pub struct Switch {
    pub name: &'static str,
    pub kind: Kind,
    pub scope: Scope,
    /// What it does, in one sentence (rendered into `docs/specs/cli.md`).
    pub doc: &'static str,
}

const fn sw(name: &'static str, kind: Kind, scope: Scope, doc: &'static str) -> Switch {
    Switch { name, kind, scope, doc }
}

use Kind::{Flag, Value};
// `Debug` as a bare name would shadow the derive macro; the rows say `Dbg`.
use Scope::{Ablation, Ci, Debug as Dbg, Gate, Harness, Instrument, Route, Runtime, Tool, Trap};

/// Every `ALMIDE_*` switch the tree reads. Sorted by name; the gate proves the
/// order and the completeness.
pub const SWITCHES: &[Switch] = &[
    sw("ALMIDE_ABORT_SITE", Value, Runtime, "the testing.assert_aborts site a native test child runs (ADR-0029): set by the parent when it re-executes the test binary; never set by hand"),
    sw("ALMIDE_ALLOC_COUNT", Flag, Instrument, "build the native program with a counting allocator that prints `__ALMD_ALLOC allocs=N deallocs=N reallocs=N peak=N` on stderr when `__almide_main` returns (the native borrow oracle's allocation lane, tests/native_borrow_oracle_test.rs)"),
    sw("ALMIDE_BANG_RETURN", Flag, Ablation, "turn OFF the per-position `!` desugars of the v1 lowering so every `!` reaches the bind-position rule or walls loudly (the decline-matrix probe)"),
    sw("ALMIDE_BASELINE_BIN", Value, Harness, "a compiler from before the sockets route: tests/net_wasm_default_route_test.rs byte-compares a socket-free program's preview 1 module against it"),
    sw("ALMIDE_BENCH_DIR", Value, Harness, "the fixture directory of the structural leg's perf probe (default `crates/almide-wasm/tests/perf`)"),
    sw("ALMIDE_BENCH_MAIN_NS", Value, Harness, "the file `almide bench` points a benched native binary at: the spliced `main` timer writes its elapsed nanoseconds there (#2980, the main-only boundary)"),
    sw("ALMIDE_BIN", Value, Harness, "path of the `almide` binary the test harnesses, scripts and workflows drive (default: `target/release/almide`, then PATH)"),
    sw("ALMIDE_BORROW_OWN_ALL", Flag, Ablation,"make BorrowInsertion own every borrow-eligible param, as before inference existed — the ablation the ownership certifier's C4 sensitivity test drives, and the borrow-inference perf knob"),
    sw("ALMIDE_BOUNDED_DEBUG", Flag, Dbg, "print why a bounded-loop bind declined (v1 lowering)"),
    sw("ALMIDE_BUILD_PROVENANCE", Value, Ci, "read by `build.rs` at BUILD time: `release` makes `almide --version` say `(release)`, anything else (including unset) says `(dev)`. Set only by `.github/workflows/release.yml`, the one thing that builds from a tag, so a binary claiming to be a release had to come from there (#2384)"),
    sw("ALMIDE_BUILD_SHA", Value, Ci, "read by `build.rs` at BUILD time: the commit `almide --version` names beside the build kind, truncated to 9 characters. Passed in by `make install` and the release workflow rather than read from git in the build script, which would rebuild the root crate after every commit (#2384)"),
    sw("ALMIDE_CACHE_MAX_BYTES", Value, Tool, "the size bound of each native build cache under the private per-user cache base — the `almide test` worker cache (`<cache base>/test/native`, least recently used worker dirs emptied first) and a build scratch dir's per-program binaries and objects (`<cache base>/run`): `4G` (default), `512M`, a byte count, or `0`/`off` for no bound (#2608)"),
    sw("ALMIDE_CAPTURE_MOVE_OFF", Flag, Ablation, "make CaptureClone clone every capture again, as before #2231, instead of moving a value whose sole user is the closure — the ablation the ownership certifier's sensitivity test drives"),
    sw("ALMIDE_CERTIFY_OWNERSHIP", Value, Dbg, "run the native ownership certifier after the pass pipeline (#2231): `report` prints every violation, `fail` aborts the build on one, `off` skips it; unset = `fail` in a debug build, `off` in a release build"),
    sw("ALMIDE_CI_BASE", Value, Harness, "the commit a sliced CI run diffs HEAD against to find the change's own files (a PR's base sha, a merge group's base_sha): every fixture the change touches joins the `ALMIDE_CI_SLICE` slice; scripts/ci-slice-prepare.sh resolves it into `ALMIDE_CI_TOUCHED`"),
    sw("ALMIDE_CI_SEED", Value, Harness, "the commit sha whose first 7 hex digits rotate the `ALMIDE_CI_SLICE` residue class, so consecutive commits judge different slices (CI passes `github.sha`); unset = offset 0"),
    sw("ALMIDE_CI_SLICE", Value, Harness, "`k` > 1 makes every corpus-iterating test and script judge a commit-rotated 1-in-k slice of its fixtures plus the ones the change touches, skip its whole-corpus staleness / completeness checks and never rewrite a ledger (crates/almide-corpus/src/ci_slice.rs, scripts/lib/ci-slice.sh); CI sets it on PRs and merge groups whose base is not main; unset or 1 = the full run, unchanged"),
    sw("ALMIDE_CI_TOUCHED", Value, Harness, "a file listing the repo-relative paths the change touches, one per line (written by scripts/ci-slice-prepare.sh); read instead of running `git diff` against `ALMIDE_CI_BASE`"),
    sw("ALMIDE_COMPILER_STACK", Value, Tool, "stack size in bytes of the compiler driver thread (default 256 MiB); a deep input that overflows it is the regression test's subject"),
    sw("ALMIDE_COMPONENT_ADAPTER", Flag, Route, "route `--component` through the preview1 adapter instead of the direct component emission"),
    sw("ALMIDE_COMPONENT_P3", Flag, Route, "emit a WASI 0.3 component (stdio over component-model streams, the async canonical ABI) under `--component` (a program whose op set names a tcp / udp / name-lookup op or an http client op builds as this component without the switch, since preview 1 has neither sockets nor http); runs on a stock wasmtime 46+ with no feature flag (`wasmtime run app.wasm`, `-S http` for an http client — ADR-0023 step 1)"),
    sw("ALMIDE_CONTROL_ADMIT_CODEC_AT_INPUT", Flag, Ablation, "make an `@input_sink` parameter (`http.decode_json[T]`) admit a type that is also `Encode` (a `Codec` type) instead of E110: the negative control of the row-22 input-type gate (tests/input_sink_test.rs), whose over-post cell must flip from E110 to `is_admin=true`; never set otherwise"),
    sw("ALMIDE_CONTROL_ADMIT_HAND_DECODE", Flag, Ablation, "make the request-decode flow gate (E110's flow half, #4232) admit request data decoded by hand into a type that is also sent out (`User.decode(json.parse(http.body(req))!)` into a `Codec` type): the negative control of tests/input_sink_test.rs, whose hand-decode program must flip from E110 to `is_admin=true`; never set otherwise"),
    sw("ALMIDE_CONTROL_BIN", Value, Harness, "an `almide` binary the security route tests (`tests/effect_value_laundering_test.rs`, `proc_category_test.rs`, `permissions_routes_test.rs`) run INSTEAD of the one under test — the negative control: a build without the check fails their assertions (#4151, #4155)"),
    sw("ALMIDE_CONTROL_IGNORE_SKIP_DECODE", Flag, Ablation, "make the Codec derive read a `@skip_decode` field from input again: the negative control of the #4108 field-skip matrix gate (tests/codec_field_skip_test.rs), which must flip its `admin=false` cell; never set otherwise"),
    sw("ALMIDE_CONTROL_NO_TYPE_SHARING", Flag, Ablation, "make every clone of a type copy its whole tree instead of sharing its element lists (ADR-0030 D5): the negative control of the type-sharing gate (tests/compile_budget_test.rs), whose doubling chain with the type-size budget lifted must then build exponentially many type lists; never set otherwise"),
    sw("ALMIDE_CORPUS_FILTER", Value, Harness, "substring filter over the fixture paths the 3-way oracle test evaluates"),
    sw("ALMIDE_CORPUS_SHARD", Value, Harness, "`k/N` (1-based) walks the k-th modulo slice of the SORTED spec/wasm_cross corpus in the six corpus giants (#2381), read after the sort; `merge/N` reads the N shards' partials from `ALMIDE_CORPUS_SHARD_DIR` and judges the whole-corpus ceilings and the name-keyed bridge ledger; unset = the unsharded gate"),
    sw("ALMIDE_CORPUS_SHARD_DIR", Value, Harness, "directory where a sharded corpus gate writes its walked-fixture list and its partial counts / bridge names, and where `merge/N` reads them; unset = a local slice that writes nothing"),
    sw("ALMIDE_CORPUS_WEIGHTS_DIR", Value, Harness, "directory where a corpus gate records the wall it measured per fixture (`weights/<column>.<gate>[.<k>-of-<N>].txt`, `stem<TAB>ms`) for scripts/gen-corpus-weights.sh to render into proofs/corpus-weights.txt, the table the balanced `k/N` slices read (#2457); CI points it at the shard-partials dir so the committed table is rendered from the runner's own ratios (#2502); unset = nothing recorded"),
    sw("ALMIDE_COVERAGE_CONDITION", Value, Ci, "the coverage ratchet's condition tag (which baseline row a push is judged against)"),
    sw("ALMIDE_COVERAGE_NATIVE_LEG", Value, Ci, "`1` makes proofs/coverage.sh also run `almide test spec/ --target rust`, the native codegen workload (#3195); defaults to ALMIDE_COVERAGE_CONDITION"),
    sw("ALMIDE_CWD", Value, Runtime, "the writer's working directory, set by `almide run` for the wasm host so relative fs paths resolve as on native (C-137); never set by hand"),
    sw("ALMIDE_DBG_ANF", Flag, Dbg, "print why a lambda lift or statement inline declined (v1 lowering)"),
    sw("ALMIDE_DBG_BANG", Flag, Dbg, "print the `!` unwrap decisions of the v1 bind lowering"),
    sw("ALMIDE_DBG_BORROW", Value, Dbg, "dump every native borrow-inference signature key containing the value, per fixed-point iteration, and the keys each call site consults"),
    sw("ALMIDE_DBG_CELLS", Flag, Dbg, "print the captured / mutated / celled variable sets (v1 lowering)"),
    sw("ALMIDE_DBG_CONTLIFT", Flag, Dbg, "print why a poison-oracle continuation lift rolled back (v1 lowering)"),
    sw("ALMIDE_DBG_DESUGAR_FN", Value, Dbg, "print the fully desugared body of the fn named by the value (v1 lowering; was `DBG_DESUGAR_FN` before #2205)"),
    sw("ALMIDE_DBG_DESUGAR_RAW", Flag, Dbg, "with `ALMIDE_DBG_DESUGAR_FN`, print the raw pre-desugar body too (was `DBG_DESUGAR_RAW`)"),
    sw("ALMIDE_DBG_ELEM", Flag, Dbg, "print why a list-literal Block element declined (v1 lowering)"),
    sw("ALMIDE_DBG_FAN", Flag, Dbg, "print the fan lowering's prefetch, pattern and instance-parallel decisions (structural leg and embedded host)"),
    sw("ALMIDE_DBG_FAN_ESTIMATE_NS", Value, Ablation, "plan every `fan` offer of the embedded wasm host that has a measurement from the value (ns per element) instead of what the previous offer measured: the test hook that pins the cost model's verdict on a known cost whatever the machine's speed (tests/wasm_fan_par_test.rs, #4910); never set otherwise"),
    sw("ALMIDE_DBG_GINIT", Flag, Dbg, "print the eager top-let init runner's admission set and why an extended runner declined (v1 lowering, C-007)"),
    sw("ALMIDE_DBG_INOUT", Flag, Dbg, "print why a `mut` param keeps the move-mode convention instead of the in-out lend (native v1)"),
    sw("ALMIDE_DBG_LINK", Flag, Dbg, "dump the wasm link demand set and what each key resolves to"),
    sw("ALMIDE_DBG_LOWER_FN", Value, Dbg, "print the fully desugared body the v1 lowering actually lowers, for the fn named by the value (was `DBG_LOWER_FN`)"),
    sw("ALMIDE_DBG_NESTED_MATCH", Flag, Dbg, "print why a nested-match chain was refused (v1 lowering)"),
    sw("ALMIDE_DBG_QQ", Flag, Dbg, "print which path lowered each `??` (match-first vs route fallback, v1 lowering)"),
    sw("ALMIDE_DBG_ROUTER", Flag, Dbg, "print a stdlib call name refused for its registered signature, with the mismatch and the argument types (v1 lowering)"),
    sw("ALMIDE_DBG_TCO", Flag, Dbg, "print the tail-call-to-loop admission decisions (v1 lowering)"),
    sw("ALMIDE_DBG_TRAP", Flag, Dbg, "print the wasm trap's backtrace and host state when the embedded host catches one"),
    sw("ALMIDE_DBG_WHILE", Flag, Dbg, "print the while-loop lowering decisions (v1 lowering)"),
    sw("ALMIDE_DEBUG_CALL_OPS", Flag, Harness, "print the call ops of every lowered fn (the classify_corpus example)"),
    sw("ALMIDE_DEBUG_EFFECTS", Flag, Dbg, "print the effect inference pass's per-function results (native codegen)"),
    sw("ALMIDE_DEBUG_MIR_OPS", Flag, Harness, "print every MIR op with its index (the classify_corpus example — the certificate-bisection instrument)"),
    sw("ALMIDE_DEBUG_STD_SPLIT", Flag, Dbg, "say why a `--release` native build links with the plain fat-LTO profile instead of the backtrace split (#4459): the missing tool, the moved std symbol, the probe whose panic output differed"),
    sw("ALMIDE_DECISION_SITES_TSV", Value, Harness, "a file the decision-site detector (tests/decision_sites_test.rs) writes its found keys to, `key<TAB>item<TAB>owner`, for the Almide judge `tools/almide-gates decision-sites`; unset = nothing written"),
    sw("ALMIDE_DEFAULTS_DEBUG", Flag, Dbg, "print the record-default resolution when no default keys were found (native codegen)"),
    sw("ALMIDE_DEPS_CACHE_ONLY", Flag, Tool, "resolve dependencies only from what is already on disk: a dependency not in the cache is an error, nothing is cloned and `almide.lock` is never written. Set by `almide mcp` on every tool child (#4179)"),
    sw("ALMIDE_DISABLE_OPT", Flag, Ablation, "run the optimiser pipeline with every optional pass off (ablation; the always-on enabler passes still run)"),
    sw("ALMIDE_DUMP_IR", Value, Dbg, "dump the IR after the named passes (comma-separated, or `all`) on the native pipeline, and the post-chain body of every fn whose name contains the value on the v1 pipeline"),
    sw("ALMIDE_DUMP_MIR", Flag, Dbg, "print every lowered fn's op stream before the native render runs"),
    sw("ALMIDE_DUMP_VERIFY", Flag, Dbg, "print the native render's verification transcript"),
    sw("ALMIDE_DUMP_WMIR", Value, Dbg, "print the lowered wasm-leg op stream of every fn whose name contains the value"),
    sw("ALMIDE_DWARF_FIXTURES", Value, Harness, "the DWARF line-table span-resolution measurement (`crates/almide-wasm/tests/dwarf_lines.rs`, ignored test): the `.almd` files to measure, comma-separated (#1315)"),
    sw("ALMIDE_ENFORCE_PERMISSIONS", Flag, Tool, "refuse a project whose almide.toml writes no `[permissions]` table, as the next release does, where this release warns with the table to write (ADR-0041 review answer 7); it only makes the build stricter"),
    sw("ALMIDE_EXPECT_BASELINE", Flag, Harness, "make tests/net_wasm_default_route_test.rs fail instead of skipping the byte comparison when ALMIDE_BASELINE_BIN is unset"),
    sw("ALMIDE_EXPECT_TOOLS", Flag, Harness, "make a harness test FAIL instead of skipping when an external tool (wasmtime, wasm-tools) is missing; CI sets it"),
    sw("ALMIDE_F32_SWEEP_N", Value, Harness, "how many xorshift32 bit patterns the Float32 printer sweep prints (`${x}` and `float32.to_string`) and compares with Rust f32 Display on each leg (default 100000; tests/float32_to_string_cross_target_test.rs)"),
    sw("ALMIDE_FAKE_RUSTC_VERSION", Value, Harness, "the version a fake `rustc` reports in tests/rustc_floor_test.rs, which forwards every other invocation to `ALMIDE_REAL_RUSTC` (the rustc-floor refusal's probe)"),
    sw("ALMIDE_FALLBACK_NAMES", Flag, Tool, "make `almide test` print one `FALLBACK <file>` line per file the wasm leg did not pass — the wasm coverage ratchet's data feed"),
    sw("ALMIDE_FAN_COST_OFF", Flag, Ablation, "go parallel on every `fan` offer the cost model (#3341) would keep sequential — the pre-#3341 behaviour, on both legs (native threads and the embedded wasm host's instances); the ablation the crossover measurement and the parallel-path tests use"),
    sw("ALMIDE_FAN_PAR_OFF", Flag, Ablation, "keep `fan` chunk maps off the structural leg's instance-parallel offer (#3003): every chunk runs sequentially in the run's own instance"),
    sw("ALMIDE_FAN_SEQUENTIAL", Flag, Runtime, "run `fan.*` sequentially in the native runtime, and build a `--host js` fan over async hooks with one suspension per element instead of the overlap protocol (#3383) — a determinism lever for measurement; the observable result is the same by contract"),
    sw("ALMIDE_FAN_THREADS", Value, Runtime, "cap the worker count of `fan`'s parallel maps on both legs — native threads and the embedded wasm host's chunk instances (#3003; a measurement lever for thread-scaling curves, the observable result is the same by contract; default: available parallelism)"),
    sw("ALMIDE_FLAGS_BIN", Value, Tool, "the compiler research/benchmark/perf/bench.py asks for the native `--release` rustflags (`almide build --print-release-rustflags`) when the measured one predates that flag (#3883); it must share the measured build's release flags; unset asks the measured compiler"),
    sw("ALMIDE_FLOAT_SWEEP_N", Value, Harness, "how many xorshift64 bit patterns the float printer sweep prints and compares with Rust `format!` on each leg (default 100000; tests/float_to_string_cross_target_test.rs)"),
    sw("ALMIDE_FMOD_SWEEP_N", Value, Harness, "how many xorshift64 bit-pattern pairs the float `%` sweep compares with Rust `%` on each leg, as Float and as Float32 (default 20000; tests/float_fmod_cross_target_test.rs)"),
    sw("ALMIDE_FN_ESCAPE_OFF", Flag, Ablation, "make BorrowInsertion borrow EVERY fn-typed param as `&dyn Fn`, escaping or not (#2288) — the ablation the ownership certifier's C5 sensitivity test drives"),
    sw("ALMIDE_FORCE_METER_CODEGEN", Flag, Route, "build a metered (fan.bounded / fan.min / fan.timeout) native program through the standard codegen with its own deterministic meter, even when the whole program renders on v1 or its regions splice — the differential that holds the codegen meter to the v1 render (#3673)"),
    sw("ALMIDE_FORCE_METER_SPLICE", Flag, Route, "build a metered (fan.bounded / fan.min / fan.timeout) native program through the standard codegen with the v1-rendered regions linked in, even when the whole program renders on v1 — the differential that holds the two routes' spends equal (#3669)"),
    sw("ALMIDE_FUEL_PROBE", Flag, Route,"insert fuel charges into the native render (the charge probe); `almide run --time-report` sets it internally. Native-only: the wasm leg carries no charge trace (#2752)"),
    sw("ALMIDE_FUZZ_BASE", Value, Harness, "the first seed of the differential fuzz's fixed seed range (default 0)"),
    sw("ALMIDE_FUZZ_HOST_ORACLE", Flag, Harness, "run the differential fuzz in host-oracle mode (arm selection is deterministic per seed and mode)"),
    sw("ALMIDE_FUZZ_ITERS", Value, Harness, "how many seeds the differential fuzz's fixed range covers (default 200)"),
    sw("ALMIDE_GPU_REQUIRED", Flag, Harness, "fail the GPU leg's parity tests when no wgpu adapter is found instead of printing SKIP (#4236; the `gpu-parity` CI job sets it over lavapipe; crates/almide-gpu-run/tests/int_map_parity.rs)"),
    sw("ALMIDE_HEAP_TRACE", Flag, Dbg, "print the interpreter's heap-block allocations and frees"),
    sw("ALMIDE_HTTP_MAX_RESPONSE_BYTES", Value, Runtime, "the http client's cap on a buffered response in bytes, read by the compiled program (default 1 GiB; 0 = no cap, #2825)"),
    sw("ALMIDE_HTTP_TIMEOUT_SECS", Value, Runtime, "the http client's connect and read timeout in seconds, read by the compiled program (default 30; 0 = none)"),
    sw("ALMIDE_INLINE_OFF", Flag, Ablation, "turn the structural leg's small scalar-fn inliner off (#2980): every call kept, for an A/B"),
    sw("ALMIDE_INSTALL", Value, Tool, "the directory `almide tool install` installs binaries into (overrides the default `~/.local/bin`)"),
    sw("ALMIDE_INTERP_SWEEP_THREADS", Value, Harness, "interp sweep thread count; 1 = serial (#2381)"),
    sw("ALMIDE_IR_FAULT", Value, Route, "inject an IR violation after the named optimiser pass, so the per-pass verifier can be watched turning red in the release binary (a release build honours it only with `--allow-switch ALMIDE_IR_FAULT`, #4129)"),
    sw("ALMIDE_KEEP_BUNDLED_FNS", Flag, Ablation, "keep every function of a loaded bundled stdlib module instead of only the ones the program reaches (#4328) — the A/B switch for the reach pruning"),
    sw("ALMIDE_KEEP_SCRATCH", Flag, Tool, "keep the `almide test` scratch build directory instead of deleting it"),
    sw("ALMIDE_LINK_ALL_SELF_HOST", Flag, Instrument, "link EVERY registered self-host body into a structural wasm build (src/wasm_leg.rs `link_self_host`), so the emitter lowers them all — the census of what any program could link (#4005, with `ALMIDE_PRIM_SHAPE_LOG`); the program's reachability still prunes what ships"),
    sw("ALMIDE_LIN_DEBUG", Flag, Dbg, "print the linear prover's contract rounds: each table function's result, its call sites' arguments and facts, and the inferred preconditions (crates/almide-lin-prove, #4005 A4)"),
    sw("ALMIDE_LIN_PIVOTS", Value, Tool, "the linear prover's simplex-pivot budget per module (default 2000000): past it the bodies left unproven stay in the counted class; it changes which certificate is written, never what a program computes (#4005 A4)"),
    sw("ALMIDE_LSP_TRACE", Flag, Dbg, "print every LSP request and response the language server handles"),
    sw("ALMIDE_MANIFEST_TREE_CHECK", Value, Ci, "the parity-manifest generators' stale-tree refusal (#2405, scripts/lib/oracle-header.sh): `strict` (default) refuses an ORACLE that is not `<Cargo.toml version> (dev…)`, is stamped with a commit other than HEAD, or is unstamped and older than the sources; a worktree behind its upstream; and an untracked spec/ fixture. `gate` keeps only the untracked-fixture check (scripts/check-parity-goldens.sh vouches for CI's artifact). `off` is the deliberate override"),
    sw("ALMIDE_MIGRATE_PRECEDENCE_WRITE", Flag, Harness, "rewrite every tracked `.almd` whose `??` reads differently since dialect 16 with `almide fix`'s migration instead of failing (#4531, tests/precedence_regroup_corpus_test.rs)"),
    sw("ALMIDE_MONO_DEBUG", Flag, Dbg, "print the monomorphisation discovery and instantiation decisions"),
    sw("ALMIDE_MP_PROBE", Flag, Dbg, "print the mut-param analysis decisions (IR)"),
    sw("ALMIDE_MUTATION_BASE", Value, Ci, "the base ref the mutation gate diffs against"),
    sw("ALMIDE_MUTATION_BUDGET_SECS", Value, Ci, "the mutation gate's time budget in seconds: past it no new mutant starts and the rest are named as deferred (0 / unset = none)"),
    sw("ALMIDE_MUTATION_SCOPE", Value, Ci, "which mutation set the mutation gate runs"),
    sw("ALMIDE_MUTATION_SHARD", Value, Ci, "this job's shard index of the mutation gate"),
    sw("ALMIDE_MUTATION_SHARDS", Value, Ci, "how many shards the mutation gate is split into"),
    sw("ALMIDE_NAMES_DEBUG", Flag, Dbg, "print the native name-verification map and its scoped shadowing decisions"),
    sw("ALMIDE_NATIVE_DRILL_COND_I64", Flag, Ablation, "make the certified native render keep every comparison an i64 0/1 tested with `!= 0`, never a branch-only `bool` — the negative control of the branch-only comparison render in scripts/check-native-v1-perf-small.sh (recursion_depth_within_limits)"),
    sw("ALMIDE_NATIVE_DRILL_FORCE_MOVES", Flag, Ablation, "make the certified native render move every copy whose source it does not already know is dead, ignoring the MIR liveness verdict — the negative control of the copy-to-move liveness rule (#4006)"),
    sw("ALMIDE_NATIVE_DRILL_NO_MOVES", Flag, Ablation, "make the certified native render keep every copy it would elide (no in-place `list.push`, a clone for each last-use Dup/SetLocal) — the negative control of scripts/check-native-v1-perf.sh (#4006)"),
    sw("ALMIDE_NATIVE_WALL_LOG", Value, Tool, "a file each verified native render wall appends one `wall<TAB>route<TAB>source-hash<TAB>reason<TAB>caller` line to (#4006): how scripts/check-native-walls.sh --cli-log counts the walls of the programs the CLI test files build"),
    sw("ALMIDE_NO_AVAIL_CHECK", Flag, Gate, "bypass the E081 stdlib availability check (the measurement escape the availability probe builds through)"),
    sw("ALMIDE_NO_RTLIB", Flag, Route, "build the native runtime inline instead of linking the prebuilt runtime crate (the self-contained cargo path; `almide test` sets it for the harness build)"),
    sw("ALMIDE_NO_VERIFIED_OK", Flag, Gate, "re-enable the retired `--no-verified` legs (the v0 fallback) instead of refusing the flag"),
    sw("ALMIDE_OMEGA", Value, Route, "the baked ω ordinal for deterministic wall-deadline replay: the artifact cuts at the n-th wall check without reading the clock (`-1` / unset = live)"),
    sw("ALMIDE_OMEGA_RECORD", Flag, Route, "make the native artifact print `__ALMD_OMEGA <ord>` at each region exit whose deadline fired (record on native, replay anywhere)"),
    sw("ALMIDE_ONLY_PASS", Value, Ablation, "run the optimiser with ONLY the named optional pass (plus the always-on enablers); an unknown name is a hard error"),
    sw("ALMIDE_ORACLE_KEEP", Flag, Harness, "keep the programs the native borrow-mode oracle generates (tests/native_borrow_oracle_test.rs) instead of deleting them after the run"),
    sw("ALMIDE_ORG_DIR", Value, Ci, "the checkout directory of the org repos the cross-repo verification scripts walk"),
    sw("ALMIDE_P3_HTTP_STOP", Value, Ablation, "make the p3 http shim answer its static error right after stage N of the request build (1..=5), to localise a hang"),
    sw("ALMIDE_PASS_EDGES", Value, Harness, "extra `A<B` pass-order edges (comma-separated) the shuffle honours — the bisection instrument that names the pair a shuffle divergence needs declared"),
    sw("ALMIDE_PRIM_SHAPE_LOG", Value, Dbg, "append the address shape of every self-host `prim` load and store the structural wasm emitter lowers or declines to the file named by the value (crates/almide-wasm/src/prim_shape.rs, #4005)"),
    sw("ALMIDE_PROBE_DUMP", Value, Harness, "the path the heap probe writes its emitted wasm to"),
    sw("ALMIDE_PROBE_IR", Value, Harness, "the path the heap probe writes its lowered IR to"),
    sw("ALMIDE_PROBE_OUT", Value, Harness, "the file a charge-probed native program writes its `__ALMD_PROBE` meter line to; `almide run --time-report` sets it to a fresh temp path so the program's own stderr is never read as the reading (#3489). Unset = the line goes to stderr"),
    sw("ALMIDE_PROBE_SRC", Value, Harness, "the source file the heap probe compiles (unset = the probe is skipped)"),
    sw("ALMIDE_PROFILE", Flag, Dbg, "print per-pass and per-phase timings of the native pipeline"),
    sw("ALMIDE_REAL_RUSTC", Value, Harness, "the real `rustc` the fake one in tests/rustc_floor_test.rs runs for anything but `--version`"),
    sw("ALMIDE_REGION_DEBUG", Flag, Dbg, "print the region-window pass's decisions (native and structural leg)"),
    sw("ALMIDE_REGION_OFF", Flag, Ablation, "turn the region-window allocation pass off (native and structural leg)"),
    sw("ALMIDE_REGION_TRAP_STALE", Flag, Trap, "arm the native region prelude's stale-reference trap (#2200)"),
    sw("ALMIDE_RELEASE_STD_UNSPLIT", Flag, Ablation, "link a `--release` native build with std's backtrace printer inside the fat-LTO module, as before #4459, instead of the precompiled split sysroot + object: the negative control of scripts/check-release-build-time.sh and the A/B switch of the perf rows"),
    sw("ALMIDE_REPO", Value, Ci, "the repository slug a release script targets"),
    sw("ALMIDE_RUN_PROJECT_DIR", Value, Tool, "the scratch dir `almide run` / `almide build` compile native binaries in, instead of `<temp>/almide-run` (the content-keyed binary cache, its cargo target, its rustc incremental sessions); `almide clean` empties it"),
    sw("ALMIDE_SCOPED_CLOSURE_OFF", Flag, Ablation, "make BorrowInsertion treat every `let`-bound closure as a closure value, never as a non-escaping scope (#3455) — its captures are owned again, as before the scope rule"),
    sw("ALMIDE_SELF_INLINE_OFF", Flag, Ablation, "turn OFF the native legs' one-level self-recursive inlining (`almide_ir::self_inline`, #4456), so a pure scalar recursion gets the accumulator loop again: the ablation leg of the fib row in scripts/check-perf-ratio.sh"),
    sw("ALMIDE_SELF_PEEL_OFF", Flag, Ablation, "turn OFF the wasm legs' one-level inlining of an accumulator loop's own call (`almide_ir::self_peel`), so a binary recursion keeps the plain accumulator loop: the ablation leg of the peeled/unpeeled differential"),
    sw("ALMIDE_SEMLAW_CASES", Value, Harness, "how many cases the semantic-laws property test draws"),
    sw("ALMIDE_SHUFFLE_PASSES", Value, Gate, "run the native passes in the seeded random order the declared dependency edges permit — a pass-dependency probe: the emitted Rust must not change (#2186)"),
    sw("ALMIDE_SIZE_ALONE", Value, Harness, "the one fixture a child process of the size ratchet measures alone, for its isolation check (#2309); the ratchet sets it on the processes it spawns"),
    sw("ALMIDE_SIZE_PRESSURE", Value, Harness, "the allocation pressure (`plain` / `quarantine` / `ballast`) a size-ratchet child builds its one fixture under, for the determinism check (#3143); the ratchet sets it on the processes it spawns"),
    sw("ALMIDE_SKIP_PASS", Value, Ablation, "skip the named optional passes (comma-separated) — a pass-dependency probe: output must not change"),
    sw("ALMIDE_SKIP_VERSION_CHECK", Flag, Gate, "skip the project's `almide` version requirement check"),
    sw("ALMIDE_STDLIB_COVERAGE_PROBE", Value, Harness, "the one program (its repo-relative path) tests/stdlib_test_coverage_test.rs measures, for probing a single fixture"),
    sw("ALMIDE_STDLIB_COVERAGE_REPORT", Value, Harness, "where tests/stdlib_test_coverage_test.rs writes its per-function coverage table (scripts/check-stdlib-test-coverage.sh)"),
    sw("ALMIDE_STREAM_FUSION_OFF", Flag, Ablation, "turn the stream-fusion pass off"),
    sw("ALMIDE_SURVIVE_OVERLAY", Value, Harness, "RETIRED (#4129): no longer read. `almide apply` hands its overlay to a child run as `--survive-overlay` / `--survive-overlay-text` arguments, so an environment cannot make the compiler read other text than the disk file; kept registered so the regression test can set it and watch nothing change"),
    sw("ALMIDE_SURVIVE_OVERLAY_TEXT", Value, Harness, "RETIRED (#4129) with `ALMIDE_SURVIVE_OVERLAY`: no longer read"),
    sw("ALMIDE_TCO_DEBUG", Flag, Dbg, "print the native tail-call loop rewrite decisions"),
    sw("ALMIDE_TEST_ABORT_PROBE", Flag, Runtime, "marks a native testing.assert_aborts child (ADR-0029) so `panic` takes the C-219 abort path there; set by the parent, never by hand"),
    sw("ALMIDE_TEST_LAX_WASM", Flag, Gate, "let the default `almide test` lane (wasm first, native fallback) PASS a file whose wasm leg diverged — trapped where the native re-run passed; without it a diverged leg fails the run"),
    sw("ALMIDE_TEST_LEDGER", Value, Runtime, "the completion-ledger file a native `almide test` binary appends each finished test's name to (#4255): set by the runner, never by hand"),
    sw("ALMIDE_TEST_MODULE", Value, Runtime, "the prefix a test file's tests carry in the native test run's one binary (#4441), so a testing.assert_aborts child finds its entry: set by the runner, never by hand"),
    sw("ALMIDE_TEST_SIGNALLED_CALL_URL", Value, Harness, "the loopback URL that turns the almide-rt-core http test's re-run of itself into the signalled-call child (#3857): it spawns a missing command while a call waits on that URL; set by the parent test, never by hand"),
    sw("ALMIDE_TEST_VERBOSE", Flag, Tool, "show the full cargo / rustc output of the `almide test` harness build"),
    sw("ALMIDE_TEST_WASM_RUNNER", Value, Tool, "`wasmtime` runs the wasm leg of `almide test` on the `wasmtime` CLI (the stock `to_wasi` artifact) instead of the embedded host every `almide` binary carries (#3046) — the comparison route; unset is the embedded host"),
    sw("ALMIDE_TIME_PHASES", Flag, Dbg, "print the wall-clock time of each `almide run` phase"),
    sw("ALMIDE_TMPDBG", Flag, Dbg, "print the temporary-drop decisions of the v1 lowering"),
    sw("ALMIDE_TOPLET_DEBUG", Flag, Dbg, "print the cross-module top-let type writes and reads of the checker"),
    sw("ALMIDE_TRACE_PASSES", Flag, Dbg, "name each optimiser pass BEFORE it runs, so a pass that never returns is identifiable"),
    sw("ALMIDE_UPDATE_ALLOC", Flag, Harness, "regenerate the structural leg's allocation baseline"),
    sw("ALMIDE_UPDATE_DECISION_SITES", Flag, Harness, "rewrite each decision-site row's `keys` to what the detector finds, append every unowned site as an UNCLASSIFIED row and every unmapped CLI route as `unknown` (tests/decision_sites_test.rs); the test still fails until those are classified"),
    sw("ALMIDE_UPDATE_DUMPS", Flag, Harness, "regenerate the structural leg's section-dump goldens"),
    sw("ALMIDE_UPDATE_GAUNTLET", Flag, Harness, "regenerate the gauntlet manifest"),
    sw("ALMIDE_UPDATE_INSPECTION", Flag, Harness, "add the missing rows to the stdlib inspection ledger and reset the stale ones"),
    sw("ALMIDE_UPDATE_INTERP_LEDGER", Flag, Harness, "regenerate the interpreter abstain and bridge-fallback ledgers"),
    sw("ALMIDE_UPDATE_NAME_SITES", Flag, Harness, "remove stale rows from the name-keyed property ledger and append the new sites (each still needs its `why`)"),
    sw("ALMIDE_UPDATE_NATIVE_OWN", Flag, Harness, "regenerate the native result-ownership ledger"),
    sw("ALMIDE_UPDATE_NATIVE_VERIFIED_FLOOR", Flag, Harness, "regenerate proofs/native-verified-floor.txt, the spec/wasm_cross fixtures the verified native renderer covers (#4006, tests/native_verified_floor_test.rs)"),
    sw("ALMIDE_UPDATE_SIZES", Flag, Harness, "regenerate the structural leg's size baselines"),
    sw("ALMIDE_UPDATE_SIZE_LADDER", Flag, Harness, "regenerate the stdlib-linking size ladder ledger (#2141)"),
    sw("ALMIDE_UPDATE_SNAPSHOTS", Flag, Tool, "same as `almide test --update-snapshots`"),
    sw("ALMIDE_UPDATE_STDLIB_COVERAGE", Flag, Harness, "rewrite the stdlib test-coverage ledger's rows from the measured run"),
    sw("ALMIDE_UPDATE_SURFACE", Flag, Harness, "regenerate the exercised-surface golden"),
    sw("ALMIDE_UPDATE_WITNESS_FLOOR", Flag, Harness, "regenerate the certificate witness floor"),
    sw("ALMIDE_VALUE_FUSE_OFF", Flag, Ablation, "turn the Value fusion pass off (the directed JSON reader and the direct JSON writer)"),
    sw("ALMIDE_VERBOSE", Flag, Dbg, "same as `almide -v`: surface the native wall-and-fallback notes that a quiet run hides"),
    sw("ALMIDE_VERIFIED_DEBUG", Flag, Dbg, "name the wasm leg that rendered, and why the other declined (the route oracle)"),
    sw("ALMIDE_VERSION_LINE", Value, Ci, "NOT read from the environment at run time: `build.rs` EMITS it as `cargo:rustc-env`, and `src/main.rs` reads it with `env!` at compile time. It is the string `almide --version` prints — `<version> (<kind>[, <sha>])` — assembled from ALMIDE_BUILD_PROVENANCE and ALMIDE_BUILD_SHA (#2384)"),
    sw("ALMIDE_VERSION_PROBES", Value, Harness, "the file the fake `rustc` in tests/rustc_floor_test.rs appends one line to per `--version` / `-vV` probe, so the test can count how often one compiler process asks"),
    sw("ALMIDE_WALL_REASON", Flag, Dbg, "make `almide test` say WHICH stage of the wasm leg declined a fallback file, not just `v1 wall`"),
    sw("ALMIDE_WASM_ALLOC_COUNT", Flag, Instrument, "emit the structural wasm leg's allocation counters (#2407: five i64 globals `$alloc`/`$free`/a region restore bump, exported as `__alloc_count` / `__alloc_reused` / `__alloc_bytes` / `__free_count` / `__region_reclaimed`; `main` also releases its top-let globals before returning) and make `almide run --target wasm` print `__ALMD_WASM_ALLOC allocs=N reused=N bytes=N frees=N reclaimed=N live=N heap_end=N` on stderr after the run, `live` being the heap blocks never released; off, the module is byte-identical to a build without the switch (the wasm twin of `ALMIDE_ALLOC_COUNT`; the ledgers are crates/almide-wasm/tests/golden/alloc-count-baseline.txt and live-at-exit-baseline.txt)"),
    sw("ALMIDE_WASM_CANONICAL_ALLOC", Flag, Instrument, "emit the structural wasm leg's `$alloc` without its free-list paths, so every request bumps (the stdlib inspection meter's fixed allocator, owner ruling 2026-10-15): a measured bytes-moved series then depends on the program's requests alone, not on which freed blocks the heap holds, and is an upper bound of the shipped module's copies; off, the module is byte-identical to a build without the switch (crates/almide-wasm/src/canonical_alloc.rs)"),
    sw("ALMIDE_WASM_CHECKED_ALLOC", Flag, Instrument, "emit the structural wasm leg's `$free` poisoning a freed size-class block with 0xA5 and `$alloc` checking that poison before reusing the block, trapping on a write that landed while it was free (#4009: the wasm leg's use-after-free and stray-write detector; scripts/wasm-checked-alloc.sh runs the corpus under it); off, the module is byte-identical to a build without the switch (crates/almide-wasm/src/checked_alloc.rs)"),
    sw("ALMIDE_WASM_FREES", Flag, Ci, "the frees-churn gate's switch; its compiler reader retired with the v0 emitter (#782), the gate that still sets it is #2207's"),
    sw("ALMIDE_WASM_SKIP_STOCK_AUDIT", Flag, Route, "skip the stock-WASI host-op audit on `almide build --target wasm` (the emitter-frontier probe the parity, diff-fuzz and availability gates build under); named ALMIDE_WASM_STRUCTURAL until #2934"),
    sw("ALMIDE_WASM_WATCHDOG_SECS", Value, Harness, "the wall-time seconds the IN-PROCESS test runner's epoch watchdog (`run_wasm` / `run_wasm_with` / `run_wasm_capped` in almide-wasm-run) lets a module run before it traps with `interrupt` (default 30); `almide run --target wasm` and `almide bench --target wasm` arm no watchdog on any setting, as native has none (#2615)"),
    sw("ALMIDE_WITNESS_DUMP", Flag, Harness, "print every fixture's certificate witness in the witness-floor test"),
    sw("ALMIDE_WRITE_FUZZ_CORPUS", Flag, Harness, "write the generated fuzz programs to disk"),
];

/// The registered switch named `name`.
pub fn switch(name: &str) -> Option<&'static Switch> {
    SWITCHES.iter().find(|s| s.name == name)
}

/// The ONE boolean semantics: a set switch is OFF when its value is empty or
/// spells no — `0`, `false`, `off`, `no` (any case) — and ON otherwise.
pub fn is_on(value: &std::ffi::OsStr) -> bool {
    let v = value.to_string_lossy();
    let v = v.trim();
    !(v.is_empty() || v.eq_ignore_ascii_case("0") || v.eq_ignore_ascii_case("false")
        || v.eq_ignore_ascii_case("off") || v.eq_ignore_ascii_case("no"))
}

/// Is the flag `name` on? Registered names only — an unregistered name is a
/// programming error and panics, the roster being what makes the set
/// enumerable (`scripts/check-env-switches.sh` catches it before a build). A
/// route-forcing or gate-bypassing switch found ON is announced once on
/// stderr, so a verdict produced under it says so.
pub fn flag(name: &str) -> bool {
    let sw = registered(name);
    let on = std::env::var_os(name).is_some_and(|v| is_on(&v));
    if on && !honoured(sw) {
        return false;
    }
    if on {
        announce(sw);
    }
    on
}

/// Is the bundled-stdlib reach pruning switched off (`ALMIDE_KEEP_BUNDLED_FNS`,
/// #4328)? Every site that trims a bundled module or a self-host source to
/// what the program reaches asks HERE — the resolver's function pruning, the
/// reach walk's whitelist filter, and the wasm link's own pruning (#4458) —
/// so the whole-module leg (witness_floor) sees whole modules on every path.
pub fn keep_bundled_fns() -> bool {
    flag("ALMIDE_KEEP_BUNDLED_FNS")
}

/// The value of `name`, when set and non-empty. Registered names only; a
/// route/gate switch is announced like [`flag`].
pub fn var(name: &str) -> Option<String> {
    let sw = registered(name);
    let v = std::env::var(name).ok().filter(|v| !v.trim().is_empty())?;
    if !honoured(sw) {
        return None;
    }
    announce(sw);
    Some(v)
}

/// The switch lock (#4129). An environment the developer does not control (a
/// CI job's env, a repository's `.envrc`, a devcontainer, an editor task) must
/// not make a shipped compiler build something other than the reviewed source
/// or skip a check. So once [`lock`] runs — the release binary does it first
/// thing, and `--lock-switches` does it in any build — an INHERITED switch
/// whose scope [`Scope::changes_the_build`] is read as unset, unless the
/// command line names it with `--allow-switch NAME`. A switch the tool arms on
/// itself ([`arm`]) is its own decision and stays honoured.
static LOCK: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();

/// Switches the tool armed on itself (see [`arm`]).
static ARMED: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());

/// Lock the build-changing switches; `allowed` are the names the command line
/// opted into. An allowed name that is not a build-changing switch is an error
/// the caller reports (see [`check_allowed`]).
pub fn lock(allowed: Vec<String>) {
    let _ = LOCK.set(allowed);
}

/// Is the switch lock on?
pub fn locked() -> bool {
    LOCK.get().is_some()
}

/// The names `--allow-switch` let through the lock, when the lock is on: what
/// a child `almide` the tool spawns for itself must be started with, so the
/// child decides as its parent does (`almide mcp`'s tool children).
pub fn lock_allowances() -> Option<Vec<String>> {
    LOCK.get().cloned()
}

/// Does a binary whose `--version` line is `version_line` lock the switches
/// with no `--lock-switches` on the command line? Only the release workflow's
/// build says `(release` there (#2384), and that build locks by default
/// (#4129). The CLI decides with this and nothing else, so the unit test below
/// is the release-default engagement's check in every CI run; the release
/// workflow runs `scripts/check-release-switch-lock.sh` on the artifact itself.
pub fn lock_engaged_by_default(version_line: &str) -> bool {
    version_line.contains("(release")
}

/// Why `name` cannot be passed to `--allow-switch`, if it cannot.
pub fn check_allowed(name: &str) -> Result<(), String> {
    match switch(name) {
        None => Err(format!("`{name}` is not a registered switch (`almide switches` lists them)")),
        Some(sw) if !sw.scope.changes_the_build() => {
            Err(format!("`{name}` is a {} switch, which is honoured without `--allow-switch`", sw.scope.label()))
        }
        Some(_) => Ok(()),
    }
}

/// Set a switch on this process (and the children it spawns) as the TOOL's
/// own decision — `almide test` arming `ALMIDE_NO_RTLIB` for its harness
/// build, `--time-report` arming `ALMIDE_FUEL_PROBE`. Honoured under the lock.
///
/// # Safety
/// The caller upholds [`std::env::set_var`]'s contract: no other thread reads
/// or writes the environment concurrently.
pub unsafe fn arm(name: &'static str, value: &str) {
    registered(name);
    unsafe { std::env::set_var(name, value) };
    ARMED.lock().unwrap_or_else(|e| e.into_inner()).push(name);
}

/// The inherited build-changing switches that are on, whether or not the lock
/// would honour them — what `--profile critical` refuses outright.
pub fn inherited_build_switches() -> Vec<&'static str> {
    SWITCHES
        .iter()
        .filter(|sw| sw.scope.changes_the_build())
        .filter(|sw| was_inherited(sw.name) && !was_armed(sw.name))
        .filter(|sw| match sw.kind {
            Kind::Flag => std::env::var_os(sw.name).is_some_and(|v| is_on(&v)),
            Kind::Value => std::env::var_os(sw.name).is_some_and(|v| !v.to_string_lossy().trim().is_empty()),
        })
        .map(|sw| sw.name)
        .collect()
}

fn was_inherited(name: &str) -> bool {
    INHERITED.get().map_or(true, |names| names.iter().any(|n| n == name))
}

fn was_armed(name: &str) -> bool {
    ARMED.lock().unwrap_or_else(|e| e.into_inner()).contains(&name)
}

/// Does the lock let `sw` through? Says so once on stderr when it does not.
fn honoured(sw: &'static Switch) -> bool {
    let Some(allowed) = LOCK.get() else { return true };
    if !sw.scope.changes_the_build() || !was_inherited(sw.name) || was_armed(sw.name) {
        return true;
    }
    if allowed.iter().any(|a| a == sw.name) {
        return true;
    }
    static SAID: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if !said.contains(&sw.name) {
        said.push(sw.name);
        eprintln!(
            "[almide] {} is set but IGNORED: this compiler honours a {} switch from the environment only with `--allow-switch {}` (#4129)",
            sw.name,
            sw.scope.label(),
            sw.name
        );
    }
    false
}

fn registered(name: &str) -> &'static Switch {
    match switch(name) {
        Some(sw) => sw,
        None => panic!("`{name}` is not in almide_base::env::SWITCHES — register it before reading it"),
    }
}

/// The `ALMIDE_*` names the process INHERITED from its environment, recorded by
/// [`inherit`] at process start. A switch the tool sets on itself later
/// (`almide test` arms `ALMIDE_NO_RTLIB` for its harness build, `--time-report`
/// arms `ALMIDE_FUEL_PROBE`) is the tool's own decision, not a forced route the
/// log has to disclose — only an inherited one is announced.
static INHERITED: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();

/// Record which switches the process was started with. Call once, first thing
/// in `main`; a process that never calls it (a library consumer, a test)
/// announces every on switch instead.
pub fn inherit() {
    let names: Vec<String> = std::env::vars_os()
        .filter_map(|(k, _)| k.into_string().ok())
        .filter(|k| k.starts_with("ALMIDE_"))
        .collect();
    let _ = INHERITED.set(names);
}

/// The once-per-process stderr line for a Route / Gate switch that is on.
fn announce(sw: &'static Switch) {
    use std::sync::Mutex;
    static SAID: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    if !matches!(sw.scope, Scope::Route | Scope::Gate) {
        return;
    }
    if INHERITED.get().is_some_and(|names| !names.iter().any(|n| n == sw.name)) {
        return;
    }
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if said.contains(&sw.name) {
        return;
    }
    said.push(sw.name);
    eprintln!("[almide] {} is set: {}", sw.name, sw.doc);
}

impl Scope {
    /// Does a switch of this scope change what the compiler emits or which
    /// check runs? Those are the ones the switch lock (#4129) holds back.
    pub fn changes_the_build(self) -> bool {
        matches!(self, Scope::Route | Scope::Gate | Scope::Ablation | Scope::Trap | Scope::Instrument)
    }

    /// The scope's name in the tables.
    pub fn label(self) -> &'static str {
        match self {
            Scope::Route => "route",
            Scope::Gate => "gate",
            Scope::Ablation => "ablation",
            Scope::Trap => "trap",
            Scope::Instrument => "instrument",
            Scope::Debug => "debug",
            Scope::Tool => "tool",
            Scope::Runtime => "runtime",
            Scope::Harness => "harness",
            Scope::Ci => "ci",
        }
    }
}

impl Switch {
    /// `NAME` for a flag, `NAME=value` for a value switch.
    pub fn spelling(&self) -> String {
        match self.kind {
            Kind::Flag => self.name.to_string(),
            Kind::Value => format!("{}=value", self.name),
        }
    }
}

/// The docs table (`docs/specs/cli.md`'s generated block), one row per switch.
pub fn markdown_table() -> String {
    let mut out = String::from("| 変数 | 種別 | 説明 |\n|---|---|---|\n");
    for s in SWITCHES {
        out.push_str(&format!(
            "| `{}` | {} | {} |\n",
            s.spelling(),
            s.scope.label(),
            s.doc.replace('|', "\\|")
        ));
    }
    out
}

/// The `almide switches` listing: one line per switch, aligned.
pub fn plain_table() -> String {
    let width = SWITCHES.iter().map(|s| s.spelling().len()).max().unwrap_or(0);
    let mut out = String::new();
    for s in SWITCHES {
        out.push_str(&format!("{:<width$}  {:<8} {}\n", s.spelling(), s.scope.label(), s.doc));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_roster_is_sorted_and_unique() {
        for w in SWITCHES.windows(2) {
            assert!(w[0].name < w[1].name, "{} must come before {}", w[1].name, w[0].name);
        }
    }

    #[test]
    fn every_name_carries_the_prefix_and_a_doc() {
        for s in SWITCHES {
            assert!(s.name.starts_with("ALMIDE_"), "{}", s.name);
            assert!(!s.doc.is_empty(), "{} has no doc", s.name);
        }
    }

    #[test]
    fn a_release_version_line_engages_the_lock_and_a_dev_one_does_not() {
        assert!(lock_engaged_by_default("0.70.0 (release, 1a2b3c4d5)"));
        assert!(lock_engaged_by_default("0.70.0 (release)"));
        assert!(!lock_engaged_by_default("0.70.0 (dev, 1a2b3c4d5)"));
        assert!(!lock_engaged_by_default("0.70.0 (dev)"));
        assert!(!lock_engaged_by_default("0.70.0"));
    }

    #[test]
    fn every_scope_that_changes_the_artifact_is_one_the_lock_holds() {
        // The lock's set is derived from the scope, so a scope whose doc says
        // it changes what is emitted or checked must answer yes here.
        for s in [Scope::Route, Scope::Gate, Scope::Ablation, Scope::Trap, Scope::Instrument] {
            assert!(s.changes_the_build(), "{} must be held by the lock", s.label());
        }
        for s in [Scope::Debug, Scope::Tool, Scope::Runtime, Scope::Harness, Scope::Ci] {
            assert!(!s.changes_the_build(), "{} is declared not to change the build", s.label());
        }
    }

    #[test]
    fn one_boolean_semantics() {
        use std::ffi::OsStr;
        for off in ["", "0", "false", "FALSE", "off", "No", "  "] {
            assert!(!is_on(OsStr::new(off)), "{off:?} must be off");
        }
        for on in ["1", "true", "yes", "anything", " 1 "] {
            assert!(is_on(OsStr::new(on)), "{on:?} must be on");
        }
    }
}
