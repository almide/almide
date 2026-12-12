//! Host operations — every stdlib call that reaches the host, certified as an
//! ORDINARY call whose capability is counted at the call site (#2739 ruling A,
//! #3302).
//!
//! # What the certificate covers
//! The ownership certificate covers how Almide hands a host op its arguments
//! and takes its result, not what the host does with them. A host op is
//! therefore lowered exactly like any other `Op::CallFn`: every heap argument
//! is BORROWED (a `CallArg::Handle` — live-checked, refcount unchanged, the
//! caller keeps and later drops its own reference) and a heap result is a
//! FRESH OWNED value the caller binds, moves out or drops. That is the
//! ordinary-call contract `proofs/CallModes.v` already assumes for a dotted
//! callee (`pipeline::program_witnesses`); no new mode exists for host ops.
//!
//! # One table, one matrix
//! [`HOST_OPS`] is the only place an effectful stdlib call is admitted into the
//! lowering (`lower::calls::is_admitted_effectful_pure_module_call` reads
//! nothing else). The runtime surface is audited as a MATRIX: every
//! `@intrinsic` declared by a capability-bearing module ([`CAP_MODULES`]) is
//! exactly one of
//!   - a host op (a row here, its capabilities counted),
//!   - a pure function (`crate::purity` admits it: no host reach), or
//!   - walled ([`WALLED`], with the reason it is not lowered at all).
//! `tests/host_ops_contract.rs` derives the intrinsic list from
//! `stdlib/<module>.almd` and fails on an unclassified cell, so a new
//! capability-bearing intrinsic cannot ride in as capability-free — the
//! #3302 class (`datetime.now_ms` / `datetime.now` read the clock while counting
//! nothing on the native classifier). The same test holds every row to its
//! stdlib `@intrinsic` and its `runtime/rs/src` signature (no `&mut`, no owned
//! heap parameter outside [`HostOp::by_value`], no returned reference), and
//! the corpus classifier refuses any lowered dotted call into a capability
//! module that resolves to neither a row nor a pure function.
//!
//! # Capabilities
//! [`crate::certificate::cap_witness`] counts a row's capabilities at the
//! `CallFn` (a dotted name is otherwise capability-free). The ids follow the
//! structural wasm leg (`almide_wasm::cert_project::op_caps`): clock reads and
//! the sleep reach `Clock`; argv and environment reads/writes `CliArgs` (the
//! manifest's `Env`); entropy `Entropy`; stdout `Stdout`; stdin `Stdin`; the
//! filesystem `FsRead` / `FsWrite`; the http client `Net`; starting a child
//! (`testing.assert_aborts`'s run, ADR-0029) `Process`, the projection's
//! private process id. A function that reaches a capability it does not
//! declare stays caps-unverified.

use crate::Capability;

/// One admitted host op.
#[derive(Clone, Copy, Debug)]
pub struct HostOp {
    /// The stdlib module (`env`, `http`).
    pub module: &'static str,
    /// The function the program calls (`set`, `get`, `start`).
    pub func: &'static str,
    /// The stdlib function whose `@intrinsic` names [`Self::symbol`]: the op
    /// itself, or the private function a self-hosted wrapper calls
    /// (`http.start` → `__call_start`).
    pub intrinsic_fn: &'static str,
    /// The native runtime symbol (`runtime/rs/src/*.rs`).
    pub symbol: &'static str,
    /// The capabilities one call reaches.
    pub caps: &'static [Capability],
    /// Runtime parameters (0-based) taken BY VALUE: the native call site hands
    /// the runtime a copy (a generic accumulator, a list it shuffles in place),
    /// so the Almide caller's reference is still borrowed, never moved.
    pub by_value: &'static [usize],
    /// The lowering routes this call to a typed twin
    /// (`random.choice_str`, `fs.fold_lines_msi`, see [`ROUTED_SUFFIXES`]).
    pub routed: bool,
    /// The stdlib declaration returns a `Result`: the call's block is a
    /// materialized Result a `match` / `!` dispatches on
    /// (`lower::is_self_host_materialized_result_fn`). Checked against the
    /// declaration by the contract test.
    pub returns_result: bool,
    /// Capabilities the op's implementation touches as part of the one
    /// operation [`Self::caps`] already names, each with the written reason it
    /// is not charged separately (#4916): neither the certificate nor the
    /// checker counts it, and the agreement gate requires the reason.
    pub subsumed: &'static [(Capability, &'static str)],
    /// The test runner's own operation, with the written reason: the
    /// certificate counts [`Self::caps`] and the test lane grants them
    /// (`TEST_RUNNER_GRANTS`), while the checker charges the declaration to no
    /// permission table (ADR-0041 review). The agreement gate reads this
    /// instead of comparing the row with the declaration's categories.
    pub runner: Option<&'static str>,
}

const fn op(module: &'static str, func: &'static str, symbol: &'static str, caps: &'static [Capability]) -> HostOp {
    HostOp { module, func, intrinsic_fn: func, symbol, caps, by_value: &[], routed: false, returns_result: false, subsumed: &[], runner: None }
}

