//! Program text for the inspection of a function declared on fewer than
//! every target (`inspect/declared.rs`): its `@targets(...)` in
//! `stdlib/<module>.almd` names the targets it exists on (owner ruling
//! 2026-12-09), and the inspection measures exactly those. Every parity
//! program states its expected stdout in its own source (`// @expect` lines,
//! the identity family's marker), so each declared leg is judged against it,
//! one leg or several.
//!
//! Today this is `wasmhost.run` and `wasmhost.run_with`. Their size is a
//! guest module built inside the probe: a WASI 0.1 command (exports `_start`
//! and `memory`, imports `wasi_snapshot_preview1.fd_write` and `proc_exit`)
//! whose last data segment holds n bytes. The section headers depend on n
//! (LEB128 lengths, the memory's page count), so they are encoded here per
//! size and written into the probe as a hex literal; the n payload bytes are
//! appended in Almide (`string.repeat`), and `hex.decode` turns the whole
//! into the guest's `Bytes`.

use std::fmt::Write as _;

use super::identity::EXPECT_MARKER;
use super::Project;
use crate::rng::SplitMix64;

/// The functions this module has probes for. A function declared on fewer
/// targets that is not here is reported as not inspectable, never passed.
pub const RECIPES: &[&str] = &[
    "wasmhost.run", "wasmhost.run_with", "process.current_exe", "process.output_bytes", "process.spawn_detached", "http.start_to",
    "wasmhost.prepare", "wasmhost.invoke", "wasmhost.invoke_with", "wasmhost.listen", "wasmhost.serve",
    "wasmhost.guest", "wasmhost.answers",
    "linux.start_workload", "linux.wait_workload", "linux.power_off", "linux.since_boot_ns", "linux.mount",
    "linux.interface_up", "linux.add_address", "linux.set_default_route",
    "fs.append_text_private",
];

/// Where the guest's message is placed in its memory: directly before the
/// payload, so one iovec covers the message and the payload's first bytes.
const PAYLOAD_AT: u32 = 1024;
/// What the guest writes before its payload's first bytes.
const MESSAGE: &[u8] = b"guest ran\n";
/// How many payload bytes the guest writes after the message (fewer when
/// the payload is shorter).
const PAYLOAD_SHOWN: u64 = 8;
/// The guest's exit code (`proc_exit`), which the run reports as `Exited(3)`.
pub const GUEST_EXIT: u32 = 3;

