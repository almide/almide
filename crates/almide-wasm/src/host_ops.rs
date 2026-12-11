//! The embedded-host op number space (#4338): every op an `almide.fs_call`
//! carries belongs to exactly one family, and every family's range is
//! declared HERE, once. The guest emitter, the stock-WASI transform and the
//! embedded host read their ranges from these constants, so a family exists
//! only through this table.
//!
//! [`FAMILIES`] is generated from the declarations by the macro (no second
//! list to keep in step), and the build refuses two families that share an
//! op: the const assertion below fails to compile. Two PRs that both took
//! 140..=145 (the udp family and the `process.start` child) were caught only
//! by reading the diffs; with the table, the second one does not build.
//!
//! A one-op family is a range of one. A retired op stays inside its family's
//! range, so its number is never handed to another family.

use std::ops::RangeInclusive;

macro_rules! op_families {
    ($($(#[$doc:meta])* $name:ident = $lo:literal ..= $hi:literal => $caps:expr;)*) => {
        $( $(#[$doc])* pub const $name: RangeInclusive<i32> = $lo..=$hi; )*
        /// Every family declared above, by name, in declaration order —
        /// generated from the declarations themselves.
        pub const FAMILIES: &[(&str, RangeInclusive<i32>)] = &[$((stringify!($name), $name)),*];
        /// What each family's ops reach, aligned with [`FAMILIES`]: the same
        /// declarations, so a family cannot exist without its capabilities.
        pub const FAMILY_CAPS: &[OpCaps] = &[$($caps),*];
    };
}

/// The host capabilities (`cert_project::cap` ids) an op of a family reaches:
/// the call-graph certificate's capability witness reads them (#4338 — the
/// op table and the capability table are one declaration).
#[derive(Clone, Copy)]
pub enum OpCaps {
    /// Every op of the family reaches exactly these.
    All(&'static [u32]),
    /// A family whose ops differ: the capabilities per op, `None` for a
    /// retired or unassigned op (the projector's sentinel).
    PerOp(fn(i32) -> Option<&'static [u32]>),
}

use crate::cert_project::cap::{CLOCK, ENTROPY, ENV, FS_READ, FS_WRITE, KV as CAP_KV, NET, PROC as CAP_PROC, STDIN, STDOUT, WASM};

/// The first block's ops (fs.rs, fs_meta.rs).
fn fs_core_caps(op: i32) -> Option<&'static [u32]> {
    Some(match op {
        1 | 4..=6 | 11..=14 | 22..=25 | 38 | 39 => &[FS_READ],
        2 | 3 | 7..=10 | 15 | 16 | 20 | 21 => &[FS_WRITE],
        19 => &[FS_READ, FS_WRITE],
        26 | 28 | 29 | 33 | 37 => &[ENV],
        // env.os (C-189) is declared a plain `fn`: the host answers the
        // platform's fixed name ("wasi" on wasm), no environment read, so the
        // op reaches no capability — what the checker admits in a plain fn,
        // the certificate admits too (a test below holds the declaration).
        27 => &[],
        30 => &[STDOUT],
        32 => &[ENTROPY],
        34 | 36 => &[CLOCK],
        35 => &[STDIN],
        _ => return None,
    })
}

/// The http string client: 50 (framed raw-bytes http) is retired.
fn http_string_caps(op: i32) -> Option<&'static [u32]> {
    (op != 50).then_some(&[NET][..])
}

/// The http call handle's ops (#2633): open, state, wait, read, cancel and
/// step reach the network. 59 is the handle's DROP — the release routine the
/// emitter runs wherever the last copy of an `HttpCall` dies, in any function,
/// as native runs `Drop` (#4877). It only cancels and forgets a call the
/// program already opened, charged `NET` at its open (53) in the `effect fn`
/// that made it; a plain fn that lets a handle it was handed go out of scope
/// reaches no capability, which is what the checker admits.
fn http_call_caps(op: i32) -> Option<&'static [u32]> {
    Some(if op == crate::fs_meta::OP_HTTP_CALL_DROP { &[] } else { &[NET] })
}

/// testing.assert_aborts's site pair (ADR-0029, #3792): op 117 runs a site
/// on a fresh instance — a child, the native leg's re-exec — and op 118
/// reads which site this instance was launched to run.
/// The unix family (ops 104..=116, `net_call.rs`): `connect` (104) looks the
/// socket file up, `listen` (105) makes it, `shm_create` (113) makes its
/// backing file and reaches no network (C-460); the rest act on an open
/// descriptor.
fn unix_shm_caps(op: i32) -> Option<&'static [u32]> {
    Some(match op {
        104 => &[NET, FS_READ],
        105 => &[NET, FS_WRITE],
        113 => &[FS_WRITE],
        106..=116 => &[NET],
        _ => return None,
    })
}

fn abort_site_caps(op: i32) -> Option<&'static [u32]> {
    Some(if op == 117 { &[CAP_PROC] } else { &[ENV] })
}

/// The rooted family's descriptor ops (#4084, fs_root.rs): read text, read
/// bytes, list, exists read; write text and remove write.
fn fs_root_caps(op: i32) -> Option<&'static [u32]> {
    Some(if op >= 124 { &[FS_WRITE] } else { &[FS_READ] })
}