const fn wrapper(
    module: &'static str,
    func: &'static str,
    intrinsic_fn: &'static str,
    symbol: &'static str,
    caps: &'static [Capability],
) -> HostOp {
    HostOp { module, func, intrinsic_fn, symbol, caps, by_value: &[], routed: false, returns_result: false, subsumed: &[], runner: None }
}

impl HostOp {
    const fn routed(self) -> Self {
        HostOp { routed: true, ..self }
    }
    const fn by_value(self, by_value: &'static [usize]) -> Self {
        HostOp { by_value, ..self }
    }
    const fn result(self) -> Self {
        HostOp { returns_result: true, ..self }
    }
    const fn subsumes(self, subsumed: &'static [(Capability, &'static str)]) -> Self {
        HostOp { subsumed, ..self }
    }
    const fn runner(self, reason: &'static str) -> Self {
        HostOp { runner: Some(reason), ..self }
    }
}

/// `fs.remove` removes a file or an empty directory: the one lookup of the
/// path's own kind picks `remove_file` or `remove_dir` (a link to a directory
/// stays a refusal, not an unlink), and it reads nothing but the entry the
/// call removes, which the write grant already names.
const REMOVE_KIND_STAT: &[(Capability, &str)] = &[(FsRead, "the kind lookup of the entry being removed is part of removing it; it reads no content")];
/// The temp entry's random name is part of creating it: the program receives
/// only the created path, never the random value, and cannot draw on it.
const TEMP_NAME_ENTROPY: &[(Capability, &str)] = &[(Entropy, "the random name is part of creating the temp entry; the program sees only the created path")];

use Capability::{CliArgs, Clock, Entropy, FsRead, FsWrite, Kv, Net, Process, Stdin, Stdout, System, Wasm};

const ENV: &[Capability] = &[CliArgs];
const CLOCK: &[Capability] = &[Clock];
const ENTROPY: &[Capability] = &[Entropy];
const READ: &[Capability] = &[FsRead];
const WRITE: &[Capability] = &[FsWrite];
const READ_WRITE: &[Capability] = &[FsRead, FsWrite];
const OUT: &[Capability] = &[Stdout];
const IN: &[Capability] = &[Stdin];
const NET: &[Capability] = &[Net];
const NET_READ: &[Capability] = &[Net, FsRead];
const NET_WRITE: &[Capability] = &[Net, FsWrite];
const PROCESS: &[Capability] = &[Process];
const KV: &[Capability] = &[Kv];
const WASM: &[Capability] = &[Wasm];
const WASM_NET: &[Capability] = &[Wasm, Net];
const SYSTEM: &[Capability] = &[System];
const SYSTEM_PROCESS: &[Capability] = &[System, Process];