fn uleb(mut v: u64, out: &mut Vec<u8>) {
    loop {
        let byte = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

fn sleb(mut v: i64, out: &mut Vec<u8>) {
    loop {
        let byte = (v & 0x7f) as u8;
        v >>= 7;
        let done = (v == 0 && byte & 0x40 == 0) || (v == -1 && byte & 0x40 != 0);
        if done {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

fn name(s: &str, out: &mut Vec<u8>) {
    uleb(s.len() as u64, out);
    out.extend_from_slice(s.as_bytes());
}

fn section(id: u8, body: &[u8], out: &mut Vec<u8>) {
    out.push(id);
    uleb(body.len() as u64, out);
    out.extend_from_slice(body);
}

/// `i32.store (i32.const addr) (i32.const value)`, offset 0, align 4.
fn store(addr: i64, value: i64, out: &mut Vec<u8>) {
    out.push(0x41);
    sleb(addr, out);
    out.push(0x41);
    sleb(value, out);
    out.extend_from_slice(&[0x36, 0x02, 0x00]);
}

/// The guest module of payload size `n`, up to (not including) its n
/// payload bytes: every section in full, then the data section's header,
/// its first segment (the message) and the second segment's header.
pub fn guest_prefix(n: u64) -> Vec<u8> {
    let mut m = b"\0asm\x01\0\0\0".to_vec();
    // (i32 i32 i32 i32) -> i32 ; (i32) -> () ; () -> ()
    section(1, &[0x03, 0x60, 0x04, 0x7f, 0x7f, 0x7f, 0x7f, 0x01, 0x7f, 0x60, 0x01, 0x7f, 0x00, 0x60, 0x00, 0x00], &mut m);
    let mut imports = Vec::new();
    uleb(2, &mut imports);
    for (field, ty) in [("fd_write", 0u8), ("proc_exit", 1)] {
        name("wasi_snapshot_preview1", &mut imports);
        name(field, &mut imports);
        imports.extend_from_slice(&[0x00, ty]);
    }
    section(2, &imports, &mut m);
    // One function of type 2: `_start`, function index 2 after the imports.
    section(3, &[0x01, 0x02], &mut m);
    let pages = (u64::from(PAYLOAD_AT) + n).div_ceil(65536).max(1);
    let mut memory = vec![0x01, 0x00];
    uleb(pages, &mut memory);
    section(5, &memory, &mut m);
    let mut exports = Vec::new();
    uleb(2, &mut exports);
    name("_start", &mut exports);
    exports.extend_from_slice(&[0x00, 0x02]);
    name("memory", &mut exports);
    exports.extend_from_slice(&[0x02, 0x00]);
    section(7, &exports, &mut m);
    // _start: one iovec at 0 = (message, message + shown payload bytes),
    // fd_write(1, iovs 0, 1 iovec, nwritten at 32), drop, proc_exit(3).
    let msg_at = i64::from(PAYLOAD_AT) - MESSAGE.len() as i64;
    let shown = MESSAGE.len() as i64 + n.min(PAYLOAD_SHOWN) as i64;
    let mut body = vec![0x00];
    store(0, msg_at, &mut body);
    store(4, shown, &mut body);
    body.extend_from_slice(&[0x41, 0x01, 0x41, 0x00, 0x41, 0x01, 0x41, 0x20, 0x10, 0x00, 0x1a]);
    body.push(0x41);
    sleb(i64::from(GUEST_EXIT), &mut body);
    body.extend_from_slice(&[0x10, 0x01, 0x0b]);
    let mut code = vec![0x01];
    uleb(body.len() as u64, &mut code);
    code.extend_from_slice(&body);
    section(10, &code, &mut m);
    // Data: the message at msg_at, then the payload's header at PAYLOAD_AT.
    let mut seg0 = vec![0x00, 0x41];
    sleb(msg_at, &mut seg0);
    seg0.push(0x0b);
    uleb(MESSAGE.len() as u64, &mut seg0);
    seg0.extend_from_slice(MESSAGE);
    let mut seg1 = vec![0x00, 0x41];
    sleb(i64::from(PAYLOAD_AT), &mut seg1);
    seg1.push(0x0b);
    uleb(n, &mut seg1);
    let mut data_head = Vec::new();
    uleb(2, &mut data_head);
    data_head.extend_from_slice(&seg0);
    data_head.extend_from_slice(&seg1);
    m.push(0x0b);
    uleb(data_head.len() as u64 + n, &mut m);
    m.extend_from_slice(&data_head);
    m
}

/// The whole guest of payload size `n`, every payload byte `fill` (the
/// probes build it in Almide from [`guest_expr`]; the tests check this).
#[cfg(test)]
pub fn guest_module(n: u64, fill: u8) -> Vec<u8> {
    let mut m = guest_prefix(n);
    m.extend(std::iter::repeat_n(fill, n as usize));
    m
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// The Almide expression of the guest of payload size `n` filled with
/// `fill`, a `Bytes`; an undecodable literal stops the probe.
pub fn guest_expr(n: u64, fill: u8) -> String {
    format!(
        "hex.decode(\"{}\" + string.repeat(\"{fill:02x}\", {n}))!",
        hex(&guest_prefix(n))
    )
}

/// What the guest writes to its stdout: the message, then its payload's
/// first bytes.
pub fn guest_output(n: u64, fill: u8) -> Vec<u8> {
    let mut out = MESSAGE.to_vec();
    out.extend(std::iter::repeat_n(fill, n.min(PAYLOAD_SHOWN) as usize));
    out
}

/// A policy that refuses everything the guest could ask of the network.
const REFUSING_POLICY: &str = "wasmhost.GuestPolicy { sockets: false, lookups: false, socket: (u, a, p) => Deny, lookup: (n) => none, request: (r) => Refuse, sent: (r, s) => () }";

/// Whether `func` takes a policy. `wasmhost.run` takes none, and its probes
/// bind a `Bool` where run_with's bind a policy, so they name no type that a
/// tree without run_with lacks.
fn takes_policy(func: &str) -> bool {
    func == "wasmhost.run_with"
}

/// The type of the probes' policy binding.
fn policy_ty(func: &str) -> &'static str {
    if takes_policy(func) { "wasmhost.GuestPolicy" } else { "Bool" }
}

/// A policy that refuses everything, or `false` for a function with none.
fn refusing(func: &str) -> &'static str {
    if takes_policy(func) { REFUSING_POLICY } else { "false" }
}

/// The probed call on `wasm` and `command` (Almide expressions).
fn call(func: &str, wasm: &str, command: &str, policy: &str) -> String {
    match func {
        "wasmhost.run_with" => format!("wasmhost.run_with({wasm}, {command}, {policy})"),
        _ => format!("wasmhost.run({wasm}, {command})"),
    }
}

/// The complexity probe: `k` runs of the one guest of payload size `n`
/// (captured, 64 bytes), each run's captured length summed. Without the call
/// (`with_call` false) the loop only counts. A run that returns err stops the
/// probe with the inspection's error-path marker.
pub fn call_program(func: &str, n: u64, k: u64, with_call: bool) -> String {
    if func.starts_with("process.") {
        return super::declared_process::call_program(func, n, k, with_call);
    }
    if func.starts_with("http.") {
        return super::declared_http::call_program(func, n, k, with_call);
    }
    if super::declared_wasmhost::RECIPES.contains(&func) {
        return super::declared_wasmhost::call_program(func, n, k, with_call);
    }
    if func.starts_with("linux.") {
        return super::declared_linux::call_program(func, n, k, with_call);
    }
    if func.starts_with("fs.") {
        return super::declared_fs::call_program(func, n, k, with_call);
    }
    let mut s = String::from("import hex\nimport wasmhost\n\neffect fn main() -> Unit = {\n");
    let _ = writeln!(s, "  let wasm = {}", guest_expr(n, b'a'));
    let _ = writeln!(s, "  let policy = {}", refusing(func));
    let _ = writeln!(s, "  var acc = 0\n  var i = 0\n  while i < {k} {{");
    if with_call {
        let _ = writeln!(
            s,
            "    acc = acc + (match {} {{\n      ok(g) => bytes.len(g.stdout),\n      err(e) => panic(\"{}: ${{e}}\"),\n    }})",
            call(func, "wasm", "wasmhost.GuestCommand { capture: 64 }", "policy"),
            super::inspect_gen::ERR_PATH
        );
    }
    let flag = if takes_policy(func) { "policy.sockets" } else { "policy" };
    let _ = write!(s, "    acc = acc + 1\n    i = i + 1\n  }}\n  let _keep = bytes.len(wasm) + (if {flag} then 1 else 0)\n  println(\"${{acc}}\")\n}}\n");
    s
}

/// Almide text shared by every parity program: how a run is shown.
pub const SHOW: &str = "local fn ending(e: wasmhost.GuestEnd) -> String = match e {\n  Exited(code) => \"exited ${code}\",\n  PastDeadline => \"past its deadline\",\n  OutOfFuel => \"out of fuel\",\n  Trapped(why) => \"trapped\",\n}\n\nlocal fn show(g: wasmhost.GuestRun) -> String = \"${ending(g.ended)} [${string.replace(bytes.to_string_lossy(g.stdout), \"\\n\", \"/\")}] [${string.replace(bytes.to_string_lossy(g.stderr), \"\\n\", \"/\")}]\"\n\nlocal fn outcome(r: Result[wasmhost.GuestRun, String]) -> String = match r {\n  ok(g) => \"ok \" + show(g),\n  err(e) => \"err \" + e,\n}\n";

/// The bytes the guest's captured stdout holds under `capture`.
fn captured(n: u64, fill: u8, capture: u64) -> String {
    let all = guest_output(n, fill);
    let kept = &all[..all.len().min(capture as usize)];
    String::from_utf8_lossy(kept).replace('\n', "/")
}

/// The `show` line of a run of the guest (n, fill) under `capture`.
fn shown(n: u64, fill: u8, capture: u64) -> String {
    format!("exited {GUEST_EXIT} [{}] []", captured(n, fill, capture))
}

/// One generated GuestCommand: its Almide text and its capture size. Every
/// field the guest does not read (arguments, environment, stdin, limits it
/// stays far under) is drawn as well, so each field's path is exercised;
/// none changes what the guest writes.
fn command(rng: &mut SplitMix64) -> (String, u64) {
    let capture = *rng.pick(&[1u64, 4, 10, 13, 18, 64, 4096]);
    let mut fields = vec![format!("capture: {capture}")];
    if rng.chance(1, 2) {
        let args: Vec<String> = (0..rng.below(4)).map(|i| format!("\"a{i}é\"")).collect();
        fields.push(format!("args: [{}]", args.join(", ")));
    }
    if rng.chance(1, 3) {
        fields.push("env: [(\"XF_K\", \"v\"), (\"XF_É\", \"w\")]".into());
    }
    if rng.chance(1, 3) {
        fields.push("stdin: some(bytes.from_string(\"ignored\\n\"))".into());
    }
    if rng.chance(1, 3) {
        fields.push("fuel: 1000000".into());
    }
    if rng.chance(1, 3) {
        fields.push("timeout_ms: 20000".into());
    }
    if rng.chance(1, 3) {
        fields.push("memory_bytes: 16777216".into());
    }
    (format!("wasmhost.GuestCommand {{ {} }}", fields.join(", ")), capture)
}

/// A generated policy: what the guest may ask is drawn, and every answer
/// refuses. The guest asks nothing, so no draw changes the run.
fn policy(rng: &mut SplitMix64) -> String {
    let (sockets, lookups) = (rng.chance(1, 2), rng.chance(1, 2));
    format!("wasmhost.GuestPolicy {{ sockets: {sockets}, lookups: {lookups}, socket: (u, a, p) => Deny, lookup: (n) => none, request: (r) => Refuse, sent: (r, s) => () }}")
}

/// The err every leg of the runtime gives bytes that are not a module.
pub const NOT_A_MODULE: &str = "wasmhost.run: not a runnable module: failed to parse WebAssembly module";

/// Parity program `index` of the campaign seeded `seed`, centred on `func`:
/// 3 to 6 cases, each a guest of a drawn payload size and fill run under a
/// drawn command, composed with a drawn shape. Returns the source, whose
/// `// @expect` lines are the stdout it must print.
pub fn parity_program(func: &str, seed: u64, index: u64) -> String {
    if func.starts_with("process.") {
        return super::declared_process::parity_program(func, seed, index);
    }
    if func.starts_with("http.") {
        return super::declared_http::parity_program(func, seed, index);
    }
    if super::declared_wasmhost::RECIPES.contains(&func) {
        return super::declared_wasmhost::parity_program(func, seed, index);
    }
    if func.starts_with("linux.") {
        return super::declared_linux::parity_program(func, seed, index);
    }
    if func.starts_with("fs.") {
        return super::declared_fs::parity_program(func, seed, index);
    }
    let mut rng = SplitMix64::for_program(seed, index);
    let mut body = String::new();
    let mut expected: Vec<String> = Vec::new();
    for c in 0..3 + rng.below(4) {
        let n = *rng.pick(&[0u64, 1, 7, 8, 9, 127, 128, 300, 16383, 16384, 70000]);
        let fill = b'a' + rng.below(26) as u8;
        let (cmd, capture) = command(&mut rng);
        let drawn = policy(&mut rng);
        let pol = if takes_policy(func) { drawn.as_str() } else { "false" };
        let _ = writeln!(body, "  let w{c} = {}", guest_expr(n, fill));
        // Bound for both functions (the program's own `twice_len` takes it),
        // so a seed draws the same guests and commands for each.
        let _ = writeln!(body, "  let p{c} = {pol}");
        let the_call = call(func, &format!("w{c}"), &cmd, &format!("p{c}"));
        let ok_line = format!("ok {}", shown(n, fill, capture));
        match rng.below(6) {
            // The plain call, matched.
            0 => {
                let _ = writeln!(body, "  println(\"c{c} \" + outcome({the_call}))");
                expected.push(format!("c{c} {ok_line}"));
            }
            // Through result.map and `??`.
            1 => {
                let _ = writeln!(body, "  println(\"c{c} \" + ({the_call} |> result.map((g) => show(g)) ?? \"refused\"))");
                expected.push(format!("c{c} {}", shown(n, fill, capture)));
            }
            // Twice on the one guest: the second run (a compiled module
            // found by its hash) equals the first.
            2 => {
                let _ = writeln!(body, "  let a{c} = outcome({the_call})\n  let b{c} = outcome({the_call})\n  println(\"c{c} ${{a{c} == b{c}}} \" + b{c})");
                expected.push(format!("c{c} true {ok_line}"));
            }
            // The captured length and the guest's own byte length.
            3 => {
                let _ = writeln!(
                    body,
                    "  let n{c} = match {the_call} {{\n    ok(g) => bytes.len(g.stdout),\n    err(_) => -1,\n  }}\n  println(\"c{c} ${{n{c}}} ${{bytes.len(w{c})}}\")"
                );
                let out = guest_output(n, fill).len().min(capture as usize);
                expected.push(format!("c{c} {out} {}", guest_prefix(n).len() as u64 + n));
            }
            // Bytes that are not a module: the err path.
            4 => {
                // A leading 0 and no `asm` after it: never a module header.
                let junk: Vec<String> = (0..1 + rng.below(6)).map(|i| if i == 0 { "0".into() } else { rng.below(97).to_string() }).collect();
                let bad = call(func, &format!("bytes.from_list([{}])", junk.join(", ")), &cmd, &format!("p{c}"));
                let _ = writeln!(body, "  println(\"c{c} \" + outcome({bad}))\n  let _u{c} = bytes.len(w{c})");
                expected.push(format!("c{c} err {NOT_A_MODULE}"));
            }
            // Inside a function of the program's own, with `!` inside it.
            _ => {
                let _ = writeln!(body, "  println(\"c{c} \" + (twice_len(w{c}, p{c}) ?? \"refused\"))");
                let out = guest_output(n, fill).len().min(64);
                expected.push(format!("c{c} {}", 2 * out));
            }
        }
    }
    let helper = format!(
        "local effect fn twice_len(w: Bytes, p: {}) -> Result[String, String] = {{\n  let a = {}!\n  let b = {}!\n  ok(\"${{bytes.len(a.stdout) + bytes.len(b.stdout)}}\")\n}}\n",
        policy_ty(func),
        call(func, "w", "wasmhost.GuestCommand { capture: 64 }", "p"),
        call(func, "w", "wasmhost.GuestCommand { capture: 64 }", "p"),
    );
    let mut s = format!("// generated by xtarget-fuzz — declared-targets inspection of {func}, seed {seed}, program {index}\n// expected stdout, by construction:\n");
    for line in &expected {
        s.push_str(EXPECT_MARKER);
        s.push_str(line);
        s.push('\n');
    }
    s.push_str("import hex\nimport wasmhost\n\n");
    s.push_str(SHOW);
    s.push('\n');
    s.push_str(&helper);
    s.push_str("\neffect fn main() -> Unit = {\n");
    s.push_str(&body);
    s.push_str("}\n");
    s
}

/// The diamond: `base` wraps the call, `left` and `right` import base and
/// wrap its `call`, `main` calls directly and through both paths on three
/// guests, printing each path's lines in turn.
pub fn diamond_project(func: &str) -> Project {
    if func.starts_with("process.") {
        return super::declared_process::diamond_project(func);
    }
    if func.starts_with("http.") {
        return super::declared_http::diamond_project(func);
    }
    if super::declared_wasmhost::RECIPES.contains(&func) {
        return super::declared_wasmhost::diamond_project(func);
    }
    if func.starts_with("linux.") {
        return super::declared_linux::diamond_project(func);
    }
    if func.starts_with("fs.") {
        return super::declared_fs::diamond_project(func);
    }
    let base = format!(
        "import wasmhost\n\npub effect fn call(w: Bytes, c: wasmhost.GuestCommand, p: {}) -> Result[wasmhost.GuestRun, String] = {}\n",
        policy_ty(func),
        call(func, "w", "c", "p")
    );
    let path = format!("import wasmhost\nimport self.base\n\npub effect fn call(w: Bytes, c: wasmhost.GuestCommand, p: {}) -> Result[wasmhost.GuestRun, String] = base.call(w, c, p)\n", policy_ty(func));
    let mut main = String::from("import hex\nimport wasmhost\nimport self.base\nimport self.left\nimport self.right\n\n");
    main.push_str(SHOW);
    main.push_str("\neffect fn main() -> Unit = {\n");
    let guests = [(0u64, b'q'), (5, b'x'), (64, b'z')];
    for (g, (n, fill)) in guests.iter().enumerate() {
        let _ = writeln!(main, "  let w{g} = {}", guest_expr(*n, *fill));
    }
    let _ = writeln!(main, "  let p = {}", refusing(func));
    let _ = writeln!(main, "  let c = wasmhost.GuestCommand {{ capture: 64 }}");
    let direct = call(func, "w{g}", "c", "p");
    for (v, f) in [("d", None), ("l", Some("left.call")), ("r", Some("right.call"))] {
        for g in 0..guests.len() {
            let expr = match f {
                None => direct.replace("{g}", &g.to_string()),
                Some(f) => format!("{f}(w{g}, c, p)"),
            };
            let _ = writeln!(main, "  println(\"{v} = \" + outcome({expr}))");
        }
    }
    main.push_str("}\n");
    Project {
        files: vec![
            ("app/almide.toml".into(), super::harness_manifest("permissions")),
            ("app/src/base.almd".into(), base),
            ("app/src/left.almd".into(), path.clone()),
            ("app/src/right.almd".into(), path),
            ("app/src/main.almd".into(), main),
        ],
        entry: "app/src/main.almd".into(),
    }
}

/// What the diamond's main must print: each path's three lines, in turn.
pub fn diamond_expected(func: &str) -> String {
    if func.starts_with("process.") {
        return super::declared_process::diamond_expected(func);
    }
    if func.starts_with("http.") {
        return super::declared_http::diamond_expected(func);
    }
    if super::declared_wasmhost::RECIPES.contains(&func) {
        return super::declared_wasmhost::diamond_expected(func);
    }
    if func.starts_with("linux.") {
        return super::declared_linux::diamond_expected(func);
    }
    if func.starts_with("fs.") {
        return super::declared_fs::diamond_expected(func);
    }
    let mut out = String::new();
    for v in ["d", "l", "r"] {
        for (n, fill) in [(0u64, b'q'), (5, b'x'), (64, b'z')] {
            let _ = writeln!(out, "{v} = ok {}", shown(n, fill, 64));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_uleb(b: &[u8], at: &mut usize) -> u64 {
        let (mut v, mut shift) = (0u64, 0);
        loop {
            let byte = b[*at];
            *at += 1;
            v |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return v;
            }
            shift += 7;
        }
    }

    /// Walks the module the way a parser does: header, then each section's
    /// id and LEB128 size, which must land exactly on the next section and,
    /// for the last, on the end of the bytes. Returns (id, body) per section.
    fn sections(m: &[u8]) -> Vec<(u8, &[u8])> {
        assert_eq!(&m[..8], b"\0asm\x01\0\0\0", "header");
        let mut at = 8;
        let mut out = Vec::new();
        while at < m.len() {
            let id = m[at];
            at += 1;
            let size = read_uleb(m, &mut at) as usize;
            assert!(at + size <= m.len(), "section {id} overruns the module");
            out.push((id, &m[at..at + size]));
            at += size;
        }
        assert_eq!(at, m.len());
        out
    }

    /// At every size the judge and parity use — across each LEB128 width of
    /// n and each page-count step — the guest is a well-formed module: its
    /// sections are in order and sized exactly, it exports `_start` and
    /// `memory`, imports fd_write and proc_exit, its memory holds the
    /// payload, and its last data segment is n bytes long, ending the module.
    #[test]
    fn the_guest_of_every_size_is_a_well_formed_wasi_command() {
        for n in [0u64, 1, 127, 128, 16383, 16384, 64512, 64513, 20_000, 320_000, 2_097_151, 2_097_152, 3_200_000] {
            let m = guest_module(n, b'a');
            let secs = sections(&m);
            let ids: Vec<u8> = secs.iter().map(|s| s.0).collect();
            assert_eq!(ids, vec![1, 2, 3, 5, 7, 10, 11], "n={n}");
            let imports = secs[1].1;
            assert!(imports.windows(8).any(|w| w == b"fd_write"));
            assert!(imports.windows(9).any(|w| w == b"proc_exit"));
            assert!(imports.windows(22).any(|w| w == b"wasi_snapshot_preview1"));
            let exports = secs[4].1;
            assert!(exports.windows(6).any(|w| w == b"_start") && exports.windows(6).any(|w| w == b"memory"));
            let mut at = 2;
            let pages = read_uleb(secs[3].1, &mut at);
            assert!(pages * 65536 >= u64::from(PAYLOAD_AT) + n, "n={n}: {pages} pages");
            // The data section: two segments, the last of n bytes.
            let data = secs[6].1;
            let mut at = 0;
            assert_eq!(read_uleb(data, &mut at), 2);
            for (i, want) in [MESSAGE.len() as u64, n].into_iter().enumerate() {
                assert_eq!(data[at], 0x00, "active segment, memory 0");
                at += 1;
                assert_eq!(data[at], 0x41, "i32.const offset");
                at += 1;
                while data[at] & 0x80 != 0 {
                    at += 1;
                }
                at += 1;
                assert_eq!(data[at], 0x0b, "end of the offset expression");
                at += 1;
                let len = read_uleb(data, &mut at);
                assert_eq!(len, want, "n={n} segment {i}");
                at += len as usize;
            }
            assert_eq!(at, data.len(), "n={n}: the payload ends the data section");
            assert!(m.ends_with(&vec![b'a'; n.min(64) as usize]));
            // The prefix is the module less its payload.
            assert_eq!(guest_prefix(n).len() as u64 + n, m.len() as u64);
        }
    }

    /// The prefix at n = 17 (the hand-encoded HELLO's message length) carries
    /// the same type, import and export sections as the spec's guests.
    #[test]
    fn the_guest_shares_the_spec_guests_sections() {
        let hello = "0061736d0100000001100360047f7f7f7f017f60017f0060000002460216776173695f736e617073686f745f70726576696577310866645f7772697465000016776173695f736e617073686f745f70726576696577310970726f635f657869740001030201020503010001071302065f73746172740002066d656d6f72790200";
        assert!(hex(&guest_prefix(17)).starts_with(hello));
    }

    #[test]
    fn a_parity_program_states_its_expected_stdout_and_is_reproducible() {
        for func in RECIPES.iter().filter(|f| f.starts_with("wasmhost.")) {
            let p = parity_program(func, 7, 3);
            let want = super::super::identity::expected_from_source(&p).expect("expect lines");
            assert!(want.lines().count() >= 3, "{p}");
            assert!(p.contains(&format!("{func}(")), "{p}");
            assert_eq!(p, parity_program(func, 7, 3));
            assert_ne!(p, parity_program(func, 7, 4));
        }
    }

    /// Every guest and policy a case names is bound in that program, for
    /// both functions (`run` once named a policy it had not bound).
    #[test]
    fn every_name_a_case_uses_is_bound() {
        for func in RECIPES.iter().filter(|f| f.starts_with("wasmhost.")) {
            for i in 0..60 {
                let p = parity_program(func, 11, i);
                for c in 0..6 {
                    for v in ["w", "p"] {
                        let used = p.contains(&format!("{v}{c})")) || p.contains(&format!("{v}{c},"));
                        assert!(!used || p.contains(&format!("let {v}{c} = ")), "{func} #{i} {v}{c}:\n{p}");
                    }
                }
            }
        }
    }

    /// A function with probes in its own module is listed here too: one that
    /// is not is reported as not inspectable (fs.append_text_private once
    /// was, its probes written and dispatched but never listed).
    #[test]
    fn every_module_probe_is_listed() {
        let modules = [super::super::declared_wasmhost::RECIPES, super::super::declared_linux::RECIPES, super::super::declared_process::RECIPES, &["fs.append_text_private"]];
        for func in modules.concat() {
            assert!(RECIPES.contains(&func), "{func} has probes but is not in RECIPES");
        }
    }

    #[test]
    fn the_call_program_differs_only_by_the_call() {
        let (a, b) = (call_program("wasmhost.run_with", 100, 4, true), call_program("wasmhost.run_with", 100, 4, false));
        assert!(a.contains("wasmhost.run_with(wasm, wasmhost.GuestCommand { capture: 64 }, policy)"), "{a}");
        assert!(!b.contains("wasmhost.run_with("), "{b}");
    }

    #[test]
    fn the_diamond_prints_each_path_in_turn() {
        let main = &diamond_project("wasmhost.run").files[4].1;
        let (d, l, r) = (main.find("println(\"d = "), main.find("println(\"l = "), main.find("println(\"r = "));
        assert!(d < l && l < r && main.rfind("println(\"d = ") < l, "{main}");
        assert_eq!(diamond_expected("wasmhost.run").lines().count(), 9);
    }
}
