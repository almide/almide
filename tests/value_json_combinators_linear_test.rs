#[path = "support/cpu_time.rs"]
mod cpu_time;
use cpu_time::reap_cpu_time;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

fn has_wasmtime() -> bool {
    let ok = Command::new("wasmtime").arg("--version").output().is_ok();
    if !ok {
        assert!(
            std::env::var_os("ALMIDE_EXPECT_TOOLS").is_none(),
            "ALMIDE_EXPECT_TOOLS: wasmtime is not on PATH"
        );
        eprintln!("skipping: wasmtime is not on PATH");
    }
    ok
}

const OBJ: &str = r#"fn obj(p: String, n: Int) -> Value =
  value.object(list.range(0, n) |> list.map((i) => ("${p}${i}", value.int(i))))

fn ends(ks: List[String], mid: Int) -> String =
  "${list.len(ks)} ${list.first(ks) ?? "-"} ${list.get(ks, mid) ?? "-"} ${list.last(ks) ?? "-"}"
"#;

fn merge_src(n: usize) -> String {
    let half = n / 2;
    format!(
        r#"import json

{OBJ}
fn main() -> Unit = {{
  let m = value.merge(obj("a", {n}), obj("b", {n}))
  println(ends(list.map(value.as_object(m) ?? [], (kv) => kv.0), {n}))
  let o = value.merge(obj("k", {n}), value.object(list.range(0, {half}) |> list.map((i) => ("k${{i * 2}}", value.string("v")))))
  println("${{ends(list.map(value.as_object(o) ?? [], (kv) => kv.0), {half})}} ${{json.stringify(value.pick(o, ["k0", "k1", "k2"]))}}")
}}
"#
    )
}

fn merge_want(n: usize) -> String {
    let half = n / 2;
    format!(
        "{} a0 b0 b{}\n{n} k0 k{half} k{} {{\"k0\":\"v\",\"k1\":1,\"k2\":\"v\"}}\n",
        2 * n,
        n - 1,
        n - 1
    )
}

fn merge_self_src(n: usize) -> String {
    format!(
        r#"import json
{OBJ}
effect fn main() -> Unit = {{
  let v = json.parse(json.stringify(obj("k", {n})))!
  let m = value.merge(v, v)
  println("${{ends(list.map(value.as_object(m) ?? [], (kv) => kv.0), 1)}} ${{json.stringify(value.pick(m, ["k1"]))}}")
}}
"#
    )
}

fn merge_self_want(n: usize) -> String {
    format!("{n} k0 k1 k{} {{\"k1\":1}}\n", n - 1)
}

fn pick_src(n: usize) -> String {
    format!(
        r#"{OBJ}
fn main() -> Unit = {{
  let v = obj("k", {n})
  let ks = list.reverse(list.range(0, {n}) |> list.map((i) => "k${{i}}"))
  println("${{ends(list.map(value.as_object(value.pick(v, ks)) ?? [], (kv) => kv.0), 1)}} ${{list.len(list.map(value.as_object(value.omit(v, ks)) ?? [], (kv) => kv.0))}}")
  let evens = list.range(0, {n} / 2) |> list.map((i) => "k${{i * 2}}")
  println("${{ends(list.map(value.as_object(value.omit(v, evens)) ?? [], (kv) => kv.0), 0)}} ${{ends(list.map(value.as_object(value.pick(v, evens)) ?? [], (kv) => kv.0), 1)}}")
}}
"#
    )
}

fn pick_want(n: usize) -> String {
    let half = n / 2;
    format!(
        "{n} k0 k1 k{} 0\n{half} k1 k1 k{} {half} k0 k2 k{}\n",
        n - 1,
        n - 1,
        n - 2
    )
}

fn set_obj_src(n: usize) -> String {
    format!(
        r#"import json
effect fn main() -> Unit = {{
  var acc = value.object([])
  for i in 0..<{n} {{
    acc = value.set_path(acc, value.key(value.root(), "k${{i}}"), value.int(i))!
  }}
  acc = value.set_path(acc, value.key(value.root(), "k0"), value.string("again"))!
  let ks = list.map(value.as_object(acc) ?? [], (kv) => kv.0)
  println("${{list.len(ks)}} ${{list.first(ks) ?? "-"}} ${{list.last(ks) ?? "-"}} ${{json.stringify(value.pick(acc, ["k0", "k1"]))}}")
}}
"#
    )
}