/// Every admitted host op. Adding one is adding a row; the contract gate then
/// checks it against the stdlib declaration and the runtime signature.
pub const HOST_OPS: &[HostOp] = &[
    // ── env: argv, the environment, the clock ──
    op("env", "args", "almide_rt_env_args", ENV),
    op("env", "get", "almide_rt_env_get", ENV),
    // `env.set` is an Almide body that refuses the pairs no environment holds
    // (#4200) before it reaches its private op `__set`.
    wrapper("env", "set", "__set", "almide_rt_env___set", ENV).result(),
    op("env", "__set", "almide_rt_env___set", ENV),
    // `env.remove` hands `__set` the value NUL, `set`'s refused value, as the
    // unset mark (#3908); `env.vars` keys and sorts `__environ`'s entries.
    wrapper("env", "remove", "__set", "almide_rt_env___set", ENV).result(),
    wrapper("env", "vars", "__environ", "almide_rt_env___environ", ENV),
    op("env", "__environ", "almide_rt_env___environ", ENV),
    // `env.cwd` reads PWD: an environment read.
    op("env", "cwd", "almide_rt_env_cwd", ENV).result(),
    op("env", "sleep_ms", "almide_rt_env_sleep_ms", CLOCK),
    // ── datetime: the two clock reads (the rest of the module is pure) ──
    op("datetime", "now", "almide_rt_datetime_now", CLOCK),
    op("datetime", "monotonic_ns", "almide_rt_datetime_monotonic_ns", CLOCK),
    // `datetime.now_ms` (R-datetime-01): the millisecond wall-clock read.
    op("datetime", "now_ms", "almide_rt_datetime_now_ms", CLOCK),
    // ── random ──
    op("random", "int", "almide_rt_random_int", ENTROPY),
    op("random", "float", "almide_rt_random_float", ENTROPY),
    op("random", "choice", "almide_rt_random_choice", ENTROPY).routed(),
    op("random", "shuffle", "almide_rt_random_shuffle", ENTROPY).routed().by_value(&[0]),
    // `random.bytes` (C-394): the OS CSPRNG on native, `random_get` on wasm.
    op("random", "bytes", "almide_rt_random_bytes", ENTROPY),
    // `uuid.v7`'s process-wide stamp: the clock it was handed, made strictly
    // increasing by the runtime's last-stamp cell.
    op("uuid", "__v7_stamp", "almide_rt_uuid___v7_stamp", CLOCK),
    // ── kv: the five leaves every public function is an Almide body over
    // (ADR-0020 §4, ADR-0040). `__begin` takes a key for an update and the
    // `__commit` that follows gives it back. Each answers a Result: a write
    // a limit refuses is an err ──
    op("kv", "__get", "almide_rt_kv___get", KV).result(),
    op("kv", "__put", "almide_rt_kv___put", KV).result(),
    op("kv", "__delete", "almide_rt_kv___delete", KV).result(),
    op("kv", "__begin", "almide_rt_kv___begin", KV).result(),
    op("kv", "__commit", "almide_rt_kv___commit", KV).result(),
    // The test runner's per-block reset (`kv.__almd_test_enter`).
    op("kv", "__scope", "almide_rt_kv___scope", KV).result(),
    // ── wasmhost: one run of a guest, its operands spread out (ADR-0043).
    // An err is a run that could not start ──
    op("wasmhost", "__os_run", "almide_rt_wasmhost___os_run", WASM).result(),
    // A run whose network a policy decides: the runtime sends what the
    // policy forwards, so the call reaches the network too (#5136).
    op("wasmhost", "__os_run_with", "almide_rt_wasmhost___os_run_with", WASM_NET).result(),
    // A guest prepared once, and its runs (#5137).
    op("wasmhost", "__os_prepare", "almide_rt_wasmhost___os_prepare", WASM).result(),
    op("wasmhost", "__os_invoke", "almide_rt_wasmhost___os_invoke", WASM).result(),
    op("wasmhost", "__os_invoke_with", "almide_rt_wasmhost___os_invoke_with", WASM_NET).result(),
    // A component on an address (#5138): bound, then served by the program's
    // own answers to what its guest asks.
    op("wasmhost", "__os_listen", "almide_rt_wasmhost___os_listen", WASM_NET).result(),
    op("wasmhost", "__serve", "almide_rt_wasmhost___serve", WASM_NET).result().by_value(&[2]),
    // ── linux: a system's first process (ADR-0044), native for Linux only ──
    op("linux", "start_workload", "almide_rt_linux_start_workload", SYSTEM_PROCESS).result(),
    op("linux", "__os_wait_workload", "almide_rt_linux___os_wait_workload", SYSTEM).result(),
    op("linux", "power_off", "almide_rt_linux_power_off", SYSTEM).result(),
    op("linux", "since_boot_ns", "almide_rt_linux_since_boot_ns", CLOCK),
    op("linux", "__os_mount", "almide_rt_linux___os_mount", SYSTEM).result(),
    op("linux", "interface_up", "almide_rt_linux_interface_up", SYSTEM).result(),
    op("linux", "__os_add_address", "almide_rt_linux___os_add_address", SYSTEM).result(),
    op("linux", "__os_set_default_route", "almide_rt_linux___os_set_default_route", SYSTEM).result(),
    // ── io ──
    op("io", "print", "almide_rt_io_print", OUT),
    // stderr rides the output capability, as the eprintln self-host does.
    op("io", "eprint", "almide_rt_io_eprint", OUT),
    // The streams' leaves under `io.write(io.stdout() | io.stderr(), b)` and
    // `io.read(io.stdin(), n)` (R-io-05).
    op("io", "__write_stdout", "almide_rt_io___write_stdout", OUT),
    op("io", "__write_stderr", "almide_rt_io___write_stderr", OUT),
    op("io", "read_line", "almide_rt_io_read_line", IN),
    op("io", "read_all", "almide_rt_io_read_all", IN),
    op("io", "__read_stdin_bytes", "almide_rt_io___read_stdin_bytes", IN),
    // ── fs: reads ──
    op("fs", "read_text", "almide_rt_fs_read_text", READ).result(),
    op("fs", "read_bytes", "almide_rt_fs_read_bytes", READ).result(),
    op("fs", "read_lines", "almide_rt_fs_read_lines", READ).result(),
    op("fs", "read_text_if_exists", "almide_rt_fs_read_text_if_exists", READ).result(),
    op("fs", "read_bytes_if_exists", "almide_rt_fs_read_bytes_if_exists", READ).result(),
    op("fs", "read_lines_if_exists", "almide_rt_fs_read_lines_if_exists", READ).result(),
    op("fs", "list_dir", "almide_rt_fs_list_dir", READ).result(),
    op("fs", "exists", "almide_rt_fs_exists", READ),
    op("fs", "stat", "almide_rt_fs_stat", READ).result(),
    op("fs", "is_dir", "almide_rt_fs_is_dir", READ),
    op("fs", "is_file", "almide_rt_fs_is_file", READ),
    op("fs", "is_symlink", "almide_rt_fs_is_symlink", READ),
    op("fs", "walk", "almide_rt_fs_walk", READ).result(),
    op("fs", "glob", "almide_rt_fs_glob", READ).result(),
    // The streaming walkers: the accumulator is handed over by value, the
    // callback is a closure the walker invokes and drops.
    op("fs", "fold_lines", "almide_rt_fs_fold_lines", READ).routed().by_value(&[1]).result(),
    op("fs", "fold_lines_chunked", "almide_rt_fs_fold_lines_chunked", READ).routed().by_value(&[2]).result(),
    op("fs", "fold_lines_range", "almide_rt_fs_fold_lines_range", READ).routed().by_value(&[3]).result(),
    op("fs", "for_each_line", "almide_rt_fs_for_each_line", READ).result(),
    op("fs", "__fallible_fold_lines", "almide_rt_fs_fold_lines_effect", READ).routed().by_value(&[1]).result(),
    op("fs", "__fallible_for_each_line", "almide_rt_fs_for_each_line_effect", READ).result(),
    // The rooted family's descriptor calls (#4084): `fs.root_*` reach them.
    op("fs", "__root_read_text", "almide_rt_fs___root_read_text", READ).result(),
    op("fs", "__root_read_bytes", "almide_rt_fs___root_read_bytes", READ).result(),
    op("fs", "__root_list_dir", "almide_rt_fs___root_list_dir", READ).result(),
    op("fs", "__root_exists", "almide_rt_fs___root_exists", READ).result(),
    // `fs.temp_dir` honours $TMPDIR (C-189): an environment read.
    op("fs", "temp_dir", "almide_rt_fs_temp_dir", ENV),
    // ── fs: writes ──
    op("fs", "write_text", "almide_rt_fs_write", WRITE).result(),
    op("fs", "write_bytes", "almide_rt_fs_write_bytes", WRITE).result(),
    op("fs", "mkdir_p", "almide_rt_fs_mkdir_p", WRITE).result(),
    op("fs", "remove_all", "almide_rt_fs_remove_all", WRITE).result(),
    op("fs", "__root_write_text", "almide_rt_fs___root_write_text", WRITE).result(),
    op("fs", "rename", "almide_rt_fs_rename", WRITE).result(),
    // Read-then-write compositions, and the unique-name creators (entropy suffix).
    op("fs", "copy", "almide_rt_fs_copy", READ_WRITE).result(),
    // A true append (#4382): opened O_APPEND, never read.
    op("fs", "append_text", "almide_rt_fs_append", WRITE).result(),
    op("fs", "append_bytes", "almide_rt_fs_append_bytes", WRITE).result(),
    op("fs", "append_text_synced", "almide_rt_fs_append_synced", WRITE).result(),
    op("fs", "append_text_private", "almide_rt_fs_append_private", WRITE).result(),
    op("fs", "remove", "almide_rt_fs_remove", WRITE).subsumes(REMOVE_KIND_STAT).result(),
    op("fs", "__root_remove", "almide_rt_fs___root_remove", WRITE).subsumes(REMOVE_KIND_STAT).result(),
    op("fs", "create_temp_dir", "almide_rt_fs_create_temp_dir", WRITE).subsumes(TEMP_NAME_ENTROPY).result(),
    op("fs", "create_temp_file", "almide_rt_fs_create_temp_file", WRITE).subsumes(TEMP_NAME_ENTROPY).result(),
    // ── http: the client (R-http-01) — get / request answer the body text,
    // get_response / send the whole response; the header-taking forms call
    // their flat-header leaf ──
    op("http", "get", "almide_http_get", NET).result(),
    wrapper("http", "request", "__request", "almide_http_request", NET).result(),
    op("http", "__request", "almide_http_request", NET).result(),
    op("http", "get_response", "almide_http_get_response", NET).result(),
    wrapper("http", "send", "__request_response", "almide_http_request_response", NET).result(),
    op("http", "__request_response", "almide_http_request_response", NET).result(),
    // The call handle (#2631): start and the four verbs over it.
    wrapper("http", "start", "__call_start", "almide_rt_http___call_start", NET).result(),
    op("http", "__call_start", "almide_rt_http___call_start", NET).result(),
    // http.start_to (#5134): start, to given addresses.
    wrapper("http", "start_to", "__start_call_to", "almide_rt_http___start_call_to", NET).result(),
    op("http", "__start_call_to", "almide_rt_http___start_call_to", NET).result(),
    op("http", "poll", "almide_http_call_poll", NET),
    op("http", "read_new", "almide_http_call_read_new", NET),
    op("http", "wait", "almide_http_call_wait", NET).result(),
    op("http", "cancel", "almide_http_call_cancel", NET),
    // The listener invokes an effect-typed callback; its own return is Unit.
    op("http", "serve", "almide_rt_http_serve", NET).by_value(&[1]),
    // `http.serve_with_limits`, its `ServeLimits` as the record's fields (C-475).
    op("http", "__serve_with", "almide_rt_http___serve_with", NET).by_value(&[1]),
    // `http.serve_keep_alive`: the same fields, then `keep_alive_ms`.
    op("http", "__serve_keep_alive", "almide_rt_http___serve_keep_alive", NET).by_value(&[1]),
    // ── process and sockets: borrowed inputs, freshly owned results ──
    op("process", "exec", "almide_rt_process_exec", PROCESS).result(),
    op("process", "kill", "almide_rt_process_kill", PROCESS).result(),
    op("process", "__os_output", "almide_rt_process___os_output", PROCESS).result(),
    op("process", "__os_run", "almide_rt_process___os_run", PROCESS).result(),
    op("process", "__os_start", "almide_rt_process___os_start", PROCESS).result(),
    op("process", "__os_poll", "almide_rt_process___os_poll", PROCESS).result(),
    op("process", "__os_wait", "almide_rt_process___os_wait", PROCESS).result(),
    op("process", "__os_stop", "almide_rt_process___os_stop", PROCESS).result(),
    op("process", "__os_read_new", "almide_rt_process___os_read_new", PROCESS),
    op("process", "__os_child_pid", "almide_rt_process___os_child_pid", PROCESS),
    op("process", "pid", "almide_rt_process_pid", ENV),
    // The path of this program's executable (#5127), read as env.cwd is.
    op("process", "current_exe", "almide_rt_process_current_exe", ENV).result(),
    op("net", "__os_tcp_connect", "almide_rt_net___os_tcp_connect", NET).result(),
    op("net", "__os_tcp_read", "almide_rt_net___os_tcp_read", NET).result(),
    op("net", "__os_tcp_write", "almide_rt_net___os_tcp_write", NET).result(),
    op("net", "__os_tcp_close", "almide_rt_net___os_tcp_close", NET).result(),
    op("net", "__os_tcp_is_open", "almide_rt_net___os_tcp_is_open", NET),
    op("net", "__os_tcp_read_timeout", "almide_rt_net___os_tcp_read_timeout", NET).result(),
    op("net", "__os_tcp_set_timeout", "almide_rt_net___os_tcp_set_timeout", NET).result(),
    op("net", "__os_tcp_available", "almide_rt_net___os_tcp_available", NET).result(),
    op("net", "__os_tcp_listen", "almide_rt_net___os_tcp_listen", NET).result(),
    op("net", "__os_tcp_local_port", "almide_rt_net___os_tcp_local_port", NET).result(),
    op("net", "__os_tcp_accept", "almide_rt_net___os_tcp_accept", NET).result(),
    op("net", "__os_tcp_close_listener", "almide_rt_net___os_tcp_close_listener", NET).result(),
    op("net", "__os_udp_bind", "almide_rt_net___os_udp_bind", NET).result(),
    op("net", "__os_udp_local_port", "almide_rt_net___os_udp_local_port", NET).result(),
    op("net", "__os_udp_send_to", "almide_rt_net___os_udp_send_to", NET).result(),
    op("net", "__os_udp_recv_from", "almide_rt_net___os_udp_recv_from", NET).result(),
    op("net", "__os_udp_close", "almide_rt_net___os_udp_close", NET).result(),
    op("net", "__os_lookup_host", "almide_rt_net___os_lookup_host", NET).result(),
    // ── unix: Unix-domain sockets and shared-memory files (R-unix-01) ──
    // Native-only (no WASI floor: a stock wasm artifact refuses them, E081);
    // the embedded wasm host serves the same core as interim ops 104..=116.
    // The native render serves them from the runtime's `unix` module as the
    // NATIVE UNIX HOST CALLS (proofs/TRUSTED_BASE.md). Every op is local
    // inter-process I/O, counted as `Net` like the tcp ops above; the ones
    // that reach a file entry count its fs capability too (C-460): connect
    // looks the socket file up, listen and shm_create make a file.
    op("unix", "__os_connect", "almide_rt_unix___os_connect", NET_READ).result(),
    op("unix", "__os_listen", "almide_rt_unix___os_listen", NET_WRITE).result(),
    op("unix", "__os_accept", "almide_rt_unix___os_accept", NET).result(),
    op("unix", "__os_send", "almide_rt_unix___os_send", NET).result(),
    op("unix", "__os_recv", "almide_rt_unix___os_recv", NET).result(),
    op("unix", "__os_take_fds", "almide_rt_unix___os_take_fds", NET),
    op("unix", "__os_wait", "almide_rt_unix___os_wait", NET).result(),
    op("unix", "__os_close", "almide_rt_unix___os_close", NET).result(),
    op("unix", "__os_shm_create", "almide_rt_unix___os_shm_create", WRITE).result(),
    op("unix", "__os_shm_resize", "almide_rt_unix___os_shm_resize", NET).result(),
    op("unix", "__os_shm_write", "almide_rt_unix___os_shm_write", NET).result(),
    op("unix", "__os_shm_read", "almide_rt_unix___os_shm_read", NET).result(),
    // ── testing: assert_aborts's site pair (ADR-0029, #3792), test builds only ──
    // The child run starts a child — a re-exec of the native test binary, a
    // fresh instance on the embedded host (op 117) — so it counts Process. The
    // selector reads how this run was launched (ALMIDE_ABORT_SITE natively,
    // op 118 on the embedded host): an environment read.
    op("testing", "__abort_site_run", "almide_rt_test_abort_site_run", PROCESS).runner(
        "the child that runs only the site the test wrote; ADR-0041's review charges a test helper's inside to no table",
    ),
    op("testing", "__abort_site_selected", "almide_rt_test_abort_site_selected", ENV),
];

