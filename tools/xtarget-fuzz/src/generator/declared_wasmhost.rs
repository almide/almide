//! The declared-targets probes of `wasmhost`'s prepared guests (#5137) and
//! served components (#5138), all `@targets(native, embedded)`. Every program
//! states the stdout it must print, as `declared_gen.rs`'s do for
//! `wasmhost.run`, whose guest the prepared ones are.
//!
//! The served component is one WASI 0.2 `wasi:http` handler, kept as bytes
//! (`declared_wasmhost_component.hex`: the `COUNTS` handler of
//! crates/almide-wasm-run/tests/wasmhost_serve.rs, which answers how many
//! requests its instance has had). Its size is n bytes of a custom section put
//! after it. A service is asked and stopped by a child of the program: bash
//! opens the port, sends one request, prints the first line of the answer and
//! signals the program, so `serve` returns.

use std::fmt::Write as _;

use super::declared_gen::{guest_expr, guest_output, GUEST_EXIT, SHOW};
use super::identity::EXPECT_MARKER;
use super::Project;
use crate::rng::SplitMix64;

/// The functions this module probes.
pub const RECIPES: &[&str] = &["wasmhost.prepare", "wasmhost.invoke", "wasmhost.invoke_with", "wasmhost.listen", "wasmhost.serve", "wasmhost.guest", "wasmhost.answers"];

/// Those of them declared on every target, probed here all the same: they are
/// pure, but what a handle or a policy is for exists only in these programs,
/// and the differential generator does not draw from `wasmhost`, whose
/// programs link wasmtime.
pub const EVERYWHERE: &[&str] = &["wasmhost.guest", "wasmhost.answers"];

const COMPONENT: &str = include_str!("declared_wasmhost_component.hex");

fn uleb_hex(mut v: u64) -> String {
    let mut out = String::new();
    loop {
        let byte = (v & 0x7f) as u8;
        v >>= 7;
        let _ = write!(out, "{:02x}", if v == 0 { byte } else { byte | 0x80 });
        if v == 0 {
            return out;
        }
    }
}

/// The Almide expression of the component with `n` bytes of padding.
fn component_expr(n: u64) -> String {
    format!("hex.decode(\"{}00{}0170\" + string.repeat(\"61\", {n}))!", COMPONENT.trim(), uleb_hex(n + 2))
}

/// Almide text the programs share.
const HELPERS: &str = r#"local fn fit(r: Result[wasmhost.GuestFit, String]) -> String = match r {
  ok(Ready) => "ready",
  ok(DoesNotFit(_)) => "does not fit",
  err(e) => "err ${e}",
}

local fn came(r: Result[wasmhost.GuestInvoked, String]) -> String = match r {
  ok(Finished(g)) => "ok ${show(g)}",
  ok(PoolFull) => "full",
  err(e) => "err ${e}",
}

local fn bound(r: Result[wasmhost.GuestSite, String]) -> String = match r {
  ok(site) => if site.port > 0 then "bound" else "no port",
  err(e) => "err ${e}",
}

local fn stopped(r: Result[Unit, String]) -> String = match r {
  ok(_) => "stopped",
  err(e) => "err ${e}",
}

local fn refusing() -> wasmhost.GuestPolicy = {
  sockets: false,
  lookups: false,
  socket: (u, a, p) => Deny,
  lookup: (n) => none,
  request: (r) => Refuse,
  sent: (r, s) => (),
}

local fn cell(b: Bytes) -> Bytes = {
  var out = bytes.new()
  bytes.append_i64_le(out, bytes.len(b))
  out + b
}

local fn number(n: Int) -> Bytes = {
  var out = bytes.new()
  bytes.append_i64_le(out, n)
  cell(out)
}

local fn telling(sockets: Bool, lookups: Bool) -> wasmhost.GuestPolicy = {
  sockets: sockets,
  lookups: lookups,
  socket: (u, a, p) => if p == 443 then Allow else BindAt(a, p),
  lookup: (n) => if n == "" then none else some([n, "x"]),
  request: (r) => Refuse,
  sent: (r, s) => (),
}