fn set_obj_or_src(n: usize) -> String {
    set_obj_src(n).replace(
        "value.int(i))!\n",
        "value.int(i)) ?? value.null()\n",
    )
}

fn set_obj_want(n: usize) -> String {
    format!("{n} k0 k{} {{\"k0\":\"again\",\"k1\":1}}\n", n - 1)
}

fn set_arr_src(n: usize) -> String {
    format!(
        r#"import json
effect fn main() -> Unit = {{
  var acc = value.array(list.repeat(value.int(0), {n}))
  for i in 0..<{n} {{
    acc = value.set_path(acc, value.index(value.root(), i), value.int(i + 1))!
  }}
  acc = value.set_path(acc, value.index(value.root(), {n} - 1), value.string("last"))!
  let xs = value.as_array(acc) ?? []
  println("${{list.len(xs)}} ${{json.stringify(list.first(xs) ?? value.null())}} ${{json.stringify(list.get(xs, {n} - 2) ?? value.null())}} ${{json.stringify(list.last(xs) ?? value.null())}}")
}}
"#
    )
}

fn set_arr_want(n: usize) -> String {
    format!("{n} 1 {} \"last\"\n", n - 1)
}

fn almide(dir: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_almide"))
        .args(args)
        .current_dir(dir)
        .output()
        .expect("spawn almide")
}

fn native(dir: &Path, src: &str) -> (String, Duration) {
    std::fs::write(dir.join("probe.almd"), src).expect("write");
    let b = almide(dir, &["build", "probe.almd", "-o", "probe.bin"]);
    assert!(b.status.success(), "native build failed:\n{}", String::from_utf8_lossy(&b.stderr));
    let t = Instant::now();
    let o = Command::new(dir.join("probe.bin")).output().expect("spawn native");
    let took = t.elapsed();
    assert!(o.status.success(), "native run failed:\n{}", String::from_utf8_lossy(&o.stderr));
    (String::from_utf8(o.stdout).expect("utf8"), took)
}

fn stock_fueled(dir: &Path, src: &str, fuel: u64) -> Result<String, String> {
    std::fs::write(dir.join("probe.almd"), src).expect("write");
    let b = almide(dir, &["build", "probe.almd", "--target", "wasm", "-o", "probe.wasm"]);
    assert!(b.status.success(), "wasm build failed:\n{}", String::from_utf8_lossy(&b.stderr));
    let o = Command::new("wasmtime")
        .args(["run", "--dir=.", "-W"])
        .arg(format!("fuel={fuel}"))
        .arg("probe.wasm")
        .current_dir(dir)
        .output()
        .expect("spawn wasmtime");
    if o.status.success() {
        Ok(String::from_utf8(o.stdout).expect("utf8"))
    } else {
        Err(String::from_utf8_lossy(&o.stderr).chars().take(300).collect())
    }
}