/// `run_with`'s start (159) and `invoke_with`'s (168) let the host send what
/// the policy forwards, so each reaches the network beside running the guest; the rest of the family
/// runs the guest only.
fn wasmhost_caps(op: i32) -> Option<&'static [u32]> {
    Some(if matches!(op, 159 | 168..=170) { &[WASM, NET] } else { &[WASM] })
}

/// `output_bytes` (162) starts a child; `spawn_detached` (163) starts one
/// and creates or appends to its log file.
fn proc_bytes_caps(op: i32) -> Option<&'static [u32]> {
    Some(if op == 163 { &[CAP_PROC, FS_WRITE] } else { &[CAP_PROC] })
}

/// The capabilities `op` reaches, from its family's declaration; `None` for
/// an op no family declares (or one its family leaves unassigned).
pub fn caps_of(op: i32) -> Option<&'static [u32]> {
    let i = FAMILIES.iter().position(|(_, r)| r.contains(&op))?;
    match FAMILY_CAPS[i] {
        OpCaps::All(c) => Some(c),
        OpCaps::PerOp(f) => f(op),
    }
}

op_families! {
    /// The first block: fs, env, args, the raw stdout, entropy, cwd, the wall
    /// clock, stdin, sleep, env.set, fs.stat / fs.glob (fs.rs, fs_meta.rs).
    /// 17 / 18 are retired inside it.
    FS_CORE = 1..=39 => OpCaps::PerOp(fs_core_caps);
    /// The fan prefetch protocol.
    FAN_PREFETCH = 40..=42 => OpCaps::All(&[FS_READ]);
    /// The http string client and the framed requests (50 retired).
    HTTP_STRING = 43..=50 => OpCaps::PerOp(http_string_caps);
    /// fs.fold_lines / fs.for_each_line.
    FS_LINES = 51..=52 => OpCaps::All(&[FS_READ]);
    /// The http call handle (#2633).
    HTTP_CALL = 53..=59 => OpCaps::PerOp(http_call_caps);
    /// The monotonic clock (also the fuel meter's deadline clock).
    CLOCK_MONO = 60..=60 => OpCaps::All(&[CLOCK]);
    /// The bounded line walks and the raw-bytes readers.
    FS_RANGE = 61..=64 => OpCaps::All(&[FS_READ]);
    /// The full-response http leaf (ADR-0023 step 4).
    HTTP_RESPONSE = 65..=65 => OpCaps::All(&[NET]);
    /// fs.append_bytes: op 16's true append under its own call name
    /// ([`FS_APPEND_BYTES_CALL`], #4382).
    FS_APPEND_BYTES = 66..=66 => OpCaps::All(&[FS_WRITE]);
    /// fs.append_text_synced (#5132): op 16's append, then a data sync.
    FS_APPEND_SYNCED = 164..=164 => OpCaps::All(&[FS_WRITE]);
    /// http.serve's bind / next / reply (#2650).
    SERVE = 70..=72 => OpCaps::All(&[NET]);
    /// The raw stderr append (#2769).
    STDERR_RAW = 73..=73 => OpCaps::All(&[STDOUT]);
    /// The instance-parallel fan offer (#3003). It reaches nothing itself: the
    /// chunk it runs is the program's own exported function, counted where the
    /// call graph reaches it.
    FAN_PAR = 74..=74 => OpCaps::All(&[]);
    /// The contained serve loop (#4203).
    SERVE_RUN = 75..=75 => OpCaps::All(&[NET]);
    /// A deliberate exit's mark (#4203).
    EXIT_MARK = 76..=76 => OpCaps::All(&[]);
    /// env.vars' environ frames (#3908).
    ENV_VARS = 77..=77 => OpCaps::All(&[ENV]);
    /// `almide:process/spawn`'s enum op, case index = op − 80 (ADR-0025).
    PROC = 80..=90 => OpCaps::All(&[CAP_PROC]);
    /// The tcp family (#3620).
    TCP = 91..=103 => OpCaps::All(&[NET]);
    /// The interim unix-socket and shm ops (#3620): inter-process channels,
    /// accounted as the network capability; the ones that reach a file entry
    /// count its fs capability too (C-460).
    UNIX_SHM = 104..=116 => OpCaps::PerOp(unix_shm_caps);
    /// `testing.assert_aborts`'s site pair (ADR-0029).
    ABORT_SITE = 117..=118 => OpCaps::PerOp(abort_site_caps);
    /// The rooted fs family by descriptor (#4084).
    FS_ROOT = 120..=125 => OpCaps::PerOp(fs_root_caps);
    /// udp and name lookup (#4306).
    UDP = 140..=145 => OpCaps::All(&[NET]);
    /// The `process.start` child (#4308): the WIT cases after `run-with`.
    PROC_CHILD = 146..=151 => OpCaps::All(&[CAP_PROC]);
    /// `kv`'s get / put / delete / begin / commit and the test runner's
    /// per-block reset (ADR-0020 §4, ADR-0040, #2699): the embedded host
    /// keeps the stores; no stock artifact carries them.
    KV = 152..=157 => OpCaps::All(&[CAP_KV]);
    /// `wasmhost` (ADR-0043): a WebAssembly guest run on the host's own
    /// wasmtime, the engine native runs — `run` (158), and `run_with`'s start
    /// (159), next question (160) and answer (161). A stock artifact carries
    /// them as the private `almide:wasmhost/run` import, which a stock runtime
    /// refuses at load.
    WASMHOST = 158..=161 => OpCaps::PerOp(wasmhost_caps);
    /// `wasmhost`'s prepared guests (#5137): `prepare` (166), `invoke` (167)
    /// and `invoke_with`'s start (168), whose run is answered with 160 and
    /// 161. Carried and refused as [`WASMHOST`] is.
    WASMHOST_PREPARED = 166..=168 => OpCaps::PerOp(wasmhost_caps);
    /// `wasmhost`'s served component (#5138): `listen` (169) and `serve`
    /// (170), answered with 160 and 161. Carried and refused as [`WASMHOST`]
    /// is.
    WASMHOST_SERVED = 169..=170 => OpCaps::PerOp(wasmhost_caps);
    /// `http.start_to` (#5134): op 53's open, connecting only to the
    /// addresses the frame leads with. The embedded host serves it with
    /// native's call core; no stock artifact carries it (the function is
    /// declared `@targets(native, embedded)`: wasi:http picks its own address).
    HTTP_CALL_TO = 165..=165 => OpCaps::All(&[NET]);
    /// The subprocess ops a text operand cannot carry (#5129, #5128):
    /// `process.output_bytes` (162, Bytes in and out) and
    /// `process.spawn_detached` (163, which also opens its log for append).
    /// Each a Bytes frame in and out, served by the embedded host alone with
    /// native's core (host_process.rs); both functions are declared
    /// `@targets(native, embedded)`, so no stock artifact carries them.
    PROC_BYTES = 162..=163 => OpCaps::PerOp(proc_bytes_caps);
}