/// The NATIVE FS HOST CALLS (#4006 class E; proofs/TRUSTED_BASE.md, "Native
/// fs host calls"; owner ruling 2026-11-05): the runtime fs functions a
/// natively rendered program may call as TRUSTED host calls, the way the wasm
/// leg calls its host's fs imports. A call to one carries the runtime's whole
/// `fs` module (`native_floor::take_fs_host_module`); a floor body outside this
/// list that reaches the module is refused, and the native-calls witness
/// records every host call by its index here, which `proofs/NativeCalls.v`
/// (`native_fs_host_calls`) and almide-verify hold to this same list.
/// Append-only in index order: the index is the witness's host id.
pub const NATIVE_FS_HOST_CALLS: &[&str] = &[
    "almide_rt_fs_read_text",
    "almide_rt_fs_read_bytes",
    "almide_rt_fs_read_lines",
    "almide_rt_fs_read_text_if_exists",
    "almide_rt_fs_list_dir",
    "almide_rt_fs_exists",
    "almide_rt_fs_is_dir",
    "almide_rt_fs_is_file",
    "almide_rt_fs_is_symlink",
    "almide_rt_fs_walk",
    "almide_rt_fs_glob",
    "almide_rt_fs___root_read_text",
    "almide_rt_fs___root_read_bytes",
    "almide_rt_fs___root_list_dir",
    "almide_rt_fs___root_exists",
    "almide_rt_fs_temp_dir",
    "almide_rt_fs_write",
    "almide_rt_fs_write_bytes",
    "almide_rt_fs_mkdir_p",
    "almide_rt_fs_remove_all",
    "almide_rt_fs___root_write_text",
    "almide_rt_fs_rename",
    "almide_rt_fs_copy",
    "almide_rt_fs_append",
    "almide_rt_fs_append_bytes",
    "almide_rt_fs_remove",
    "almide_rt_fs___root_remove",
    "almide_rt_fs_create_temp_dir",
    "almide_rt_fs_create_temp_file",
    "almide_rt_fs_read_bytes_if_exists",
    "almide_rt_fs_read_lines_if_exists",
    "almide_rt_fs_stat",
    "almide_rt_fs_fold_lines",
    "almide_rt_fs_for_each_line",
    "almide_rt_fs_fold_lines_effect",
    "almide_rt_fs_for_each_line_effect",
    "almide_rt_fs_fold_lines_range",
    "almide_rt_fs_fold_lines_chunked",
    "almide_rt_fs_append_synced",
    "almide_rt_fs_append_private",
];

