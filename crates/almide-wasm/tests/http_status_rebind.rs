mod harness;
use harness::run_wasm;

fn bytes_requested(src: &str, want: &str) -> u64 {
    let ir = almide_spine::s5::lower_to_ir("http_status_rebind.almd", src).expect("front");
    let bytes = {
        let _armed = almide_wasm::alloc_count::CountGuard::set();
        almide_wasm::emit_program(&ir).expect("the structural leg lowers the probe")
    };
    let r = run_wasm(&bytes).expect("run");
    let c = r.alloc_count.expect("the armed module exports the counters");
    assert_eq!(r.stdout, want);
    assert_eq!(c.allocs, c.frees, "leaked {} block(s)", c.allocs.abs_diff(c.frees));
    c.bytes
}

fn program(headers: u32, steps: u32) -> String {
    format!(
        "import http

effect fn main() -> Unit = {{
  var x = http.with_headers(200, \"b\", list.range(0, {headers}) |> list.map((i) => (\"k${{i}}\", \"v\")))
  var i = 0
  while i < {steps} {{
    x = http.set_status(x, 200 + i % 2)
    i = i + 1
  }}
  println(\"${{http.status(x)}} ${{list.len(http.headers(x))}}\")
}}
"
    )
}

#[test]
fn setting_the_status_in_a_loop_does_not_copy_the_headers() {
    let headers = 2000;
    let listed = headers + 1;
    let base = bytes_requested(&program(headers, 0), &format!("200 {listed}\n"));
    for steps in [200, 4096] {
        let code = if steps % 2 == 0 { 201 } else { 200 };
        let want = format!("{code} {listed}\n");
        let looped = bytes_requested(&program(headers, steps), &want);
        let per_step = looped.saturating_sub(base) / u64::from(steps);
        assert!(per_step < 256, "{per_step} bytes per status step over {headers} headers ({base} to build, {looped} with {steps} steps) — the step copies the headers");
    }
}

#[test]
fn an_alias_taken_before_the_rebind_keeps_the_old_status() {
    let src = "import http

effect fn main() -> Unit = {
  var x = http.with_headers(200, \"b\", [(\"k\", \"v\")])
  let old = x
  x = http.set_status(x, 201)
  var i = 0
  while i < 3 {
    let before = x
    x = http.set_status(x, 300 + i)
    println(\"${http.status(before)} ${http.status(x)}\")
    i = i + 1
  }
  println(\"${http.status(old)} ${http.status(x)} ${http.header(x, \"k\") ?? \"\"}\")
}
";
    bytes_requested(src, "201 300\n300 301\n301 302\n200 302 v\n");
}