/// The call [`FS_APPEND_BYTES`] answers for: every leg's error names it,
/// declared here beside its op rather than in a table of fs call names.
pub const FS_APPEND_BYTES_CALL: &str = "fs.append_bytes";

/// The call [`FS_APPEND_SYNCED`] answers for (#5132): every leg's error names
/// it, declared beside its op as [`FS_APPEND_BYTES_CALL`] is.
pub const FS_APPEND_SYNCED_CALL: &str = "fs.append_text_synced";

/// The first pair of families (indexes into [`FAMILIES`]) that share an op,
/// or that declare an empty range (it is reported as overlapping itself).
pub const fn first_overlap(f: &[(&str, RangeInclusive<i32>)]) -> Option<(usize, usize)> {
    let mut i = 0;
    while i < f.len() {
        if *f[i].1.start() > *f[i].1.end() {
            return Some((i, i));
        }
        let mut j = i + 1;
        while j < f.len() {
            if *f[i].1.start() <= *f[j].1.end() && *f[j].1.start() <= *f[i].1.end() {
                return Some((i, j));
            }
            j += 1;
        }
        i += 1;
    }
    None
}

const _: () = assert!(
    first_overlap(FAMILIES).is_none(),
    "two host op families claim the same op, or a family is empty (#4338): see host_ops::FAMILIES"
);