/// The NATIVE UNIX HOST CALLS (proofs/TRUSTED_BASE.md, "Native unix host
/// calls"; owner ruling 2026-11-10, moved before rc1 on 2026-11-13): the
/// runtime unix functions a natively rendered program may call as TRUSTED
/// host calls, the same code the embedded wasm host already serves as its
/// interim ops 104..=116. A call to one carries the runtime's whole `unix`
/// module, exactly as an fs host call carries `fs`. Append-only in index
/// order: the witness id is `NATIVE_FS_HOST_CALLS.len()` + this index.
pub const NATIVE_UNIX_HOST_CALLS: &[&str] = &[
    "almide_rt_unix___os_connect",
    "almide_rt_unix___os_listen",
    "almide_rt_unix___os_accept",
    "almide_rt_unix___os_send",
    "almide_rt_unix___os_recv",
    "almide_rt_unix___os_close",
    "almide_rt_unix___os_wait",
    "almide_rt_unix___os_take_fds",
    "almide_rt_unix___os_shm_create",
    "almide_rt_unix___os_shm_resize",
    "almide_rt_unix___os_shm_write",
    "almide_rt_unix___os_shm_read",
];

/// The native host-call classes, in witness-id order: each runtime module a
/// natively rendered program calls as a trusted host and the calls named for
/// it. A host call's witness id is its index in the classes' lists laid end
/// to end in this order (`proofs/NativeCalls.v`, `native_host_calls`).
pub const NATIVE_HOST_CLASSES: &[(&str, &[&str])] =
    &[("fs", NATIVE_FS_HOST_CALLS), ("unix", NATIVE_UNIX_HOST_CALLS)];