type Cell = (&'static str, fn(usize) -> String, fn(usize) -> String);
const MERGE: Cell = ("value.merge (disjoint)", merge_src, merge_want);
const MERGE_SELF: Cell = ("value.merge (v, v)", merge_self_src, merge_self_want);
const PICK_OMIT: Cell = ("value.pick / value.omit", pick_src, pick_want);
const SET_OBJ: Cell = ("value.set_path (object fold)", set_obj_src, set_obj_want);
const SET_ARR: Cell = ("value.set_path (array fold)", set_arr_src, set_arr_want);
const SET_OBJ_OR: Cell = ("value.set_path (object fold, `?? fallback`)", set_obj_or_src, set_obj_want);

fn wasm_doubling((name, src, want): Cell, n: usize, fuel_n: u64) {
    if !has_wasmtime() {
        return;
    }
    let dir = tempfile::tempdir().expect("scratch");
    for (size, fuel) in [(n, fuel_n), (2 * n, fuel_n * 2)] {
        let program = src(size);
        let (native_out, _) = native(dir.path(), &program);
        assert_eq!(native_out, want(size), "{name} native answer at {size}");
        match stock_fueled(dir.path(), &program, fuel) {
            Ok(got) => assert_eq!(got, native_out, "{name} wasm differs from native at {size}"),
            Err(e) => panic!("{name} at {size} ran out of its {fuel} fuel budget on wasm — O(n·m) again?\n{e}"),
        }
    }
}

#[test]
fn value_merge_is_linear_on_wasm() {
    wasm_doubling(MERGE, 40_000, 1_000_000_000);
}

#[test]
fn value_merge_of_a_value_with_itself_is_linear_on_wasm() {
    wasm_doubling(MERGE_SELF, 40_000, 1_500_000_000);
}

#[test]
fn value_pick_and_omit_are_linear_on_wasm() {
    wasm_doubling(PICK_OMIT, 40_000, 750_000_000);
}

const OBJ_FOLD_FUEL: u64 = 165_000_000;
const ARR_FOLD_FUEL: u64 = 60_000_000;

#[test]
fn value_set_path_object_fold_is_linear_on_wasm() {
    wasm_doubling(SET_OBJ, 20_000, OBJ_FOLD_FUEL);
}

#[test]
fn value_set_path_array_fold_is_linear_on_wasm() {
    wasm_doubling(SET_ARR, 20_000, ARR_FOLD_FUEL);
}

#[test]
fn value_set_path_fallback_fold_is_linear_on_wasm() {
    let src = set_obj_or_src(4);
    assert!(src.contains("?? value.null()") && !src.contains(")!\n  }"), "the fallback spelling:\n{src}");
    wasm_doubling(SET_OBJ_OR, 20_000, OBJ_FOLD_FUEL);
}

#[test]
fn native_bodies_stay_fast_at_the_issue_sizes() {
    let dir = tempfile::tempdir().expect("scratch");
    for ((name, src, want), size, growth) in [
        (MERGE, 80_000, 8),
        (MERGE_SELF, 160_000, 8),
        (PICK_OMIT, 80_000, 8),
        (SET_OBJ, 40_000, 8),
        (SET_ARR, 80_000, 8),
    ] {
        let quarter = size / 4;
        let full_bin = built(dir.path(), "full", &src(size));
        let small_bin = built(dir.path(), "quarter", &src(quarter));
        let (mut full, mut small) = (Duration::MAX, Duration::MAX);
        for _ in 0..ROUNDS {
            let (got, took) = run_bin(&small_bin);
            assert_eq!(got, want(quarter), "{name} native answer at {quarter}");
            small = small.min(took);
            let (got, took) = run_bin(&full_bin);
            assert_eq!(got, want(size), "{name} native answer at {size}");
            full = full.min(took);
        }
        assert!(
            full < small * growth,
            "{name} took {full:?} of CPU on native at {size} against {small:?} at {quarter} — quadratic again?"
        );
    }
}

#[test]
fn indexed_objects_answer_like_the_pair_scan_on_both_legs() {
    let src = r#"import json

effect fn fold(n: Int) -> Value = {
  var acc = value.object([])
  for i in 0..<n {
    acc = value.set_path(acc, value.key(value.root(), "k${(i * 7) % n}"), value.int(i))!
  }
  acc = value.set_path(acc, value.key(value.root(), "k3"), value.string("again"))!
  acc = value.set_path(acc, value.key(value.key(value.root(), "k5"), "in"), value.int(5))!
  acc = value.set_path(acc, value.key(value.root(), "z"), value.null())!
  acc
}

fn dups(n: Int) -> Value =
  value.object(list.range(0, n) |> list.map((i) => ("d${i % 5}", value.int(i))))

effect fn main() -> Unit = {
  for n in [3, 15, 16, 17, 40] {
    let v = fold(n)!
    println(json.stringify(v))
    println("${json.stringify(value.get(v, "k3") ?? value.null())} ${json.stringify(value.get(v, "k${n - 1}") ?? value.null())} ${json.stringify(value.get(v, "nope") ?? value.null())}")
    let d = dups(n)
    println(json.stringify(d))
    let m = value.merge(v, value.object([("k0", value.bool(true)), ("new", value.int(1)), ("k1", value.int(9))]))
    println(json.stringify(value.merge(m, d)))
    println(json.stringify(value.pick(m, ["new", "k1", "k0", "zz"])))
    let text = json.stringify(v)
    let back = json.parse(text)!
    println(json.stringify(value.set_path(back, value.key(value.root(), "k1"), value.int(-1))!))
    let rep = "${string.drop_end(text, 1)},\"k1\":0}"
    match json.parse(rep) {
      ok(_) => println("accepted"),
      err(e) => println(e),
    }
  }
}
"#;
    let dir = tempfile::tempdir().expect("scratch");
    let (native_out, _) = native(dir.path(), src);
    assert_eq!(native_out.lines().count(), 35, "native answer:\n{native_out}");
    assert_eq!(
        native_out.lines().next(),
        Some(r#"{"k0":0,"k1":1,"k2":2,"k3":"again","k5":{"in":5},"z":null}"#),
        "native answer:\n{native_out}"
    );
    assert!(
        native_out.lines().nth(28).is_some_and(|l| l.starts_with(r#"{"k0":0,"k7":1,"k14":2,"k21":3,"#)),
        "the 40-key fold lost insertion order:\n{native_out}"
    );
    assert!(native_out.contains("json: duplicate key"), "a repeated key past 16 was accepted:\n{native_out}");
    if !has_wasmtime() {
        return;
    }
    match stock_fueled(dir.path(), src, 50_000_000_000) {
        Ok(got) => assert_eq!(got, native_out, "wasm differs from native"),
        Err(e) => panic!("wasm run failed: {e}"),
    }
}

fn built(dir: &Path, stem: &str, src: &str) -> std::path::PathBuf {
    let file = format!("{stem}.almd");
    let bin = format!("{stem}.bin");
    std::fs::write(dir.join(&file), src).expect("write");
    let b = almide(dir, &["build", &file, "-o", &bin]);
    assert!(b.status.success(), "native build failed:\n{}", String::from_utf8_lossy(&b.stderr));
    dir.join(bin)
}

const ROUNDS: usize = 5;

fn run_bin(bin: &Path) -> (String, Duration) {
    let t = Instant::now();
    let mut child = Command::new(bin)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("spawn native");
    let mut out = String::new();
    let mut err = String::new();
    use std::io::Read;
    child.stdout.take().expect("piped").read_to_string(&mut out).expect("utf8");
    child.stderr.take().expect("piped").read_to_string(&mut err).expect("stderr");
    let (code, took) = reap_cpu_time(child, t, Duration::MAX).expect("no limit");
    assert_eq!(code, 0, "native run failed:\n{err}");
    (out, took)
}

#[test]
fn the_interp_bodies_agree_with_native_on_small_objects() {
    let src = r#"import json

fn lcg(s: Int) -> Int = (s * 1103515245 + 12345) % 2147483648

fn keyname(r: Int) -> String = match r % 6 {
  0 => "a",
  1 => "b",
  2 => "c",
  3 => "dd",
  4 => "",
  _ => "e",
}

fn gen_pairs(s: Int, n: Int, tag: Int, acc: List[(String, Value)]) -> (Int, List[(String, Value)]) =
  if n <= 0 then (s, acc)
  else {
    let s1 = lcg(s)
    let s2 = lcg(s1)
    gen_pairs(s2, n - 1, tag, acc + [(keyname(s1 / 7), value.int(tag * 100 + s2 % 100))])
  }

fn gen_keys(s: Int, n: Int, acc: List[String]) -> (Int, List[String]) =
  if n <= 0 then (s, acc)
  else {
    let s1 = lcg(s)
    gen_keys(s1, n - 1, acc + [keyname(s1 / 11)])
  }

fn case(seed: Int) -> String = {
  let s0 = lcg(seed + 1)
  let (s1, pa) = gen_pairs(s0, s0 % 7, 1, [])
  let (s2, pb) = gen_pairs(s1, s1 % 7, 2, [])
  let (s3, ks) = gen_keys(s2, s2 % 5, [])
  let a = value.object(pa)
  let b = value.object(pb)
  let scalar = if s3 % 3 == 0 then value.int(7) else a
  "${json.stringify(value.merge(a, b))} ${json.stringify(value.merge(b, a))} ${json.stringify(value.merge(a, a))} ${json.stringify(value.merge(scalar, b))} | ${json.stringify(value.pick(a, ks))} ${json.stringify(value.omit(a, ks))} ${json.stringify(value.pick(scalar, ks))} ${json.stringify(value.omit(scalar, ks))}"
}

fn main() -> Unit = {
  for i in 0..<200 {
    println(case(i))
  }
}
"#;
    let dir = tempfile::tempdir().expect("scratch");
    let (native_out, _) = native(dir.path(), src);
    assert_eq!(native_out.lines().count(), 200);
    let ir = almide::wasm_leg::lower_to_ir("spec/wasm_cross/probe.almd", src).expect("front failed");
    let out = almide_interp::Interpreter::new(&ir).run_main();
    assert!(
        matches!(out.status, almide_interp::RunStatus::Ok),
        "the interp did not run the probe to the end (a vote it must cast): {:?}",
        out.status
    );
    assert_eq!(out.stdout, native_out, "the interp's merge / pick / omit differ from native");
}
