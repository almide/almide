//! The declared-targets probes of `linux` (`@targets(linux)`, ADR-0044). They
//! run as an ordinary user on an ordinary machine, so a call that changes the
//! system is probed by the err it must answer there: a mount point or an
//! interface that does not exist is refused by name before the kernel looks at
//! privilege, and `power_off` answers only process 1. The workload calls run in
//! full. Every program states the stdout it must print, as the process probes
//! do (`declared_process.rs`).

use std::fmt::Write as _;

use super::identity::EXPECT_MARKER;
use super::Project;
use crate::rng::SplitMix64;

/// The functions this module probes.
pub const RECIPES: &[&str] = &[
    "linux.start_workload", "linux.wait_workload", "linux.power_off", "linux.since_boot_ns", "linux.mount",
    "linux.interface_up", "linux.add_address", "linux.set_default_route",
];

const NO_DEVICE: &str = "No such device (os error 19)";
const NO_ENTRY: &str = "No such file or directory (os error 2)";

/// Almide text shared by the parity programs and the diamond.
const HELPERS: &str = r#"local fn said(r: Result[Unit, String]) -> String = match r {
  ok(_) => "ok",
  err(e) => e,
}

local fn started(r: Result[Int, String]) -> String = match r {
  ok(pid) => if pid > 1 then "started" else "no pid",
  err(e) => e,
}

local fn ended(r: Result[Int?, String]) -> String = match r {
  ok(some(code)) => "ended ${code}",
  ok(none) => "running",
  err(e) => e,
}

local fn off(r: Result[Unit, String]) -> String = match r {
  ok(_) => "ok",
  err(e) => if string.contains(e, "only process 1 may power the machine off") then "refused" else e,
}

local fn clock(a: Int, b: Int) -> String = if a > 0 and b >= a then "forward" else "back ${a} ${b}"
"#;

/// A workload that exits with `code`, waited for with the time limit `ms`.
fn workload(c: u64, code: u32, ms: u64) -> (String, String) {
    (
        format!("  println(\"c{c} ${{started(linux.start_workload(\"/bin/sh\", [\"-c\", \"exit {code}\"]))}} ${{ended(linux.wait_workload({ms}))}}\")"),
        format!("c{c} started ended {code}"),
    )
}