/// The NATIVE ROW HOST CALLS (decision row verify.native-calls-hosts): every
/// other capability module's host ops, as the render serves them from the
/// runtime floor — derived from [`HOST_OPS`], never listed by hand: per module
/// of [`CAP_MODULES`] that has no class above, in that order, the runtime
/// symbol of each of its rows in table order (once). Their ids follow the
/// classes' (`proofs/NativeCalls.v` `native_row_host_calls`, almide-verify's
/// copy; `tests/native_fs_host_calls_test.rs` holds the copies to this
/// derivation). A call to one is recorded by its ROW's id — a routed twin or a
/// refusal twin is the same operation, as a Send-free twin is for fs — so
/// every host op of these modules is judged, none skipped for want of a class.
pub fn native_row_host_calls() -> &'static [&'static str] {
    static ROWS: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
    ROWS.get_or_init(|| {
        let mut out: Vec<&'static str> = Vec::new();
        for m in CAP_MODULES.iter().filter(|m| native_host_class(m).is_none()) {
            for row in HOST_OPS.iter().filter(|o| o.module == *m) {
                if !out.contains(&row.symbol) {
                    out.push(row.symbol);
                }
            }
        }
        out
    })
}

/// How many host calls the classes and the row calls name: the first
/// out-of-range witness id.
pub fn native_host_call_count() -> usize {
    NATIVE_HOST_CLASSES.iter().map(|(_, calls)| calls.len()).sum::<usize>() + native_row_host_calls().len()
}

/// The witness id of a native host call to `row` whose render calls the
/// runtime `symbol` (`None`: the floor declares no body for the call). A
/// class module's call is named by the symbol the render calls (an unnamed
/// one, or none, gets the out-of-range id the checker rejects); any other
/// module's by its row's own symbol in [`native_row_host_calls`].
pub fn native_host_id_of_call(row: &HostOp, symbol: Option<&str>) -> usize {
    let id = match native_host_class(row.module) {
        Some(_) => symbol.and_then(native_host_id),
        None => native_host_id(row.symbol),
    };
    id.unwrap_or_else(native_host_call_count)
}