local effect fn visitor(port: Int) -> Result[process.ProcessChild, String] = process.start(process.ProcessCommand {
  cmd: "/usr/bin/env",
  args: ["-u", "LD_PRELOAD", "-u", "MEMSHIM_OUT", "/bin/bash", "-c", "exec 3<>/dev/tcp/127.0.0.1/$1; printf 'GET / HTTP/1.1\\r\\nhost: x\\r\\n\\r\\n' >&3; read -r line <&3; echo \"$line\"; cat <&3 >/dev/null; kill -TERM $PPID", "visitor", "${port}"],
})

local effect fn answered(child: process.ProcessChild) -> String = string.trim(process.wait(child)!.stdout)
"#;

const HEAD: &str = "import hex\nimport process\nimport wasmhost\n\n";

/// A guest with a 64-bit memory, which the pool cannot hold.
const WIDE: &str = "0061736d01000000010401600000030201000503010401070a01065f737461727400000a040102000b";

fn shown(n: u64, fill: u8) -> String {
    format!("exited {GUEST_EXIT} [{}] []", String::from_utf8_lossy(&guest_output(n, fill)).replace('\n', "/"))
}

/// A served site: (the statements, the line they print, the line wanted).
fn service(site: &str, c: &str) -> (String, String) {
    (
        format!(
            "  let v{c} = visitor({site}.port)!\n  let r{c} = stopped(wasmhost.serve({site}, wasmhost.answers(refusing())))\n  println(\"{c} ${{r{c}}} \" + answered(v{c})!)\n"
        ),
        format!("{c} stopped HTTP/1.1 200 OK"),
    )
}

