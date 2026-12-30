use clap::{Parser, Subcommand};

/// What `almide --version` prints: the version number AND which kind of build
/// produced it (#2384). `version` alone prints `CARGO_PKG_VERSION`, which
/// answers what Cargo.toml says rather than which compiler this is — see
/// `build.rs`'s `emit_version_line` for why those are different questions and
/// what it cost to learn. The second whitespace-separated field is still the
/// bare version, which `Makefile`'s install assertion reads.
const VERSION_LINE: &str = env!("ALMIDE_VERSION_LINE");

/// A program argument as the program's `env.args` reads it (#4391, C-449):
/// its lossy decode, one U+FFFD per maximal invalid subpart. An argument
/// that is not UTF-8 reaches the program the way its built binary sees the
/// same bytes, on either target, instead of failing as a usage error.
fn program_arg() -> impl clap::builder::TypedValueParser<Value = String> {
    use clap::builder::TypedValueParser as _;
    clap::builder::OsStringValueParser::new().map(|a| a.to_string_lossy().into_owned())
}

/// `almide --help`, grouped Daily / Dependencies / Agents / Toolchain (#4590).
/// clap lists subcommands in one flat block, so the groups are written here;
/// `the_grouped_help_lists_exactly_the_visible_commands` fails when a visible
/// command is missing from it or a listed one does not exist.
pub(crate) const HELP_TEMPLATE: &str = "\
{before-help}{name} {version}
The Almide compiler and toolchain

{usage-heading} {usage}

Daily:
  init      Create a new Almide project
  run       Compile and execute
  build     Build a binary
  test      Run tests
  check     Type check only
  fmt       Format source files
  fix       Apply mechanically-safe fixes to a file
  bench     Benchmark a program: verify-then-time, median headline
  explain   Explain a diagnostic code, or list every code (--list)

Dependencies:
  add       Add a dependency
  remove    Remove a dependency (the twin of add)
  update    Advance a locked git dependency to its ref's current remote head
  trust     Trust a source owner
  grant     Write the grants the program needs into almide.toml
  deps      List dependencies; --path <name> prints one's source directory

Agents:
  apply     Judge an edit and write it if it survives; --dry-run only judges
  query     Semantic queries: outline, doc, interface, stdlib
  mcp       Start the Model Context Protocol server on stdio
  lsp       Start the Language Server Protocol server

Toolchain:
  upgrade   Update almide to the latest version
  tool      Install an Almide CLI from a git repo: tool install <repo>
  verify    Re-check the certificates of a built wasm module
  clean     Clear the dependency cache and the native build scratch dirs
  repl      Start the interactive REPL

Every command that prints a report takes --json: one line on stdout with
schema_version, ok, diagnostics[] and result.
Run `almide <command> --help` for a command's options.

Options:
{options}{after-help}";

#[derive(Parser)]
#[command(name = "almide", version = VERSION_LINE, help_template = HELP_TEMPLATE)]
pub(crate) struct Cli {
    #[command(subcommand)]
    pub(crate) command: Option<Commands>,
    /// Show internal pipeline notes (e.g. which codegen path built the binary)
    #[arg(short = 'v', long = "verbose", global = true)]
    pub(crate) verbose: bool,
    /// Treat every .almd source under DIR as the standard library's own (E085
    /// authority) — for a harness that builds a modified copy of a stdlib
    /// source. A flag only: a dependency cannot grant it
    #[arg(long = "stdlib-authority", value_name = "DIR", global = true, hide = true)]
    pub(crate) stdlib_authority: Vec<std::path::PathBuf>,
    /// Honour this `ALMIDE_*` route / gate / ablation / trap switch from the
    /// environment (repeatable). A release build ignores such a switch
    /// without it, so an environment you do not control cannot change what
    /// is compiled or skip a check (#4129). `--profile critical` refuses them
    /// regardless.
    #[arg(long = "allow-switch", value_name = "NAME", global = true)]
    pub(crate) allow_switch: Vec<String>,
    /// Lock the build-changing switches as a release build does, in any
    /// build — the instrument the #4129 tests drive a dev binary with.
    #[arg(long = "lock-switches", global = true, hide = true)]
    pub(crate) lock_switches: bool,
    /// Set a compile-cost budget for this run (repeatable): `--budget
    /// type_size=8192`. The budgets bound what untrusted source can make the
    /// compiler do (ADR-0030); `almide budgets` lists them. Only the command
    /// line sets one — no attribute, manifest key or environment variable —
    /// and `--profile critical` refuses it.
    #[arg(long = "budget", value_name = "NAME=N", global = true)]
    pub(crate) budget: Vec<String>,
    /// Print each budget's observed maximum and counted work to stderr when
    /// the run ends — what scripts/measure-compile-budgets.sh and the
    /// blowup-shape gate (tests/compile_budget_test.rs) read.
    #[arg(long = "budget-report", global = true, hide = true)]
    pub(crate) budget_report: bool,
    /// `almide survive`'s hand-off to its child runs (#2147, #4129): every
    /// compiler read of this `.almd` path returns the text of
    /// `--survive-overlay-text` instead of the disk bytes. An argument, never
    /// an environment variable, so only the parent that spawned the run can
    /// arm it.
    #[arg(long = "survive-overlay", value_name = "PATH", global = true, hide = true, requires = "survive_overlay_text")]
    pub(crate) survive_overlay: Option<String>,
    /// The file holding the proposed text for `--survive-overlay`.
    #[arg(long = "survive-overlay-text", value_name = "FILE", global = true, hide = true, requires = "survive_overlay")]
    pub(crate) survive_overlay_text: Option<String>,
    /// Print a command's `--json` output as the command itself writes it,
    /// without the shared envelope (#4590). The envelope is built by a parent
    /// that runs the command with this flag as its child; the internal
    /// callers that read one command's raw rows (`apply`'s check leg, the MCP
    /// tools, the editor's survive preview) pass it too.
    #[arg(long = "raw-json", global = true, hide = true)]
    pub(crate) raw_json: bool,
}

