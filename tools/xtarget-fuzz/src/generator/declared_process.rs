//! The declared-targets probes of the process functions off the stock wasm
//! leg (#5127, #5128, #5129): `process.current_exe` (`@targets(native)`),
//! `process.output_bytes` and `process.spawn_detached` (`@targets(native,
//! embedded)`). Every program states the stdout it must print, as the
//! wasmhost probes in `declared_gen.rs` do, so each declared leg is checked
//! against output.

use std::fmt::Write as _;

use super::identity::EXPECT_MARKER;
use super::Project;
use crate::rng::SplitMix64;

/// The functions this module probes.
pub const RECIPES: &[&str] = &["process.current_exe", "process.output_bytes", "process.spawn_detached"];

/// A command that does not exist: the spawn err path.
const MISSING: &str = "/nonexistent/xtarget-fuzz-no-such-tool";

/// Almide text shared by the parity programs and the diamond.
const HELPERS: &str = r#"local fn kept(r: Result[process.ProcessBytes, String]) -> String = match r {
  ok(b) => "ok ${b.code} ${bytes.len(b.stdout)} ${bytes.len(b.stderr)} ${b.cut} ${bytes.to_list(bytes.slice(b.stdout, 0, 4))}",
  err(e) => if string.starts_with(e, "process.output_bytes(\"/nonexistent/") then "refused" else "err ${e}",
}

local fn named(r: Result[String, String]) -> String = match r {
  ok(p) => if string.len(p) > 0 then "named" else "empty",
  err(e) => "err ${e}",
}

local fn started(r: Result[Int, String]) -> String = match r {
  ok(pid) => if pid > 0 then "started" else "no pid",
  err(e) => if string.starts_with(e, "process.spawn_detached(\"/nonexistent/") then "refused" else "err ${e}",
}
"#;

fn cat() -> String {
    "process.ProcessCommand { cmd: \"/bin/cat\", args: [] }".to_string()
}

fn sized(n: u64, fill: u8) -> String {
    format!("bytes.from_list(list.repeat({fill}, {n}))")
}

/// What `kept` prints for `n` bytes of `fill` through `cat` under `max`.
fn kept_line(n: u64, fill: u8, max: u64) -> String {
    let len = if max == 0 { n } else { n.min(max) };
    let cut = max > 0 && n > max;
    let head: Vec<String> = (0..len.min(4)).map(|_| fill.to_string()).collect();
    format!("ok 0 {len} 0 {cut} [{}]", head.join(", "))
}

/// One parity case of `func`: (the line it prints, the line it must print).
fn case(func: &str, rng: &mut SplitMix64, c: u64) -> (String, String) {
    match func {
        "process.current_exe" => match rng.below(3) {
            0 => (format!("  println(\"c{c} \" + named(process.current_exe()))"), format!("c{c} named")),
            1 => (
                format!("  let e{c} = process.current_exe() ?? \"\"\n  println(\"c{c} ${{string.len(e{c}) > 0}}\")"),
                format!("c{c} true"),
            ),
            _ => (format!("  println(\"c{c} \" + named(again()))"), format!("c{c} named")),
        },
        "process.output_bytes" => {
            let n = *rng.pick(&[0u64, 1, 4, 5, 63, 64, 65, 4096, 70000]);
            let fill = rng.below(256) as u8;
            let max = *rng.pick(&[0u64, 1, 4, 64, 4096]);
            match rng.below(4) {
                0 => (
                    format!("  println(\"c{c} \" + kept(process.output_bytes({}, {}, {max})))", cat(), sized(n, fill)),
                    format!("c{c} {}", kept_line(n, fill, max)),
                ),
                1 => (
                    format!(
                        "  println(\"c{c} \" + kept(process.output_bytes(process.ProcessCommand {{ cmd: \"{MISSING}\", args: [] }}, {}, {max})))",
                        sized(n, fill)
                    ),
                    format!("c{c} refused"),
                ),
                2 => (
                    format!("  println(\"c{c} \" + kept(process.output_bytes({}, {}, -{})))", cat(), sized(n, fill), 1 + max),
                    format!("c{c} err process.output_bytes(\"/bin/cat\"): max is -{}, below 0", 1 + max),
                ),
                _ => (
                    format!("  println(\"c{c} \" + (twice({}, {max}) ?? \"refused\"))", sized(n, fill)),
                    format!("c{c} {}", 2 * if max == 0 { n } else { n.min(max) }),
                ),
            }
        }
        _ => match rng.below(4) {
            0 => (
                format!(
                    "  println(\"c{c} \" + started(process.spawn_detached(process.ProcessCommand {{ cmd: \"/bin/echo\", args: [\"c{c}\"] }}, \"detached-{c}.log\")))"
                ),
                format!("c{c} started"),
            ),
            1 => (
                format!(
                    "  println(\"c{c} \" + started(process.spawn_detached(process.ProcessCommand {{ cmd: \"{MISSING}\", args: [] }}, \"detached-{c}.log\")))"
                ),
                format!("c{c} refused"),
            ),
            2 => (
                format!(
                    "  println(\"c{c} \" + started(process.spawn_detached(process.ProcessCommand {{ cmd: \"/bin/echo\", args: [], stdin: \"x\" }}, \"detached-{c}.log\")))"
                ),
                format!("c{c} err process.spawn_detached(\"/bin/echo\"): a detached child reads no stdin, so c.stdin must be empty"),
            ),
            _ => (
                format!(
                    "  println(\"c{c} \" + started(process.spawn_detached(process.ProcessCommand {{ cmd: \"/bin/echo\", args: [], timeout_ms: {} }}, \"detached-{c}.log\")))",
                    1 + rng.below(1000)
                ),
                format!("c{c} err process.spawn_detached(\"/bin/echo\"): a detached child has no deadline, so c.timeout_ms must be 0"),
            ),
        },
    }
}