/// One parity case of `func`: the statements and the lines they must print.
fn case(func: &str, rng: &mut SplitMix64, c: u64) -> (String, Vec<String>) {
    let n = *rng.pick(&[0u64, 1, 7, 8, 9, 127, 128, 300, 16383, 70000]);
    let fill = b'a' + rng.below(26) as u8;
    let g = format!("wasmhost.guest(\"g{c}\")");
    let command = "wasmhost.GuestCommand { capture: 64 }";
    let prepared = format!("  let w{c} = {}\n  let f{c} = fit(wasmhost.prepare({g}, w{c}, {command}, 0))\n", guest_expr(n, fill));
    match func {
        "wasmhost.prepare" => match rng.below(4) {
            0 => (format!("{prepared}  println(\"c{c} \" + f{c})\n"), vec![format!("c{c} ready")]),
            // Prepared again: the runs after it are the new guest's.
            1 => {
                let other = b'a' + rng.below(26) as u8;
                (
                    format!(
                        "{prepared}  let x{c} = fit(wasmhost.prepare({g}, {}, {command}, {}))\n  println(\"c{c} ${{f{c}}} ${{x{c}}} \" + came(wasmhost.invoke({g}, wasmhost.GuestCall {{}})))\n",
                        guest_expr(n, other),
                        rng.below(4)
                    ),
                    vec![format!("c{c} ready ready ok {}", shown(n, other))],
                )
            }
            2 => (
                format!("  println(\"c{c} \" + fit(wasmhost.prepare({g}, hex.decode(\"{WIDE}\")!, {command}, 0)))\n"),
                vec![format!("c{c} does not fit")],
            ),
            _ => (
                format!("  println(\"c{c} \" + fit(wasmhost.prepare({g}, bytes.from_list([0, {}]), {command}, 0)))\n", rng.below(97)),
                vec![format!("c{c} err {}", super::declared_gen::NOT_A_MODULE)],
            ),
        },
        "wasmhost.invoke" | "wasmhost.invoke_with" => {
            let call = match rng.below(3) {
                0 => "wasmhost.GuestCall {}",
                1 => "wasmhost.GuestCall { stdin: some(bytes.from_string(\"ignored\\n\")) }",
                _ => "wasmhost.GuestCall { env: [(\"XF_K\", \"v\"), (\"XF_É\", \"w\")] }",
            };
            let invoke = |g: &str| if func == "wasmhost.invoke" { format!("{func}({g}, {call})") } else { format!("{func}({g}, {call}, refusing())") };
            match rng.below(3) {
                0 => (format!("{prepared}  println(\"c{c} ${{f{c}}} \" + came({}))\n", invoke(&g)), vec![format!("c{c} ready ok {}", shown(n, fill))]),
                // Twice: nothing of the first run is left for the second.
                1 => (
                    format!("{prepared}  let a{c} = came({})\n  let b{c} = came({})\n  println(\"c{c} ${{f{c}}} ${{a{c} == b{c}}} \" + b{c})\n", invoke(&g), invoke(&g)),
                    vec![format!("c{c} ready true ok {}", shown(n, fill))],
                ),
                _ => (
                    format!("  println(\"c{c} \" + came({}))\n", invoke("wasmhost.guest(\"nobody\")")),
                    vec![format!("c{c} err wasmhost.invoke: no guest is prepared under this name")],
                ),
            }
        }
        "wasmhost.guest" => {
            let name = *rng.pick(&["", "g", "é", "a b", "x/y"]);
            match rng.below(3) {
                0 => (format!("  println(\"c{c} ${{wasmhost.guest(\"{name}\") == wasmhost.guest(\"{name}\")}}\")\n"), vec![format!("c{c} true")]),
                1 => (
                    format!("  println(\"c{c} ${{wasmhost.guest(\"{name}\") == wasmhost.guest(\"{name}z\")}}\")\n"),
                    vec![format!("c{c} false")],
                ),
                // The handle found again by its name runs the guest put there.
                _ => (
                    format!("{prepared}  println(\"c{c} ${{f{c}}} \" + came(wasmhost.invoke(wasmhost.guest(\"g\" + \"{c}\"), wasmhost.GuestCall {{}})))\n"),
                    vec![format!("c{c} ready ok {}", shown(n, fill))],
                ),
            }
        }
        "wasmhost.answers" => {
            let (s, l) = (rng.chance(1, 2), rng.chance(1, 2));
            let ask = |q: &str, want: &str| (format!("  println(\"c{c} ${{wasmhost.answers(telling({s}, {l}))({q})! == {want}}}\")\n"), vec![format!("c{c} true")]);
            let bit = |b: bool| if b { "number(1)" } else { "number(0)" };
            match rng.below(5) {
                0 => ask("number(5)", &format!("{} + {}", bit(s), bit(l))),
                1 => ask("number(1) + cell(bytes.from_string(\"hé\"))", "number(1) + number(2) + cell(bytes.from_string(\"hé\")) + cell(bytes.from_string(\"x\"))"),
                // A name that is not UTF-8 is no name.
                2 => ask("number(1) + cell(bytes.from_list([255, 254]))", "number(0)"),
                3 => ask("number(0) + cell(bytes.from_string(\"TcpConnect\")) + cell(bytes.from_string(\"::1\")) + number(443)", "number(1) + cell(bytes.new()) + number(0)"),
                _ => ask("number(0) + cell(bytes.from_string(\"TcpBind\")) + cell(bytes.from_string(\"0.0.0.0\")) + number(80)", "number(2) + cell(bytes.from_string(\"0.0.0.0\")) + number(80)"),
            }
        }
        "wasmhost.listen" => {
            let at = |fields: &str| format!("wasmhost.GuestService {{ {fields} }}");
            let (wasm, at, want) = match rng.below(6) {
                0 => (component_expr(n), at("port: 0"), "bound"),
                1 => (component_expr(n), at("port: 0, keep_alive: true, max_in_flight: 3"), "bound"),
                2 => (guest_expr(n, fill), at("port: 0"), "err wasmhost.listen: a core module has no wasi:http handler to serve"),
                3 => (component_expr(n), at("port: 65536"), "err wasmhost.listen: 65536 is not a port"),
                4 => (component_expr(n), at("port: 0, host: \"here.test\""), "err wasmhost.listen: the host is not an IP address: here.test"),
                _ => (component_expr(n), at("port: 0, max_in_flight: -1"), "err wasmhost.listen: -1 requests in flight is not a limit"),
            };
            (
                format!("  println(\"c{c} \" + bound(wasmhost.listen({wasm}, wasmhost.GuestCommand {{ timeout_ms: {} }}, {at})))\n", rng.below(2) * 5000),
                vec![format!("c{c} {want}")],
            )
        }
        _ => {
            let listen = format!(
                "  let s{c} = wasmhost.listen({}, wasmhost.GuestCommand {{ timeout_ms: 5000 }}, wasmhost.GuestService {{ port: 0 }})!\n",
                component_expr(n)
            );
            let (serve, line) = service(&format!("s{c}"), &format!("c{c}"));
            match rng.below(3) {
                0 => (
                    format!("  println(\"c{c} \" + stopped(wasmhost.serve(wasmhost.GuestSite {{ id: -{}, port: 1 }}, wasmhost.answers(refusing()))))\n", 1 + rng.below(9)),
                    vec![format!("c{c} err wasmhost.serve: this site is served already")],
                ),
                1 => (format!("{listen}{serve}"), vec![line]),
                // A site is served once.
                _ => (
                    format!("{listen}{serve}  println(\"c{c} \" + stopped(wasmhost.serve(s{c}, wasmhost.answers(refusing()))))\n"),
                    vec![line, format!("c{c} err wasmhost.serve: this site is served already")],
                ),
            }
        }
    }
}