/// The families whose ops need `wasi:sockets`: the tcp family (#3620) and
/// udp with name lookup (#4306). WASI preview 1 has no sockets, so a build
/// whose op set names one of them ships as the WASI 0.3 component (the
/// net/tcp design step 4) — the routing reads these ranges, never a name.
pub const SOCKET_FAMILIES: &[RangeInclusive<i32>] = &[TCP, UDP];

/// Whether `ops` names an op of a [`SOCKET_FAMILIES`] family.
pub fn names_socket_op<'a>(ops: impl IntoIterator<Item = &'a i32>) -> bool {
    ops.into_iter().any(|op| SOCKET_FAMILIES.iter().any(|f| f.contains(op)))
}

/// The http client families: the string and framed client (#1710), the
/// full-response client (ADR-0023 step 4) and the call handle (§4.3).
/// WASI preview 1 has no http either, so a build whose op set names one of
/// them ships as the WASI 0.3 component, over `wasi:http` (the same
/// routing as [`SOCKET_FAMILIES`]).
pub const HTTP_CLIENT_FAMILIES: &[RangeInclusive<i32>] = &[HTTP_STRING, HTTP_RESPONSE, HTTP_CALL];

/// Whether `ops` names an op of an [`HTTP_CLIENT_FAMILIES`] family.
pub fn names_http_client_op<'a>(ops: impl IntoIterator<Item = &'a i32>) -> bool {
    ops.into_iter().any(|op| HTTP_CLIENT_FAMILIES.iter().any(|f| f.contains(op)))
}

/// Whether `ops` names an op only the WASI 0.3 command component can
/// serve on a stock runtime: a socket or an http client op.
pub fn names_component_op<'a>(ops: impl IntoIterator<Item = &'a i32>) -> bool {
    ops.into_iter().any(|op| SOCKET_FAMILIES.iter().chain(HTTP_CLIENT_FAMILIES).any(|f| f.contains(op)))
}