/// One parity case of `func`: (the line it prints, the line it must print).
fn case(func: &str, rng: &mut SplitMix64, c: u64) -> (String, String) {
    let interface = format!("xfuzz{}", rng.below(1000));
    let (a, b, prefix) = (rng.below(256), rng.below(256), rng.below(33));
    let ip = format!("10.{a}.{b}.1");
    let line = |call: String, want: String| (format!("  println(\"c{c} \" + {call})"), format!("c{c} {want}"));
    match func {
        "linux.start_workload" => match rng.below(3) {
            0 => workload(c, rng.below(256), 0),
            1 => line(
                "started(linux.start_workload(\"/nonexistent/xtarget-fuzz-no-such-tool\", []))".into(),
                format!("linux.start_workload(\"/nonexistent/xtarget-fuzz-no-such-tool\"): {NO_ENTRY}"),
            ),
            _ => (
                format!("  println(\"c{c} ${{started(linux.start_workload(\"/bin/sleep\", [\"0.05\"]))}} ${{string.ends_with(started(linux.start_workload(\"/bin/true\", [])), \"is still running\")}} ${{ended(linux.wait_workload(0))}}\")"),
                format!("c{c} started true ended 0"),
            ),
        },
        "linux.wait_workload" => match rng.below(4) {
            0 => workload(c, rng.below(256), 60000),
            1 => line("ended(linux.wait_workload(0))".into(), "linux.wait_workload(0): no workload is running".into()),
            2 => (
                format!("  println(\"c{c} ${{started(linux.start_workload(\"/bin/sleep\", [\"0.2\"]))}} ${{ended(linux.wait_workload(1))}} ${{ended(linux.wait_workload(0))}}\")"),
                format!("c{c} started running ended 0"),
            ),
            _ => {
                // Not SIGHUP: under `nohup` it is ignored, and a child inherits that.
                let signal = *rng.pick(&[9u32, 10, 15]);
                (
                    format!("  println(\"c{c} ${{started(linux.start_workload(\"/bin/sh\", [\"-c\", \"kill -{signal} $$\"]))}} ${{ended(linux.wait_workload(0))}}\")"),
                    format!("c{c} started ended {}", 128 + signal),
                )
            }
        },
        "linux.power_off" => line("off(linux.power_off())".into(), "refused".into()),
        "linux.since_boot_ns" => line("clock(linux.since_boot_ns(), linux.since_boot_ns())".into(), "forward".into()),
        "linux.mount" => {
            let flag = *rng.pick(&["", ", nosuid: true", ", nodev: true, noexec: true", ", readonly: true", ", data: \"mode=0755\""]);
            line(
                format!("said(linux.mount(linux.Mount {{ source: \"{interface}\", target: \"/nonexistent/{interface}\", fstype: \"tmpfs\"{flag} }}))"),
                format!("linux.mount(\"{interface}\", \"/nonexistent/{interface}\"): {NO_ENTRY}"),
            )
        }
        "linux.interface_up" => line(
            format!("said(linux.interface_up(\"{interface}\"))"),
            format!("linux.interface_up(\"{interface}\"): {NO_DEVICE}"),
        ),
        "linux.add_address" => {
            let over = 33 + rng.below(100);
            if rng.chance(1, 3) {
                line(
                    format!("said(linux.add_address(\"{interface}\", net.parse_ip(\"{ip}\")!, {over}))"),
                    format!("linux.add_address(\"{interface}\", {ip}/{over}): the prefix {over} is not 0 to 32"),
                )
            } else {
                line(
                    format!("said(linux.add_address(\"{interface}\", net.parse_ip(\"{ip}\")!, {prefix}))"),
                    format!("linux.add_address(\"{interface}\", {ip}/{prefix}): {NO_DEVICE}"),
                )
            }
        }
        _ => line(
            format!("said(linux.set_default_route(\"{interface}\", net.parse_ip(\"{ip}\")!))"),
            format!("linux.set_default_route(\"{interface}\", {ip}): {NO_DEVICE}"),
        ),
    }
}

const IMPORTS: &str = "import linux\nimport net\n\n";

/// Parity program `index` of the campaign seeded `seed`, centred on `func`.
pub fn parity_program(func: &str, seed: u64, index: u64) -> String {
    let mut rng = SplitMix64::for_program(seed, index);
    let mut body = String::new();
    let mut s = format!("// generated by xtarget-fuzz — declared-targets inspection of {func}, seed {seed}, program {index}\n// expected stdout, by construction:\n");
    for c in 0..3 + rng.below(4) {
        let (line, want) = case(func, &mut rng, u64::from(c));
        body.push_str(&line);
        body.push('\n');
        s.push_str(EXPECT_MARKER);
        s.push_str(&want);
        s.push('\n');
    }
    s.push_str(IMPORTS);
    s.push_str(HELPERS);
    s.push_str("\neffect fn main() -> Unit = {\n");
    s.push_str(&body);
    s.push_str("  let _net = net.parse_ip(\"10.0.0.1\")!\n}\n");
    s
}

/// The probed call, an `Int` the loop adds up. Both workload calls need each
/// other, so each is measured as the pair.
fn measured(func: &str) -> &'static str {
    match func {
        "linux.start_workload" | "linux.wait_workload" => "(linux.start_workload(\"/bin/true\", [])! * 0 + (linux.wait_workload(0)! ?? 9))",
        "linux.power_off" => "string.len(off(linux.power_off()))",
        "linux.since_boot_ns" => "(linux.since_boot_ns() * 0 + 1)",
        "linux.mount" => "string.len(said(linux.mount(linux.Mount { source: \"none\", target: \"/nonexistent/xfuzz\", fstype: \"tmpfs\", nosuid: true })))",
        "linux.interface_up" => "string.len(said(linux.interface_up(\"xfuzz0\")))",
        "linux.add_address" => "string.len(said(linux.add_address(\"xfuzz0\", ip, 24)))",
        _ => "string.len(said(linux.set_default_route(\"xfuzz0\", ip)))",
    }
}

