use std::process::Command;

fn almide() -> Command {
    Command::new(env!("CARGO_BIN_EXE_almide"))
}

fn run_counted(src: &str) -> (String, u64) {
    let dir = tempfile::tempdir().expect("scratch");
    let file = dir.path().join("writeback.almd");
    std::fs::write(&file, src).expect("source");
    let out = almide()
        .arg("run")
        .arg(&file)
        .args(["--target", "wasm"])
        .env("ALMIDE_WASM_ALLOC_COUNT", "1")
        .output()
        .expect("wasm run");
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(out.status.success(), "{stderr}");
    let field = |k: &str| -> u64 {
        stderr
            .split_whitespace()
            .find_map(|w| w.strip_prefix(k)?.parse().ok())
            .unwrap_or_else(|| panic!("no {k} in {stderr}"))
    };
    assert_eq!(field("live="), 0, "{stderr}");
    (String::from_utf8_lossy(&out.stdout).to_string(), field("bytes="))
}

fn program(ret_ty: &str, ret: &str, bind: &str, calls: u32) -> String {
    format!(
        "fn fill(mut out: Bytes, n: Int) -> {ret_ty} = {{
  var k = 0
  while k < n {{
    bytes.push(out, 7)
    k = k + 1
  }}
  {ret}
}}

effect fn main() -> Unit = {{
  var out = bytes.zeros(0)
  var acc = 0
  var i = 0
  while i < {calls} {{
    {bind}
    i = i + 1
  }}
  println(\"${{bytes.len(out)}} ${{acc}}\")
}}
"
    )
}

fn per_call(ret_ty: &str, ret: &str, bind: &str, calls: u32, want: &str) -> u64 {
    let (out0, base) = run_counted(&program(ret_ty, ret, bind, 0));
    assert_eq!(out0, "0 0\n");
    let (out, looped) = run_counted(&program(ret_ty, ret, bind, calls));
    assert_eq!(out, want);
    looped.saturating_sub(base) / u64::from(calls)
}

#[test]
fn a_mut_buffer_call_returning_a_heap_value_is_linear_at_rolled_and_unrolled_bounds() {
    let shapes = [
        ("tuple", "(Int, String)", "(1, \"s\")", "let (r, s) = fill(out, 64)\n    acc = acc + r + string.len(s)"),
        ("String", "String", "\"abc\"", "let r = fill(out, 64)\n    acc = acc + string.len(r) - 1"),
        ("Int", "Int", "2", "acc = acc + fill(out, 64)"),
    ];
    let mut bad = Vec::new();
    for (name, ret_ty, ret, bind) in shapes {
        for calls in [1000u32, 4096] {
            let b = per_call(ret_ty, ret, bind, calls, &format!("{} {}\n", 64 * calls, 2 * calls));
            if b >= 1024 {
                bad.push(format!("{name}: {b} bytes per call at bound {calls}"));
            }
        }
    }
    assert!(bad.is_empty(), "the call copies the buffer:\n{}", bad.join("\n"));
}