/// The family `op` belongs to, if any.
pub fn family_of(op: i32) -> Option<&'static str> {
    FAMILIES.iter().find(|(_, r)| r.contains(&op)).map(|(n, _)| *n)
}

/// The `k`th op of `family`, refused at compile time when `k` falls past
/// the family's end (a family that grows a member grows its range here).
pub const fn nth(family: RangeInclusive<i32>, k: i32) -> i32 {
    let op = *family.start() + k;
    assert!(k >= 0 && op <= *family.end(), "op past its family's declared range (host_ops.rs)");
    op
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every family carries its capabilities (the macro makes FAMILY_CAPS
    /// from the same declarations), and every op of a family resolves —
    /// none falls to the projector's sentinel except an op its own family
    /// leaves unassigned (a retired number).
    #[test]
    fn every_family_declares_the_capabilities_its_ops_reach() {
        assert_eq!(FAMILY_CAPS.len(), FAMILIES.len());
        let unassigned: Vec<i32> = FAMILIES.iter().flat_map(|(_, r)| r.clone()).filter(|&op| caps_of(op).is_none()).collect();
        assert_eq!(unassigned, vec![17, 18, 31, 50], "only the retired / unassigned first-block and http numbers resolve to nothing");
        for (name, r) in FAMILIES {
            assert!(r.clone().any(|op| caps_of(op).is_some()), "{name} reaches no declared capability on any op");
        }
        // The families #4338 moved into the table reach the network.
        for op in TCP.chain(UNIX_SHM).chain(UDP) {
            let want: &[u32] = match op {
                // C-460: unix connect / listen reach a socket file, shm_create
                // makes its backing file and reaches no network.
                104 => &[NET, FS_READ],
                105 => &[NET, FS_WRITE],
                113 => &[FS_WRITE],
                _ => &[NET],
            };
            assert_eq!(caps_of(op), Some(want), "op {op}");
        }
        assert_eq!(caps_of(119), None, "an op no family declares");
    }

    /// env.os's op carries no capability exactly because env.os is declared
    /// a plain `fn` (stdlib/env.almd): an effect declaration there would make
    /// the empty row a hidden capability.
    #[test]
    fn the_env_os_op_is_capability_free_because_env_os_is_declared_pure() {
        // The embedded copy of stdlib/env.almd (a shipped crate never reads
        // the checkout, #3361).
        let src = almide_types::embedded::SRC_ENV;
        let decl = src.lines().find(|l| l.contains(" os(") && l.contains("fn ")).expect("env.os declared");
        assert!(!decl.contains("effect"), "env.os is declared `{decl}`: an effect fn's op must name its capability");
        assert_eq!(caps_of(crate::fs_meta::OP_ENV_OS), Some(&[][..]));
    }

    #[test]
    fn the_declared_families_are_disjoint() {
        if let Some((i, j)) = first_overlap(FAMILIES) {
            panic!("{} {:?} overlaps {} {:?}", FAMILIES[i].0, FAMILIES[i].1, FAMILIES[j].0, FAMILIES[j].1);
        }
    }

    /// The checker itself: two ranges that share an op are found, adjacent
    /// ones are not, and an empty range is refused.
    #[test]
    fn the_overlap_check_finds_a_shared_op() {
        assert_eq!(first_overlap(&[("a", 140..=145), ("b", 145..=150)]), Some((0, 1)));
        assert_eq!(first_overlap(&[("a", 140..=145), ("b", 146..=151), ("c", 1..=140)]), Some((0, 2)));
        assert_eq!(first_overlap(&[("a", 140..=145), ("b", 146..=151)]), None);
        #[allow(clippy::reversed_empty_ranges)]
        let empty = 5..=4;
        assert_eq!(first_overlap(&[("a", empty)]), Some((0, 0)));
    }
}