/// Was this binary built by the release workflow? `build.rs` writes the kind
/// into the version line (`<version> (release[, <sha>])`), from
/// `ALMIDE_BUILD_PROVENANCE`, which only `.github/workflows/release.yml` sets.
pub(crate) fn is_release_build() -> bool {
    almide_base::env::lock_engaged_by_default(VERSION_LINE)
}

#[derive(Subcommand)]
pub(crate) enum Commands {
    /// Create a new Almide project
    Init {
        /// Report as the --json envelope
        #[arg(long)]
        json: bool,
    },
    /// Compile and execute
    #[command(trailing_var_arg = true)]
    Run {
        /// Source file (default: src/main.almd)
        file: Option<String>,
        /// Run each `fan.map` the GPU can compute exactly on it (#1331):
        /// a `List[Int]` mapped by an `(x) => ok(expr)` of `+ - *`,
        /// comparisons, `if` and calls to such functions. Every other
        /// `fan.map` is named in a warning and runs on the CPU, as does
        /// all of them on a machine with no GPU. The result never differs.
        #[arg(long)]
        gpu: bool,
        /// Skip type checking
        #[arg(long)]
        no_check: bool,
        /// Refuse any dependency fetch `almide.lock` does not already name,
        /// and write no lock (#4093). For CI: a build never resolves
        /// something new
        #[arg(long)]
        locked: bool,
        /// Build with optimisations (cargo --release). Required for any
        /// performance-sensitive comparison; without it the generated
        /// Rust runs in dev profile.
        #[arg(long)]
        release: bool,
        /// Execution target: `rust` (default, native binary) or `wasm`
        /// (build a wasm32-wasi module and execute it on the embedded
        /// wasmtime host). Both targets must produce byte-identical observable
        /// behavior — the cross-target equivalence guarantee.
        #[arg(long)]
        target: Option<String>,
        /// The v1 PCC-verified trust-spine renderer is the DEFAULT on BOTH
        /// targets (wasm since 0.29.0; native since 0.30.0). On wasm it is the
        /// ONLY path (the v0 emitter was retired in #782 — a wall is a hard,
        /// diagnosed error); on native, v1 renders first and classic codegen
        /// source is the fallback on a wall. `--verified` is kept as an
        /// accepted no-op for compatibility.
        #[arg(long)]
        verified: bool,
        /// Removed (#782): the legacy v0 escape hatch is a hard error. Only
        /// the sanctioned oracle harnesses may set ALMIDE_NO_VERIFIED_OK=1.
        #[arg(long)]
        no_verified: bool,
        /// Print the ADR-0001 D5 dual-time line after the run: the program's
        /// DETERMINISTIC time (charge units × CM-1, identical on every
        /// machine) next to the measured wall clock on this host.
        #[arg(long)]
        time_report: bool,
        /// `--target wasm`: let a module whose own certificate is INCOMPLETE
        /// (every witness accepted, some function the compiler could not
        /// certify) through with a warning naming each uncertified function.
        /// Without it an INCOMPLETE certificate is refused like a rejected one
        /// (C-462). A rejected certificate is refused either way
        #[arg(long = "allow-incomplete-verification")]
        allow_incomplete_verification: bool,
        /// `almide check`'s profile flags, parsed here only to be refused
        /// (#4885): without them `run app.almd --profile critical` handed the
        /// flag to the program and ran it unprofiled. A program argument
        /// spelled the same goes after `--`.
        #[arg(long, hide = true)]
        profile: Option<String>,
        #[arg(long, hide = true)]
        allow: Vec<String>,
        /// Arguments passed to the program. Almide's own flags (`--target`,
        /// `--no-check`, `--release`) are consumed before these; anything
        /// after a `--` separator is forwarded verbatim to the program.
        #[arg(allow_hyphen_values = true, value_parser = program_arg())]
        program_args: Vec<String>,
    },
    /// Benchmark a program: verify-then-time, median headline (#1490)
    Bench {
        /// Source file (default: src/main.almd)
        file: Option<String>,
        /// Timed runs after the warmup (default 5)
        #[arg(long, default_value_t = 5)]
        runs: u32,
        /// Leg to time: native (default, release binary) or wasm
        /// (embedded host)
        #[arg(long)]
        target: Option<String>,
        /// Arguments passed to the program on both legs, after a `--`
        /// separator (a workload size, so a row's `main` is long enough to
        /// time: `almide bench nbody.almd -- 200000`).
        #[arg(last = true, value_parser = program_arg())]
        program_args: Vec<String>,
        /// Report as the --json envelope
        #[arg(long)]
        json: bool,
        /// Refuse any dependency fetch `almide.lock` does not already name,
        /// and write no lock (#4093, #4852)
        #[arg(long)]
        locked: bool,
        /// `--target wasm`: let a module whose own certificate is INCOMPLETE
        /// (every witness accepted, some function the compiler could not
        /// certify) through with a warning naming each uncertified function.
        /// Without it an INCOMPLETE certificate is refused like a rejected one
        /// (C-462). A rejected certificate is refused either way
        #[arg(long = "allow-incomplete-verification")]
        allow_incomplete_verification: bool,
    },
    /// Build a binary
    Build {
        /// Source file (default: src/main.almd)
        file: Option<String>,
        /// Run each `fan.map` the GPU can compute exactly on it (#1331):
        /// a `List[Int]` mapped by an `(x) => ok(expr)` of `+ - *`,
        /// comparisons, `if` and calls to such functions. Every other
        /// `fan.map` is named in a warning and runs on the CPU, as does
        /// all of them on a machine with no GPU. The result never differs.
        #[arg(long)]
        gpu: bool,
        /// Output file name
        #[arg(short)]
        o: Option<String>,
        /// Build target: rust (default, this host), wasm, linux-musl
        /// (<host arch>-unknown-linux-musl), or a rustc target triple.
        /// Without it, an inherited CARGO_BUILD_TARGET is honoured.
        #[arg(long)]
        target: Option<String>,
        /// Optimize for performance: opt-level=3, fat LTO, one codegen unit,
        /// and an x86_64 target tuned for the x86-64-v3 baseline (AVX2;
        /// see --target-cpu)
        #[arg(long)]
        release: bool,
        /// Same as --release (kept for compatibility)
        #[arg(long)]
        fast: bool,
        /// The CPU a native --release build is tuned for (#3604). Default:
        /// `x86-64-v3` for an x86_64 target (AVX2: Intel since 2013, AMD
        /// since 2017), rustc's generic CPU otherwise. `portable` = the
        /// generic CPU, for a binary that must run without AVX2; any other
        /// value is a rustc CPU name (`native`, `x86-64-v4`, `neoverse-n1`, ...).
        #[arg(long = "target-cpu")]
        target_cpu: Option<String>,
        /// Print the rustc codegen flags a native --release build adds to
        /// the release profile for this target and --target-cpu (the
        /// `-C target-cpu` and `-C llvm-args` it passes), one line, and exit
        /// without building. For benchmarks that compile a hand-written Rust
        /// reference with the same flags.
        #[arg(long = "print-release-rustflags")]
        print_release_rustflags: bool,
        /// Use unchecked index access (unsafe, no bounds checking)
        #[arg(long)]
        unchecked_index: bool,
        /// Skip type checking
        #[arg(long)]
        no_check: bool,
        /// Refuse any dependency fetch `almide.lock` does not already name,
        /// and write no lock (#4093). For CI: a build never resolves
        /// something new
        #[arg(long)]
        locked: bool,
        /// Add #[repr(C)] to structs/enums for stable C ABI
        #[arg(long)]
        repr_c: bool,
        /// Build as shared library (.dylib/.so) instead of executable
        #[arg(long)]
        cdylib: bool,
        /// Emit the WASM module even if the Perceus RC gate fails (waiver for a
        /// known compiler-RC bug; the artifact may leak memory). Without this a
        /// verification failure is a hard error.
        #[arg(long)]
        emit_unverified: bool,
        /// `--target wasm`: let a module whose own certificate is INCOMPLETE
        /// (every witness accepted, some function the compiler could not
        /// certify) through with a warning naming each uncertified function.
        /// Without it an INCOMPLETE certificate is refused like a rejected one
        /// (C-462). A rejected certificate is refused either way
        #[arg(long = "allow-incomplete-verification")]
        allow_incomplete_verification: bool,
        /// The v1 PCC-verified trust-spine renderer is the DEFAULT on BOTH
        /// targets (wasm since 0.29.0; native since 0.30.0). On wasm it is the
        /// ONLY path (the v0 emitter was retired in #782 — a wall is a hard,
        /// diagnosed error); on native, v1 renders first and classic codegen
        /// source is the fallback on a wall. The wasm module ships VERBATIM
        /// (wasm-opt skipped unless --wasm-opt). This flag is a no-op kept
        /// for compatibility.
        #[arg(long)]
        verified: bool,
        /// Removed (#782): the legacy v0 escape hatch is a hard error. Only
        /// the sanctioned oracle harnesses may set ALMIDE_NO_VERIFIED_OK=1.
        #[arg(long)]
        no_verified: bool,
        /// Run `wasm-opt -Oz` on the wasm output after the verified renderer
        /// produces it. This is an explicit opt-in that LEAVES the verified
        /// envelope: wasm-opt is an external, unverified transform, so the
        /// shipped bytes are no longer the exact bytes the trust-spine
        /// rendered (see docs/wasm/WASM-OUTPUT.md). Default off — without this
        /// flag the module ships verbatim. No-op on the native target.
        #[arg(long = "wasm-opt")]
        wasm_opt: bool,
        /// Package the wasm output as a WASI 0.2 COMPONENT (#1628 stage 0):
        /// the core module is wrapped with the pinned
        /// wasi_snapshot_preview1 adapter via wit-component, so the artifact
        /// runs anywhere components run (wasmtime, jco, wasmCloud). Sync
        /// surface only — the fan/async component target is #1628 stage 2.
        /// Not needed for a program that serves (`http.serve`), calls an http
        /// client function or names a tcp / udp / name-lookup op: those build
        /// as the WASI 0.3 component by default, and the build prints the
        /// grant the run needs (`wasmtime run -S http ...` for http, which a
        /// stock runtime otherwise refuses at load; `-S inherit-network=y`
        /// for sockets).
        #[arg(long = "component")]
        component: bool,
        /// Bake a hard heap ceiling (bytes) into the built artifact (#1530).
        /// Exceeding it is the DEFINED "Error: out of memory" abort (exit 1)
        /// on both targets: the wasm bump frontier checks the cap in $alloc,
        /// and the native binary counts live bytes in a wrapping global
        /// allocator. A leak-harness knob — a leak becomes a deterministic
        /// OOM at the boundary instead of an invisible slow bloat. Absent or
        /// 0 = no ceiling, and the output is byte-identical to a build
        /// without the flag.
        #[arg(long = "heap-cap")]
        heap_cap: Option<u32>,
        /// Write a JS host next to the wasm output (#2265): `--host js`
        /// emits `<mod>.js` (a dependency-free ES module with `init()`,
        /// `run()` and one wrapper per `pub fn`) and `<mod>.d.ts`. The
        /// `@extern(wasm, "js", ...)` imports are wired through
        /// `init({ js: { name } })`; Int/Float/Bool/String/Unit are
        /// marshalled, anything else is refused at build time.
        #[arg(long = "host")]
        host: Option<String>,
        /// `--target wasm` only: append DWARF (`.debug_line`, `.debug_info`,
        /// …) custom sections mapping code offsets to `.almd` file:line
        /// (#1315), read by Chrome DevTools and lldb on wasmtime. Off by
        /// default: without it the module is byte-identical.
        #[arg(long)]
        debug: bool,
        /// `--target wasm` only: list every place in the program where the
        /// module may copy a whole `Bytes`, `String` or list at run time,
        /// with its file:line and why (#5509). The module is unchanged.
        #[arg(long = "explain-copies", num_args = 0..=1, default_missing_value = "top", value_parser = ["top", "all"])]
        explain_copies: Option<String>,
        /// `--target wasm` only: give every module-level `var` Buf a wasm
        /// memory of its own, exported as `buf:NAME`, where it grows in
        /// place (#5598). `=64` makes those memories 64-bit, so a Buf can
        /// pass 4 GiB (#5599). Needs a runtime with multi-memory (and
        /// memory64 for `=64`).
        #[arg(long = "buf-memory", num_args = 0..=1, default_missing_value = "32", value_parser = ["32", "64"])]
        buf_memory: Option<String>,
        /// Report as the --json envelope
        #[arg(long)]
        json: bool,
    },
    /// Run tests
    Test {
        /// Test file or directory. Without one, inside a project (an
        /// almide.toml here): every .almd with a test block under the project
        /// root, skipping dot directories, target/, node_modules/ and any
        /// directory holding an .almideignore marker
        file: Option<String>,
        /// Filter test names by pattern
        #[arg(short = 'r', long)]
        run: Option<String>,
        /// Skip type checking
        #[arg(long)]
        no_check: bool,
        /// Refuse any dependency fetch `almide.lock` does not already name,
        /// and write no lock (#4093). For CI: a build never resolves
        /// something new
        #[arg(long)]
        locked: bool,
        /// Output test results as JSON (one per line)
        #[arg(long)]
        json: bool,
        /// Target: wasm (wasmtime)
        #[arg(long)]
        target: Option<String>,
        /// Accept snapshot drift: rewrite each failing `testing.assert_snapshot`
        /// expectation in place, then re-run (also ALMIDE_UPDATE_SNAPSHOTS=1)
        #[arg(long)]
        update_snapshots: bool,
        /// CI mode: snapshots are never written, drift and new snapshots fail (also CI=true)
        #[arg(long)]
        ci: bool,
        /// Exit 0 instead of 5 when the run has no tests to execute
        #[arg(long)]
        allow_no_tests: bool,
        /// Print what every test wrote to stdout/stderr, passing ones included
        /// (a failing test's output is always shown under its failure)
        #[arg(long)]
        show_output: bool,
        /// `--target wasm`: let a module whose own certificate is INCOMPLETE
        /// (every witness accepted, some function the compiler could not
        /// certify) through with a warning naming each uncertified function.
        /// Without it an INCOMPLETE certificate is refused like a rejected one
        /// (C-462). A rejected certificate is refused either way
        #[arg(long = "allow-incomplete-verification")]
        allow_incomplete_verification: bool,
    },
    /// Type check only
    Check {
        /// Source file. Omitted inside a package: every `.almd` under `src/`
        /// is checked and named (#2165)
        file: Option<String>,
        /// Run each `fan.map` the GPU can compute exactly on it (#1331):
        /// a `List[Int]` mapped by an `(x) => ok(expr)` of `+ - *`,
        /// comparisons, `if` and calls to such functions. Every other
        /// `fan.map` is named in a warning and runs on the CPU, as does
        /// all of them on a machine with no GPU. The result never differs.
        #[arg(long)]
        gpu: bool,
        /// Refuse any dependency fetch `almide.lock` does not already name,
        /// and write no lock (#4093, #4852)
        #[arg(long)]
        locked: bool,
        /// Treat warnings as errors
        #[arg(long)]
        deny_warnings: bool,
        /// Output diagnostics as JSON (one per line)
        #[arg(long)]
        json: bool,
        /// Retired (#4590): `almide explain <code>` is the one spelling. Kept
        /// only to name it.
        #[arg(long, hide = true)]
        explain: Option<String>,
        /// Show effect/capability analysis for each function
        #[arg(long)]
        effects: bool,
        /// Report front-end wall time split by phase (lex / parse / check) plus
        /// a machine-readable `almide-timings {...}` line (#1311)
        #[arg(long)]
        timings: bool,
        /// On a clean check, advance the file's `@dialect(N)` stamp to this
        /// compiler's dialect (writing one if absent). Forward only: a stamp
        /// from a newer compiler is left alone. A successful check IS the
        /// verification the stamp records, which is why this lives here and
        /// not in `fmt`.
        #[arg(long)]
        stamp: bool,
        /// Check under a named profile. `critical` (#567) applies the bounded
        /// profile (ALS §B, E070–E078) to EVERY function — no `@bounded`
        /// attribute needed — with capabilities starting deny-all. A subset,
        /// not a dialect: critical-valid code is always valid in normal mode.
        #[arg(long)]
        profile: Option<String>,
        /// Grant a capability under `--profile critical` (repeatable):
        /// IO, Net, Env, Time, Rand, Process
        #[arg(long)]
        allow: Vec<String>,
        /// Also decide the wasm build route (#1922): after a clean check, run
        /// the same two-leg routing `build --target wasm` uses and report
        /// E081 / E082 at check time instead of at build time. `wasi` judges
        /// the rustc wasm32-wasip1 route `build --target wasi` takes (E081,
        /// #4913). `native` judges the native build route `build` / `run`
        /// take (E081 for an `@extern` fn with no native binding, C-461).
        /// Only `wasm`, `wasi` or `native`.
        #[arg(long)]
        target: Option<String>,
    },
    /// Start the Language Server Protocol server (for editor integration)
    Lsp,
    /// Start the Model Context Protocol server on stdio (for agent/LLM clients).
    /// Exposes check / test / API-outline / explain / fmt-check as typed tools
    /// with JSON results — the same answers as the CLI, minus the step where a
    /// model has to parse human-formatted text.
    Mcp,
    /// Explain a diagnostic code (e.g., almide explain E001), or list every code
    Explain {
        /// Diagnostic code such as E001
        #[arg(required_unless_present = "list")]
        code: Option<String>,
        /// List every diagnostic code: code, severity, since, fix-it verdict, title
        #[arg(long, conflicts_with = "code")]
        list: bool,
        /// Report as the --json envelope: `{code, text}` for one code, or
        /// `{codes: [{code, mnemonic, severity, since, verdict}]}` with --list
        #[arg(long)]
        json: bool,
    },
    /// Format source files
    Fmt {
        /// Files to format (default: src/**/*.almd)
        files: Vec<String>,
        /// Check formatting without writing (exit non-zero on drift)
        #[arg(long)]
        check: bool,
        /// Machine-readable `--check`: one JSON object naming the files that
        /// need formatting (implies --check; still exits non-zero on drift)
        #[arg(long)]
        json: bool,
        /// Print the formatted text to stdout without writing
        #[arg(long)]
        dry_run: bool,
        /// Keep the import list byte-for-byte (no auto-insert of missing
        /// imports, no removal of unused ones) — for splice-context sources
        /// like the stdlib, where an added import corrupts the splice
        #[arg(long)]
        no_import_edit: bool,
    },
    /// Compile source to .almdi (module interface + IR artifact). Internal:
    /// the interface view is `almide query interface` (#4590)
    #[command(hide = true)]
    Compile {
        /// Module name (e.g., "json", "parser") or file path; defaults to project
        module: Option<String>,
        /// Retired (#4590): `almide query interface --json`
        #[arg(long, hide = true)]
        json: bool,
        /// Retired (#4590): `almide query interface`
        #[arg(long, hide = true)]
        dry_run: bool,
        /// Output directory for .almdi files (default: target/compile)
        #[arg(long, short)]
        output: Option<String>,
    },
    /// Advance a locked git dependency to its ref's current remote head
    Update {
        /// Dependency name (default: every non-tag-pinned dependency)
        dep: Option<String>,
        /// Move nothing: write the tree sum of each almide.lock entry written
        /// before tree sums, from the commit it already pins (fetched and
        /// re-hashed). Review and commit the diff
        #[arg(long, conflicts_with = "dep")]
        sums: bool,
        /// Report as the --json envelope
        #[arg(long)]
        json: bool,
    },
    /// Clear the dependency cache and the native build scratch dirs
    Clean {
        /// Report as the --json envelope
        #[arg(long)]
        json: bool,
    },
    /// Add a dependency
    Add {
        /// Package specifier
        pkg: String,
        /// Git repository URL
        #[arg(long)]
        git: Option<String>,
        /// Git tag
        #[arg(long)]
        tag: Option<String>,
        /// The package's directory inside the repository (a repository
        /// holding several packages); the package is named after its last
        /// component
        #[arg(long)]
        subdir: Option<String>,
        /// Trust the source's owner (`host/owner`, or `owner` for
        /// github.com): it must be the owner the source resolves to, and it
        /// is written into `[trust] owners` (#4093). Needed for any owner
        /// other than github.com/almide that the project does not trust yet
        #[arg(long)]
        trust: Option<String>,
        /// Print the resolved source, the trust verdict and whether the
        /// repository exists; fetch and write nothing
        #[arg(long)]
        dry_run: bool,
        /// Report as the --json envelope
        #[arg(long)]
        json: bool,
    },
    /// Remove a dependency: the twin of `add` (#4590). Drops its entry from
    /// almide.toml `[dependencies]` and from almide.lock; `[trust] owners`
    /// is left as it is (`trust` is its own verb)
    Remove {
        /// Dependency name (as declared in almide.toml)
        name: String,
        /// Report as the --json envelope
        #[arg(long)]
        json: bool,
    },
    /// Trust a source owner (`host/owner`, or `owner` for github.com):
    /// add it to `[trust] owners` in almide.toml (#4093)
    Trust {
        /// The owner, e.g. `github.com/alice`
        owner: String,
        /// Report as the --json envelope
        #[arg(long)]
        json: bool,
    },
    /// Write into almide.toml the grants the program needs and does not
    /// have: for each package, the kinds it reaches and the native packages
    /// it reaches, as leaves — never a parent, never `"*"`. Review the diff
    Grant {
        /// Entry files. Omitted inside a package: every file with a `main`,
        /// `src/mod.almd`, and every file with tests
        file: Vec<String>,
        /// Print what would be written and write nothing
        #[arg(long)]
        dry_run: bool,
        /// Report as the --json envelope
        #[arg(long)]
        json: bool,
    },
    /// List dependencies, or print one's cached source directory (--path)
    Deps {
        /// Print the cached source directory of this dependency (as declared
        /// in almide.toml) instead of the list
        #[arg(long, value_name = "NAME")]
        path: Option<String>,
        /// Report as the --json envelope (`{name, path}` with --path)
        #[arg(long)]
        json: bool,
    },
    /// Toolchain tools: `tool install <repo>`
    Tool {
        #[command(subcommand)]
        cmd: ToolCommand,
    },
    /// Update almide to the latest version
    Upgrade {
        /// Target version (e.g., v0.13.0); defaults to latest
        version: Option<String>,
        /// Install without verifying the release's Sigstore attestation
        /// (#4127). The checksum is still checked, but it comes from the same
        /// place as the archive, so it proves integrity, not origin. By default
        /// the update verifies the attestation with `gh attestation verify`
        /// and refuses when `gh` is missing.
        #[arg(long = "skip-attestation")]
        skip_attestation: bool,
        /// Report as the --json envelope
        #[arg(long)]
        json: bool,
    },
    /// Start the interactive REPL (a bare `almide` prints help instead)
    Repl,
    /// Retired spellings (#4590), hidden: each one's only job is the error
    /// naming its replacement. `args` swallows whatever followed, so the
    /// error is the same whatever flags the old command line carried.
    #[command(hide = true, disable_help_flag = true)]
    Survive {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    #[command(hide = true, disable_help_flag = true)]
    Ide {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    #[command(name = "self-update", hide = true, disable_help_flag = true)]
    SelfUpdate {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    #[command(hide = true, disable_help_flag = true)]
    Install {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    #[command(name = "dep-path", hide = true, disable_help_flag = true)]
    DepPath {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Re-check the certificates of the wasm module `almide build --target
    /// wasm` ships with the independent `almide-verify` binary (found next to
    /// almide, else on PATH; there is no built-in fallback). `almide verify
    /// app.almd [--artifact app.wasm] [--emit out.bundle]` builds the program,
    /// writes its certificate bundle — pinned to the built file's SHA-256
    /// when one is present — and hands it over; any other arguments go to
    /// almide-verify verbatim (e.g. `almide verify ownership w.cert`).
    Verify {
        /// `<file.almd> [--artifact <file.wasm>] [--emit <bundle>]`, or arguments for almide-verify
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Apply mechanically-safe fixes to a file (auto-import; reports remaining
    /// try: snippets for manual application).
    Fix {
        /// Source file (default: src/main.almd)
        file: Option<String>,
        /// Show what would change without modifying the file
        #[arg(long)]
        dry_run: bool,
        /// Emit a machine-readable JSON report (for harness integration)
        #[arg(long)]
        json: bool,
    },
    /// Judge a proposed edit, then write it (atomically) only if nothing is
    /// newly broken. Judging applies the edit in memory, runs check, the tests
    /// that reach the file and its contract fixtures on both sides, and
    /// reports each diagnostic / test / contract as unchanged, newly_broken,
    /// newly_fixed or removed. `--dry-run` only judges and never writes (exit
    /// 0 = survives, 1 = does not, 2 = the edit could not be judged);
    /// `--if-survives` writes on a surviving verdict; `--force` writes
    /// whatever the verdict.
    Apply {
        /// The .almd file to edit
        file: String,
        /// The edit: a path (or `-` for stdin) holding a unified diff or the
        /// file's full new text
        #[arg(long)]
        with: String,
        /// How to read `--with`: auto, patch, text
        #[arg(long = "as", default_value = "auto")]
        as_kind: String,
        /// Write only if the edit survives. `true` / `false` only — any other
        /// value refuses without writing
        #[arg(long = "if-survives", num_args = 0..=1, require_equals = true, default_missing_value = "true")]
        if_survives: Option<String>,
        /// Write even if the edit does not survive (the verdict is still reported)
        #[arg(long, conflicts_with = "dry_run")]
        force: bool,
        /// Judge only: report the verdict and write nothing
        #[arg(long, conflicts_with = "if_survives")]
        dry_run: bool,
        /// Report as the --json envelope (the survival delta, plus `written`
        /// unless --dry-run, in `result`)
        #[arg(long)]
        json: bool,
        /// Per-run time limit in seconds for every child check / test / run
        #[arg(long, default_value_t = 600)]
        timeout: u64,
        /// Let an edit that DELETES tests or `// @contract:` lines survive
        /// (reported in the verdict). Off by default (#4267)
        #[arg(long = "allow-removed")]
        allow_removed: bool,
    },
    /// Agent/LLM semantic queries: outline, doc, interface, stdlib
    Query {
        #[command(subcommand)]
        cmd: QueryCommand,
    },
    /// Internal to `almide apply`: compile one file's test harness and run it
    /// captured, printing `{compiled, exit_code, output}` as one JSON line.
    #[command(name = "survive-test-leg", hide = true)]
    SurviveTestLeg {
        file: String,
    },
    /// Internal to `almide test --target native` (#4441): compile a batch of
    /// test files as one program, writing its Rust to `--out` and printing
    /// the outcome as one JSON line. Each file is `<index>=<path>`.
    #[command(name = "test-run-compile", hide = true)]
    TestRunCompile {
        #[arg(long)]
        out: String,
        /// Where compiled programs are kept, by their inputs.
        #[arg(long)]
        cache: Option<String>,
        files: Vec<String>,
    },
    /// Internal to the `[permissions]` gate (ADR-0041 D14): print what one
    /// entry file of a project reaches, per package, one line per kind.
    #[command(name = "entry-reach", hide = true)]
    EntryReach {
        file: String,
    },
    /// Check canonical docs (llms.txt, etc.) against source-of-truth inputs
    /// (Cargo version, diagnostic code inventory, stdlib auto-import list).
    /// Fails CI when drift is detected.
    #[command(name = "docs-gen", hide = true)]
    DocsGen {
        /// Verify mode: exit 1 if any drift is found, 0 otherwise.
        #[arg(long)]
        check: bool,
    },
    /// Emit source code or AST
    #[command(hide = true)]
    Emit {
        /// Source file
        file: String,
        /// Refuse any dependency fetch `almide.lock` does not already name,
        /// and write no lock (#4093, #4852)
        #[arg(long)]
        locked: bool,
        /// Target language (rust, wgsl)
        #[arg(long, default_value = "rust")]
        target: String,
        /// Emit AST as JSON
        #[arg(long)]
        emit_ast: bool,
        /// Emit typed IR as JSON
        #[arg(long)]
        emit_ir: bool,
        /// Emit Almide dialect (MLIR-like textual form)
        #[arg(long)]
        emit_dialect: bool,
        /// Skip type checking
        #[arg(long)]
        no_check: bool,
        /// Add #[repr(C)] to structs/enums for stable C ABI
        #[arg(long)]
        repr_c: bool,
        /// #572: emit `// almd: fn <name> @ line <N>` anchors on every
        /// rendered function and write the sidecar traceability map
        /// (`<file>.trace.json`) — the source-to-generated correspondence
        /// a third-party review aligns on. Default off: the plain emission
        /// stays byte-identical to the baselines.
        #[arg(long = "trace-map")]
        trace_map: bool,
    },
    /// List the compile-cost budgets (ADR-0030): what each counts, its
    /// default and the diagnostic that ends a run over it.
    #[command(hide = true)]
    Budgets {
        /// Render the markdown table `docs/specs/cli.md` embeds.
        #[arg(long)]
        md: bool,
    },
    /// List the `ALMIDE_*` environment switches the tree reads — the registry
    /// (`almide_base::env::SWITCHES`, #2205), enumerable at run time.
    #[command(hide = true)]
    Switches {
        /// Render the markdown table `docs/specs/cli.md` embeds (its generated block).
        #[arg(long)]
        md: bool,
    },
}

/// `almide tool ...` (#4590): toolchain tools under one group noun, so the
/// verb says what gets installed.
#[derive(clap::Subcommand, Debug)]
pub(crate) enum ToolCommand {
    /// Install an Almide CLI from a git repo into ~/.local/bin (or
    /// $ALMIDE_INSTALL). Like `go install`: clone, build --release,
    /// drop the binary on PATH.
    Install {
        /// Package spec: `github.com/<owner>/<repo>`, a full git URL,
        /// or a local path
        spec: String,
        /// Git tag to install (default: latest commit on the default branch)
        #[arg(long)]
        tag: Option<String>,
        /// Git branch
        #[arg(long)]
        branch: Option<String>,
        /// Override the binary name (default: [package].name from almide.toml)
        #[arg(long)]
        name: Option<String>,
        /// Override the install directory (default: $ALMIDE_INSTALL or ~/.local/bin)
        #[arg(long = "bin-dir")]
        bin_dir: Option<std::path::PathBuf>,
        /// Build target (default: native)
        #[arg(long)]
        target: Option<String>,
        /// Replace an existing file at the destination that `almide tool install`
        /// did not put there (#4183). Without it such a file is refused, so
        /// a package named `git` or `almide` cannot silently replace a tool.
        #[arg(long)]
        force: bool,
        /// Trust the owner of a remote spec that is not trusted by default
        /// (#4184): `host/owner`, or `owner` for github.com. Only
        /// github.com/almide is trusted without it.
        #[arg(long)]
        trust: Option<String>,
        /// Allow the installed package's own native code to be compiled
        /// (#4184): its `native/` Rust files, its `[native-deps]` crates (their
        /// build scripts run at build time) and its `@extern(rust|c)` fns.
        /// Without it such a package is refused and its native code listed.
        #[arg(long = "allow-native")]
        allow_native: bool,
        /// Report as the --json envelope
        #[arg(long)]
        json: bool,
    },
}

/// `almide query ...` (#4590, was `ide`): agent/LLM semantic queries.
#[derive(clap::Subcommand, Debug)]
pub(crate) enum QueryCommand {
    /// Print one-line summary of each public decl (fn / type / let).
    /// Use this instead of `grep` to discover a package's API.
    /// Accepts a file path or `@stdlib/<module>` (e.g. `@stdlib/string`).
    Outline {
        /// Source file or `@stdlib/<module>` (default: src/main.almd)
        target: Option<String>,
        /// Filter to a substring (e.g. `upper` or `to_`)
        #[arg(long)]
        filter: Option<String>,
        /// Report as the --json envelope (`{decls: [...]}` in `result`)
        #[arg(long)]
        json: bool,
    },
    /// Show signature + doc for a symbol. Accepts `string.to_upper`, `list.fold`,
    /// or a bare user-defined name.
    Doc {
        /// Symbol name (e.g. `string.to_upper`)
        symbol: String,
        /// File context (default: src/main.almd — used for user-defined lookup)
        #[arg(long)]
        file: Option<String>,
        /// Report as the --json envelope
        #[arg(long)]
        json: bool,
    },
    /// Show a module's interface: its public types and functions with their
    /// signatures (was `compile --dry-run` / `compile --json`)
    Interface {
        /// Module name (e.g., "json", "parser") or file path; defaults to project
        module: Option<String>,
        /// Report as the --json envelope (the interface object in `result`)
        #[arg(long)]
        json: bool,
    },
    /// Dump concatenated stdlib outlines in one call.
    /// Intended for LLM harnesses that embed a stdlib API inventory in SYSTEM_PROMPT.
    /// Default modules: string, list, int, option, result, map, set.
    Stdlib {
        /// Comma-separated module list (e.g. `string,list,int`). Defaults to the core set.
        #[arg(long)]
        modules: Option<String>,
        /// Report as the --json envelope (`{modules: [...]}` in `result`)
        #[arg(long)]
        json: bool,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    /// The grouped `--help` (#4590) is hand-written; this keeps it honest:
    /// every visible subcommand is listed in a group, and every listed name
    /// is a visible subcommand.
    #[test]
    fn the_grouped_help_lists_exactly_the_visible_commands() {
        let cmd = Cli::command();
        let mut visible: Vec<String> = cmd
            .get_subcommands()
            .filter(|s| !s.is_hide_set())
            .map(|s| s.get_name().to_string())
            .collect();
        visible.sort();
        let mut listed: Vec<String> = HELP_TEMPLATE
            .lines()
            .filter(|l| l.starts_with("  ") && !l.starts_with("   "))
            .filter_map(|l| l.split_whitespace().next())
            .map(str::to_string)
            .collect();
        listed.sort();
        assert_eq!(visible, listed, "HELP_TEMPLATE's groups and the visible subcommands differ");
    }

    #[test]
    fn the_command_line_definition_is_consistent() {
        Cli::command().debug_assert();
    }
}