/// Parity program `index` of the campaign seeded `seed`, centred on `func`.
pub fn parity_program(func: &str, seed: u64, index: u64) -> String {
    let mut rng = SplitMix64::for_program(seed, index);
    let mut body = String::new();
    let mut expected = Vec::new();
    for c in 0..3 + rng.below(4) {
        let (line, want) = case(func, &mut rng, u64::from(c));
        body.push_str(&line);
        body.push('\n');
        expected.push(want);
    }
    let mut s = format!("// generated by xtarget-fuzz — declared-targets inspection of {func}, seed {seed}, program {index}\n// expected stdout, by construction:\n");
    for line in &expected {
        s.push_str(EXPECT_MARKER);
        s.push_str(line);
        s.push('\n');
    }
    s.push_str("import process\n\n");
    s.push_str(HELPERS);
    s.push_str("\nlocal effect fn again() -> Result[String, String] = {\n  let a = process.current_exe()!\n  let b = process.current_exe()!\n  if a == b then ok(b) else err(\"two answers\")\n}\n");
    let _ = writeln!(
        s,
        "\nlocal effect fn twice(b: Bytes, max: Int) -> Result[String, String] = {{\n  let x = process.output_bytes({}, b, max)!\n  let y = process.output_bytes({}, b, max)!\n  ok(\"${{bytes.len(x.stdout) + bytes.len(y.stdout)}}\")\n}}",
        cat(),
        cat()
    );
    s.push_str("\neffect fn main() -> Unit = {\n");
    s.push_str(&body);
    s.push_str("}\n");
    s
}

/// The probed call on a payload of size `n` (an Almide expression of the
/// value the loop adds up).
fn measured(func: &str) -> &'static str {
    match func {
        "process.current_exe" => "string.len(process.current_exe()!)",
        "process.output_bytes" => "bytes.len(process.output_bytes(process.ProcessCommand { cmd: \"/bin/cat\", args: [] }, input, 0)!.stdout)",
        // The child drops the meter's preload before it runs (`env -u`
        // execs, so env's own exit writes no count): a detached child may
        // end after this program, and its count would replace the program's.
        _ => "process.spawn_detached(process.ProcessCommand { cmd: \"/usr/bin/env\", args: [\"-u\", \"LD_PRELOAD\", \"-u\", \"MEMSHIM_OUT\", \"/bin/true\"] }, \"detached.log\")! * 0 + 1",
    }
}

/// The complexity probe: `k` calls, each on `n` bytes for `output_bytes`
/// (the others take no size). Without the call the loop only counts.
pub fn call_program(func: &str, n: u64, k: u64, with_call: bool) -> String {
    let mut s = String::from("import process\n\neffect fn main() -> Unit = {\n");
    let _ = writeln!(s, "  let input = bytes.from_list(list.repeat(97, {n}))");
    let _ = writeln!(s, "  var acc = 0\n  var i = 0\n  while i < {k} {{");
    if with_call {
        let _ = writeln!(s, "    acc = acc + {}", measured(func));
    }
    s.push_str("    acc = acc + 1\n    i = i + 1\n  }\n  let _keep = bytes.len(input)\n  println(\"${acc}\")\n}\n");
    s
}

/// The diamond: `base` wraps the call, `left` and `right` wrap `base`, and
/// `main` calls directly and through both on three inputs.
pub fn diamond_project(func: &str) -> Project {
    let (sig, call, args) = match func {
        "process.current_exe" => ("(i: Int) -> String", "named(process.current_exe())", ["0", "1", "2"]),
        "process.output_bytes" => (
            "(i: Int) -> String",
            "kept(process.output_bytes(process.ProcessCommand { cmd: \"/bin/cat\", args: [] }, bytes.from_list(list.repeat(120, i * 5)), 7))",
            ["0", "1", "2"],
        ),
        _ => (
            "(i: Int) -> String",
            "started(process.spawn_detached(process.ProcessCommand { cmd: \"/bin/echo\", args: [\"${i}\"] }, \"diamond-${i}.log\"))",
            ["0", "1", "2"],
        ),
    };
    let base = format!("import process\n\n{}\npub effect fn call{sig} = {call}\n", HELPERS.replace("local fn", "fn"));
    let path = format!("import self.base\n\npub effect fn call{sig} = base.call(i)!\n");
    let mut main = String::from("import self.base\nimport self.left\nimport self.right\n\neffect fn main() -> Unit = {\n");
    for (v, f) in [("d", "base.call"), ("l", "left.call"), ("r", "right.call")] {
        for a in args {
            let _ = writeln!(main, "  println(\"{v} = \" + {f}({a})!)");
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
    let lines: Vec<String> = match func {
        "process.current_exe" => vec!["named".into(); 3],
        "process.output_bytes" => (0..3u64).map(|i| kept_line(i * 5, 120, 7)).collect(),
        _ => vec!["started".into(); 3],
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
                assert!(want.lines().count() >= 3, "{p}");
                assert!(p.contains(&format!("{func}(")), "{p}");
            }
            assert!(call_program(func, 10, 2, true).contains(&format!("{func}(")));
            assert!(!call_program(func, 10, 2, false).contains(&format!("{func}(")));
            assert_eq!(diamond_expected(func).lines().count(), 9);
        }
    }

    #[test]
    fn a_cut_output_keeps_the_limit() {
        assert_eq!(kept_line(70000, 3, 64), "ok 0 64 0 true [3, 3, 3, 3]");
        assert_eq!(kept_line(1, 3, 0), "ok 0 1 0 false [3]");
        assert_eq!(kept_line(0, 3, 4), "ok 0 0 0 false []");
    }
}