/// The named calls of the native host class served by runtime `module`.
pub fn native_host_class(module: &str) -> Option<&'static [&'static str]> {
    NATIVE_HOST_CLASSES.iter().find(|(m, _)| *m == module).map(|(_, calls)| *calls)
}

/// Is the runtime `symbol` one of the [`NATIVE_FS_HOST_CALLS`]?
pub fn is_native_fs_host_call(symbol: &str) -> bool {
    native_fs_host_id(symbol).is_some()
}

/// The witness id of the native fs host call `symbol`: its index in
/// [`NATIVE_FS_HOST_CALLS`].
pub fn native_fs_host_id(symbol: &str) -> Option<usize> {
    NATIVE_FS_HOST_CALLS.iter().position(|s| *s == symbol)
}

/// The witness id of the native host call `symbol`, of any class: its index
/// in the classes' lists laid end to end ([`NATIVE_HOST_CLASSES`]), then the
/// row calls ([`native_row_host_calls`]).
pub fn native_host_id(symbol: &str) -> Option<usize> {
    let mut base = 0;
    for calls in NATIVE_HOST_CLASSES.iter().map(|(_, c)| *c).chain([native_row_host_calls()]) {
        if let Some(i) = calls.iter().position(|s| *s == symbol) {
            return Some(base + i);
        }
        base += calls.len();
    }
    None
}

/// The modules whose surface reaches the host. Each one's `@intrinsic`s form
/// the audited matrix; a stdlib module outside this list must be wholly pure
/// (`crate::purity::is_pure_module`). Read from the modules' own `// @module`
/// lines (#5148): the ones with effects, and the pure ones that declare
/// `host_calls`.
pub use almide_lang::stdlib_info::HOST_CALL_MODULES as CAP_MODULES;

/// The capability-module intrinsics that are NEITHER a host op NOR pure: they
/// are refused by the lowering outright, so they never reach a certificate.
/// `"*"` covers the rest of a module (a row or a pure admission still wins).
pub const WALLED: &[(&str, &str, &str)] = &[
    ("process", "exit", "exit lowers as the ProcExit prim, not an ordinary returning call"),
];

/// The typed-twin suffixes a ROUTED row's call name can carry
/// (`lower::list_heap_call_name`): random's element twins and the fold walkers'
/// accumulator twins. Every row can also carry the `_x` refusal twin.
pub const ROUTED_SUFFIXES: &[&str] = &["_str", "_pair", "_msi", "_ls", "_i", "_s"];

/// The row for `<module>.<func>`, if it is an admitted host op.
pub fn host_op(module: &str, func: &str) -> Option<&'static HostOp> {
    HOST_OPS.iter().find(|o| o.module == module && o.func == func)
}

/// The row an EMITTED `CallFn` name resolves to: the row itself, a routed
/// row's typed twin, or any row's `_x` refusal twin.
pub fn host_op_for_call_name(name: &str) -> Option<&'static HostOp> {
    let (module, func) = name.split_once('.')?;
    if let Some(row) = host_op(module, func) {
        return Some(row);
    }
    HOST_OPS.iter().filter(|o| o.module == module).find(|o| {
        let Some(rest) = func.strip_prefix(o.func) else { return false };
        rest == "_x" || (o.routed && ROUTED_SUFFIXES.contains(&rest))
    })
}

/// The capabilities a `CallFn` to the dotted `name` reaches as a host op.
pub fn host_op_capabilities(name: &str) -> &'static [Capability] {
    host_op_for_call_name(name).map_or(&[], |o| o.caps)
}

/// One matrix cell: how a capability-module function reaches the lowering.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cell {
    /// A row of [`HOST_OPS`]: admitted, capabilities counted.
    HostOp,
    /// Admitted by `crate::purity`: reaches no host capability.
    Pure,
    /// Refused by the lowering ([`WALLED`]).
    Walled,
    /// None of the above — a hole the contract gate reports.
    Unclassified,
}

/// The matrix cell of `<module>.<func>`.
pub fn classify(module: &str, func: &str) -> Cell {
    if host_op(module, func).is_some() {
        Cell::HostOp
    } else if crate::purity::is_pure(module, func) {
        Cell::Pure
    } else if WALLED.iter().any(|(m, f, _)| *m == module && (*f == func || *f == "*")) {
        Cell::Walled
    } else {
        Cell::Unclassified
    }
}