/// Parity program `index` of the campaign seeded `seed`, centred on `func`.
pub fn parity_program(func: &str, seed: u64, index: u64) -> String {
    let mut rng = SplitMix64::for_program(seed, index);
    let (mut body, mut expected) = (String::new(), Vec::new());
    for c in 0..3 + rng.below(3) {
        let (text, want) = case(func, &mut rng, u64::from(c));
        body.push_str(&text);
        expected.extend(want);
    }
    // One plain call in every program, whatever was drawn.
    let last = match func {
        "wasmhost.prepare" => ("  println(\"z \" + fit(wasmhost.prepare(wasmhost.guest(\"z\"), bytes.new(), wasmhost.GuestCommand {}, 0)))\n".to_string(), format!("z err {}", super::declared_gen::NOT_A_MODULE)),
        "wasmhost.invoke" => ("  println(\"z \" + came(wasmhost.invoke(wasmhost.guest(\"z\"), wasmhost.GuestCall {})))\n".to_string(), "z err wasmhost.invoke: no guest is prepared under this name".to_string()),
        "wasmhost.invoke_with" => ("  println(\"z \" + came(wasmhost.invoke_with(wasmhost.guest(\"z\"), wasmhost.GuestCall {}, refusing())))\n".to_string(), "z err wasmhost.invoke: no guest is prepared under this name".to_string()),
        "wasmhost.guest" => ("  println(\"z ${wasmhost.guest(\"z\") == wasmhost.guest(\"z\")}\")\n".to_string(), "z true".to_string()),
        "wasmhost.answers" => ("  println(\"z ${bytes.len(wasmhost.answers(refusing())(number(5))!)}\")\n".to_string(), "z 32".to_string()),
        "wasmhost.listen" => ("  println(\"z \" + bound(wasmhost.listen(bytes.new(), wasmhost.GuestCommand {}, wasmhost.GuestService { port: 0 })))\n".to_string(), "z err wasmhost.listen: a core module has no wasi:http handler to serve".to_string()),
        _ => ("  println(\"z \" + stopped(wasmhost.serve(wasmhost.GuestSite { id: 0, port: 1 }, wasmhost.answers(refusing()))))\n".to_string(), "z err wasmhost.serve: this site is served already".to_string()),
    };
    body.push_str(&last.0);
    expected.push(last.1);
    let mut s = format!("// generated by xtarget-fuzz — declared-targets inspection of {func}, seed {seed}, program {index}\n// expected stdout, by construction:\n");
    for line in &expected {
        s.push_str(EXPECT_MARKER);
        s.push_str(line);
        s.push('\n');
    }
    format!("{s}{HEAD}{SHOW}\n{HELPERS}\neffect fn main() -> Unit = {{\n{body}}}\n")
}

/// What n is in [`call_program`].
pub fn meter(func: &str) -> &'static str {
    match func {
        "wasmhost.invoke" | "wasmhost.invoke_with" => "call(n=stdin bytes, k=runs)",
        "wasmhost.guest" => "call(n=name bytes, k=handles)",
        "wasmhost.answers" => "call(n=question bytes, k=policies asked once)",
        "wasmhost.prepare" => "call(n=guest payload bytes, k=preparations)",
        "wasmhost.listen" => "call(n=component padding bytes, k=sites)",
        _ => "call(n=component padding bytes, k=services of one request)",
    }
}

/// Whether [`call_program`]'s loop does more than the call on each turn, that
/// more growing with n: a site is served once, so each service listens on a
/// fresh one first. Its judge takes the loop without the call off.
pub fn sets_up_each_turn(func: &str) -> bool {
    func == "wasmhost.serve"
}