/// The complexity probe: `k` calls. None of them takes a size, so `n` only
/// sizes a value the program keeps. Without the call the loop only counts.
pub fn call_program(func: &str, n: u64, k: u64, with_call: bool) -> String {
    let mut s = format!("{IMPORTS}{HELPERS}\neffect fn main() -> Unit = {{\n");
    let _ = writeln!(s, "  let input = bytes.from_list(list.repeat(97, {n}))\n  let ip = net.parse_ip(\"10.0.0.2\")!");
    let _ = writeln!(s, "  var acc = 0\n  var i = 0\n  while i < {k} {{");
    if with_call {
        let _ = writeln!(s, "    acc = acc + {}", measured(func));
    }
    s.push_str("    acc = acc + 1\n    i = i + 1\n  }\n  let _keep = bytes.len(input) + string.len(net.ip_to_string(ip))\n  println(\"${acc}\")\n}\n");
    s
}

/// The diamond's call over its input `i`, and what it must print for it.
fn diamond_call(func: &str) -> (&'static str, fn(u32) -> String) {
    match func {
        "linux.start_workload" | "linux.wait_workload" => (
            "{\n  let s = started(linux.start_workload(\"/bin/sh\", [\"-c\", \"exit ${i}\"]))\n  \"${s} ${ended(linux.wait_workload(0))}\"\n}",
            |i| format!("started ended {i}"),
        ),
        "linux.power_off" => ("off(linux.power_off())", |_| "refused".into()),
        "linux.since_boot_ns" => ("clock(linux.since_boot_ns(), linux.since_boot_ns())", |_| "forward".into()),
        "linux.mount" => (
            "said(linux.mount(linux.Mount { source: \"none\", target: \"/nonexistent/${i}\", fstype: \"tmpfs\" }))",
            |i| format!("linux.mount(\"none\", \"/nonexistent/{i}\"): {NO_ENTRY}"),
        ),
        "linux.interface_up" => ("said(linux.interface_up(\"xfuzz${i}\"))", |i| format!("linux.interface_up(\"xfuzz{i}\"): {NO_DEVICE}")),
        "linux.add_address" => (
            "said(linux.add_address(\"xfuzz${i}\", net.parse_ip(\"10.0.0.2\")!, 24))",
            |i| format!("linux.add_address(\"xfuzz{i}\", 10.0.0.2/24): {NO_DEVICE}"),
        ),
        _ => (
            "said(linux.set_default_route(\"xfuzz${i}\", net.parse_ip(\"10.0.0.1\")!))",
            |i| format!("linux.set_default_route(\"xfuzz{i}\", 10.0.0.1): {NO_DEVICE}"),
        ),
    }
}

/// The diamond: `base` wraps the call, `left` and `right` wrap `base`, and
/// `main` calls directly and through both on three inputs.
pub fn diamond_project(func: &str) -> Project {
    let (call, _) = diamond_call(func);
    let base = format!("{IMPORTS}{}\npub effect fn call(i: Int) -> String = {call}\n\npub fn parsed(s: String) -> Bool = net.parse_ip(s)? != none\n", HELPERS.replace("local fn", "fn"));
    let path = String::from("import self.base\n\npub effect fn call(i: Int) -> String = base.call(i)!\n");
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
    let (_, want) = diamond_call(func);
    let mut out = String::new();
    for v in ["d", "l", "r"] {
        for i in 0..3 {
            let _ = writeln!(out, "{v} = {}", want(i));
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
                assert!(want.lines().count() >= 3, "{p}");
                assert!(p.contains(&format!("{func}(")), "{p}");
            }
            assert!(call_program(func, 10, 2, true).contains(&format!("{func}(")));
            assert!(!call_program(func, 10, 2, false).contains(&format!("{func}(")));
            assert_eq!(diamond_expected(func).lines().count(), 9);
        }
    }
}