/// Is the emitted dotted `name` a call into a capability module that the
/// certificate does NOT account for — neither a host op (capabilities
/// counted) nor a pure function? The corpus classifier refuses any lowered
/// function holding one; it is the accept-but-unsafe case.
pub fn is_uncounted_host_call(name: &str) -> bool {
    let Some((module, func)) = name.split_once('.') else { return false };
    if host_op_for_call_name(name).is_some() {
        return false;
    }
    let base = func.strip_suffix("_x").unwrap_or(func);
    if !CAP_MODULES.contains(&module) {
        // Any other module (decision row purity.host-ops-classify): a stdlib
        // call whose serving body reaches a floor host op (`@prim_op(host)`,
        // directly or through what it calls) and has no host-op row is
        // uncounted — read off the bodies, never the module's list. A user
        // module's call has no stdlib body and is scanned on its own.
        return almide_ir::host_reach::stdlib_fn_reaches_host(module, base);
    }
    !crate::purity::is_pure(module, base)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_unique_never_pure_and_never_walled() {
        for (i, a) in HOST_OPS.iter().enumerate() {
            assert!(!crate::purity::is_pure(a.module, a.func), "{}.{} is a host op and pure", a.module, a.func);
            assert!(CAP_MODULES.contains(&a.module), "{}.{}: module not in CAP_MODULES", a.module, a.func);
            assert!(!a.caps.is_empty(), "{}.{} reaches no capability", a.module, a.func);
            for b in &HOST_OPS[i + 1..] {
                assert!(!(a.module == b.module && a.func == b.func), "{}.{} listed twice", a.module, a.func);
            }
        }
    }

    /// The clock readers of #3302 count Clock; the structural leg's mapping holds.
    #[test]
    fn the_clock_readers_count_clock() {
        for name in ["datetime.now", "datetime.monotonic_ns", "datetime.now_ms", "env.sleep_ms"] {
            assert_eq!(host_op_capabilities(name), &[Capability::Clock], "{name}");
        }
        assert_eq!(host_op_capabilities("env.__set"), &[Capability::CliArgs]);
        assert_eq!(host_op_capabilities("http.get"), &[Capability::Net]);
        assert_eq!(host_op_capabilities("fs.copy"), &[Capability::FsRead, Capability::FsWrite]);
    }

    /// testing.assert_aborts's site pair (ADR-0029, #3792) is admitted: the
    /// child run counts Process (ADR-0025's child-start id, 10), the selector
    /// reads the launch environment and counts CliArgs.
    #[test]
    fn the_abort_site_pair_is_admitted_and_counted() {
        assert_eq!(classify("testing", "__abort_site_run"), Cell::HostOp);
        assert_eq!(classify("testing", "__abort_site_selected"), Cell::HostOp);
        assert_eq!(host_op_capabilities("testing.__abort_site_run"), &[Capability::Process]);
        assert!(HOST_OPS.iter().any(|o| o.func == "__abort_site_run" && o.runner.is_some()));
        assert_eq!(host_op_capabilities("testing.__abort_site_selected"), &[Capability::CliArgs]);
        assert_eq!(Capability::Process.id(), 10, "the wasm projection's cap::PROC");
        assert!(!is_uncounted_host_call("testing.__abort_site_run"));
    }

    #[test]
    fn routed_twins_resolve_and_nothing_else_does() {
        assert_eq!(host_op_for_call_name("random.choice_str").map(|o| o.func), Some("choice"));
        assert_eq!(host_op_for_call_name("fs.fold_lines_msi").map(|o| o.func), Some("fold_lines"));
        assert_eq!(host_op_for_call_name("fs.__fallible_fold_lines_x").map(|o| o.func), Some("__fallible_fold_lines"));
        assert_eq!(host_op_for_call_name("fs.read_bytes").map(|o| o.func), Some("read_bytes"));
        assert_eq!(host_op_for_call_name("env.sleep_ms_x").map(|o| o.func), Some("sleep_ms"));
        // An unrouted row takes no typed suffix, and a pure fn never resolves.
        assert!(host_op_for_call_name("env.sleep_ms_str").is_none());
        assert!(host_op_for_call_name("http.header").is_none());
        assert!(host_op_for_call_name("list.map").is_none());
    }

    #[test]
    fn an_uncounted_host_call_is_reported() {
        // A walled or unknown capability-module call, emitted anyway, is uncounted.
        assert!(is_uncounted_host_call("process.unregistered_host"));
        assert!(!is_uncounted_host_call("process.exec"));
        assert!(is_uncounted_host_call("net.tcp_connect"));
        assert!(is_uncounted_host_call("env.some_future_reader"));
        // Host ops, pure fns and non-capability modules are accounted for.
        assert!(!is_uncounted_host_call("env.sleep_ms"));
        assert!(!is_uncounted_host_call("datetime.add_days"));
        assert!(!is_uncounted_host_call("http.header"));
        assert!(!is_uncounted_host_call("list.map"));
    }

    /// The call site counts the op's capability: an effect fn that reaches `Net`
    /// without declaring it is not caps-verified.
    #[test]
    fn the_capability_witness_counts_a_host_call() {
        let call = |name: &str| crate::Op::CallFn { dst: None, name: name.into(), args: Vec::new(), result: None };
        let f = crate::MirFunction {
            name: "f".into(),
            ops: vec![call("http.get"), call("env.__set"), call("datetime.now"), call("list.len")],
            declared_caps: vec![Capability::Stdout, Capability::CliArgs],
            ..Default::default()
        };
        let w = crate::certificate::cap_witness(&f);
        assert_eq!(w.used, vec![Capability::Net, Capability::CliArgs, Capability::Clock]);
        assert!(!w.used.iter().all(|c| w.allowed.contains(c)), "Net/Clock undeclared: the bound must not hold");
    }
}