/// The complexity probe: `k` calls on a size of `n` ([`meter`]). Without the
/// call the loop does all the rest, a served site's `listen` included.
pub fn call_program(func: &str, n: u64, k: u64, with_call: bool) -> String {
    let (setup, each, call) = match func {
        "wasmhost.prepare" => (
            format!("  let wasm = {}\n", guest_expr(n, b'a')),
            String::new(),
            "(match wasmhost.prepare(wasmhost.guest(\"g\"), wasm, wasmhost.GuestCommand { capture: 64 }, 0)! {\n      Ready => 1,\n      DoesNotFit(why) => panic(why),\n    })".to_string(),
        ),
        "wasmhost.invoke" | "wasmhost.invoke_with" => {
            let more = if func == "wasmhost.invoke" { "" } else { ", refusing()" };
            (
                format!("  let wasm = {}\n  let input = bytes.from_list(list.repeat(97, {n}))\n  println(fit(wasmhost.prepare(wasmhost.guest(\"g\"), wasm, wasmhost.GuestCommand {{ capture: 64 }}, 0)))\n", guest_expr(64, b'a')),
                String::new(),
                format!("(match {func}(wasmhost.guest(\"g\"), wasmhost.GuestCall {{ stdin: some(input) }}{more})! {{\n      Finished(g) => bytes.len(g.stdout),\n      PoolFull => panic(\"full\"),\n    }})"),
            )
        }
        "wasmhost.guest" => (
            format!("  let wasm = bytes.new()\n  let name = string.repeat(\"g\", {n})\n"),
            String::new(),
            "(if wasmhost.guest(name) == wasmhost.guest(\"\") then 0 else 1)".to_string(),
        ),
        "wasmhost.answers" => (
            format!("  let wasm = bytes.new()\n  let q = number(1) + cell(bytes.from_list(list.repeat(97, {n})))\n"),
            String::new(),
            "bytes.len(wasmhost.answers(telling(true, true))(q)!)".to_string(),
        ),
        "wasmhost.listen" => (
            format!("  let wasm = {}\n", component_expr(n)),
            String::new(),
            "(if wasmhost.listen(wasm, wasmhost.GuestCommand {}, wasmhost.GuestService { port: 0 })!.port > 0 then 1 else 0)".to_string(),
        ),
        _ => (
            format!("  let wasm = {}\n", component_expr(n)),
            "    let site = wasmhost.listen(wasm, wasmhost.GuestCommand {}, wasmhost.GuestService { port: 0 })!\n".to_string(),
            "served(site)!".to_string(),
        ),
    };
    let served = if func == "wasmhost.serve" && with_call {
        "\nlocal effect fn served(site: wasmhost.GuestSite) -> Int = {\n  let child = visitor(site.port)!\n  wasmhost.serve(site, wasmhost.answers(refusing()))!\n  string.len(answered(child)!)\n}\n"
    } else {
        ""
    };
    let mut s = format!("{HEAD}{SHOW}\n{HELPERS}{served}\neffect fn main() -> Unit = {{\n{setup}");
    let _ = writeln!(s, "  var acc = 0\n  var i = 0\n  while i < {k} {{\n{each}{}", if each.is_empty() { "" } else { "    acc = acc + (if site.port > 0 then 0 else 1)" });
    if with_call {
        let _ = writeln!(s, "    acc = acc + {call}");
    }
    s.push_str("    acc = acc + 1\n    i = i + 1\n  }\n  let _keep = bytes.len(wasm)\n  println(\"${acc}\")\n}\n");
    s
}

/// The diamond: `base` wraps the call, `left` and `right` wrap `base`, and
/// `main` calls directly and through both on three inputs.
pub fn diamond_project(func: &str) -> Project {
    let guest = guest_expr(5, b'x');
    let body = match func {
        "wasmhost.prepare" => format!("{{\n  let w = {guest}\n  if i == 2 then fit(wasmhost.prepare(wasmhost.guest(\"g\"), bytes.new(), wasmhost.GuestCommand {{}}, i)) else fit(wasmhost.prepare(wasmhost.guest(\"g\"), w, wasmhost.GuestCommand {{ capture: 64 }}, i))\n}}"),
        "wasmhost.invoke" | "wasmhost.invoke_with" => {
            let more = if func == "wasmhost.invoke" { "" } else { ", refusing()" };
            format!("{{\n  let w = {guest}\n  let f = if i == 2 then \"not prepared\" else fit(wasmhost.prepare(wasmhost.guest(\"g${{i}}\"), w, wasmhost.GuestCommand {{ capture: 64 }}, 0))\n  f + \" \" + came({func}(wasmhost.guest(\"g${{i}}\"), wasmhost.GuestCall {{}}{more}))\n}}")
        }
        "wasmhost.guest" => "{\n  let g = wasmhost.guest(\"g${i}\")\n  \"${g == wasmhost.guest(\"g1\")} ${g == wasmhost.guest(\"g\" + \"${i}\")}\"\n}".to_string(),
        "wasmhost.answers" => "\"${bytes.to_list(wasmhost.answers(telling(i == 1, i == 2))(number(5))!) |> list.filter((b) => b == 1) |> list.len}\"".to_string(),
        "wasmhost.listen" => format!("{{\n  let w = {}\n  bound(wasmhost.listen(w, wasmhost.GuestCommand {{}}, wasmhost.GuestService {{ port: 0 - i % 2 }}))\n}}", component_expr(5)),
        _ => format!(
            "{{\n  let w = {}\n  if i == 2 then stopped(wasmhost.serve(wasmhost.GuestSite {{ id: -1, port: 1 }}, wasmhost.answers(refusing()))) else {{\n    let site = wasmhost.listen(w, wasmhost.GuestCommand {{}}, wasmhost.GuestService {{ port: 0 }})!\n    let child = visitor(site.port)!\n    wasmhost.serve(site, wasmhost.answers(refusing()))!\n    answered(child)!\n  }}\n}}",
            component_expr(5)
        ),
    };
    let local = format!("{SHOW}\n{HELPERS}").replace("local ", "");
    let base = format!("{HEAD}{local}\npub effect fn call(i: Int) -> String = {body}\n");
    let path = "import self.base\n\npub effect fn call(i: Int) -> String = base.call(i)!\n".to_string();
    let mut main = String::from("import self.base\nimport self.left\nimport self.right\n\neffect fn main() -> Unit = {\n");
    for (v, f) in [("d", "base.call"), ("l", "left.call"), ("r", "right.call")] {
        for i in 0..3 {
            let _ = writeln!(main, "  println(\"{v} = \" + {f}({i})!)");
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
    let ran = format!("ready ok {}", shown(5, b'x'));
    let lines: [String; 3] = match func {
        "wasmhost.prepare" => ["ready".into(), "ready".into(), format!("err {}", super::declared_gen::NOT_A_MODULE)],
        "wasmhost.invoke" | "wasmhost.invoke_with" => [ran.clone(), ran, "not prepared err wasmhost.invoke: no guest is prepared under this name".into()],
        "wasmhost.guest" => ["false true".into(), "true true".into(), "false true".into()],
        "wasmhost.answers" => ["0".into(), "1".into(), "1".into()],
        "wasmhost.listen" => ["bound".into(), "err wasmhost.listen: -1 is not a port".into(), "bound".into()],
        _ => ["HTTP/1.1 200 OK".into(), "HTTP/1.1 200 OK".into(), "err wasmhost.serve: this site is served already".into()],
    };
    let mut out = String::new();
    for v in ["d", "l", "r"] {
        for l in &lines {
            let _ = writeln!(out, "{v} = {l}");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_program_states_its_output_and_calls_its_function() {
        for func in RECIPES {
            for i in 0..40 {
                let p = parity_program(func, 9, i);
                let want = super::super::identity::expected_from_source(&p).expect("expect lines");
                assert!(want.lines().count() >= 4, "{p}");
                assert!(p.contains(&format!("{func}(")), "{p}");
                assert_eq!(p, parity_program(func, 9, i));
            }
            assert!(call_program(func, 10, 2, true).contains(&format!("{func}(")));
            assert!(!call_program(func, 10, 2, false).contains(&format!("{func}(")));
            assert_eq!(diamond_expected(func).lines().count(), 9);
        }
    }

    /// The padding is a custom section whose length its header states.
    #[test]
    fn the_component_is_padded_by_a_whole_custom_section() {
        assert_eq!(uleb_hex(2), "02");
        assert_eq!(uleb_hex(300), "ac02");
        let e = component_expr(298);
        assert!(e.contains("00ac020170\" + string.repeat(\"61\", 298)"), "{}", &e[e.len() - 80..]);
        assert!(COMPONENT.trim().starts_with("0061736d0d000100"), "a component");
    }
}
