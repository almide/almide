use std::process::Command;

fn almide() -> String {
    std::env::var("ALMIDE_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_almide").to_string())
}

struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

fn run(dir: &std::path::Path, extra: &[&str], dbg: bool) -> Run {
    let mut cmd = Command::new(almide());
    cmd.current_dir(dir).args(["run", "m.almd"]).args(extra);
    if dbg {
        cmd.env("ALMIDE_DBG_FAN", "1").env("ALMIDE_FAN_COST_OFF", "1");
    }
    let out = cmd.output().expect("spawn almide");
    Run {
        code: out.status.code(),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

fn same_on_every_leg(src: &str) -> String {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("m.almd"), src).expect("write");
    let native = run(dir.path(), &[], false);
    let wasm = run(dir.path(), &["--target", "wasm"], false);
    assert_eq!(wasm.stdout, native.stdout, "embedded stdout\nnative stderr: {}\nwasm stderr: {}", native.stderr, wasm.stderr);
    assert_eq!(wasm.code, native.code, "embedded exit code; wasm stderr: {}", wasm.stderr);
    assert_eq!(wasm.stderr, native.stderr, "embedded stderr");
    let artifact = dir.path().join("m.wasm");
    let built = Command::new(almide())
        .current_dir(dir.path())
        .args(["build", "m.almd", "--target", "wasm", "-o", artifact.to_str().unwrap()])
        .output()
        .expect("spawn almide");
    assert!(built.status.success(), "stock build: {}", String::from_utf8_lossy(&built.stderr));
    if Command::new("wasmtime").arg("--version").output().is_ok_and(|o| o.status.success()) {
        let stock = Command::new("wasmtime").arg(&artifact).output().expect("wasmtime");
        assert_eq!(String::from_utf8_lossy(&stock.stdout), native.stdout, "stock artifact stdout");
        assert_eq!(stock.status.code(), native.code, "stock artifact exit code");
    }
    run(dir.path(), &["--target", "wasm"], true).stderr
}

#[test]
fn a_tuple_chunk_map_is_served_on_separate_instances() {
    let src = r#"fn work(i: Int, k: Int) -> (Int, Float, Bool) = {
  var acc = 0
  for j in 0..<(1000 + i) {
    acc = acc + (j * k) % 7
  }
  (acc, float.from(acc) / 2.0, acc % 2 == 0)
}

effect fn main() -> Unit = {
  let k = 3
  let rs = fan {
    list.map(list.range(0, 12), (i) => work(i, k))
  }
  for r in rs {
    let (a, b, c) = r
    println("${a} ${b} ${c}")
  }
}
"#;
    let route = same_on_every_leg(src);
    assert!(route.contains("__fan_site_0: served on separate instances (12 elements"), "{route}");
}

#[test]
fn a_scalar_chunk_map_with_float_and_bool_captures_is_served() {
    let src = r#"effect fn main() -> Unit = {
  let scale = 1.5
  let flip = true
  let xs = list.range(0, 9)
  let ys = fan {
    list.map(xs, (x) => if flip then float.from(x) * scale else 0.0)
  }
  println(list.join(list.map(ys, (y) => float.to_string(y)), ","))
}
"#;
    let route = same_on_every_leg(src);
    assert!(route.contains("served on separate instances (9 elements"), "{route}");
}

#[test]
fn a_chunk_that_aborts_falls_back_and_aborts_like_native() {
    let src = r#"fn pick(i: Int) -> Int = {
  let xs = [10, 20, 30, 40, 50]
  xs[i]
}

effect fn main() -> Unit = {
  println("start")
  let rs = fan {
    list.map(list.range(0, 6), (i) => pick(i))
  }
  println(int.to_string(list.len(rs)))
}
"#;
    let route = same_on_every_leg(src);
    assert!(route.contains("not served (a chunk failed), sequential"), "{route}");
}

#[test]
fn an_effectful_chunk_is_not_offered() {
    let src = r#"effect fn main() -> Unit = {
  let rs = fan {
    list.map(list.range(0, 4), (i) => {
      println("elem ${i}")
      i * 2
    })
  }
  println(int.to_string(list.len(rs)))
}
"#;
    let route = same_on_every_leg(src);
    assert!(!route.contains("instance-parallel offer"), "{route}");
}

#[test]
fn a_chunk_reading_a_top_level_let_is_not_offered() {
    let src = r#"let BASE = 100

effect fn main() -> Unit = {
  let rs = fan {
    list.map(list.range(0, 4), (i) => i + BASE)
  }
  println(int.to_string(list.len(rs)))
}
"#;
    let route = same_on_every_leg(src);
    assert!(!route.contains("instance-parallel offer"), "{route}");
}

#[test]
fn a_chunk_map_in_a_sibling_module_is_served() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("almide.toml"), "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO.stdout\", \"Fan\"]\n").unwrap();
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    std::fs::write(
        dir.path().join("src/work.almd"),
        "fn sq(i: Int) -> Int = i * i\n\neffect fn squares(n: Int) -> List[Int] = fan {\n  list.map(list.range(0, n), (i) => sq(i))\n}\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("src/main.almd"),
        "import self.work\neffect fn main() -> Unit = {\n  let s = work.squares(6)!\n  println(list.join(list.map(s, (x) => int.to_string(x)), \",\"))\n}\n",
    )
    .unwrap();
    let go = |extra: &[&str], dbg: bool| {
        let mut cmd = Command::new(almide());
        cmd.current_dir(dir.path()).args(["run", "src/main.almd"]).args(extra);
        if dbg {
            cmd.env("ALMIDE_DBG_FAN", "1").env("ALMIDE_FAN_COST_OFF", "1");
        }
        cmd.output().expect("spawn almide")
    };
    let native = go(&[], false);
    let wasm = go(&["--target", "wasm"], true);
    assert_eq!(String::from_utf8_lossy(&native.stdout), "0,1,4,9,16,25\n");
    assert_eq!(wasm.stdout, native.stdout);
    let route = String::from_utf8_lossy(&wasm.stderr);
    assert!(route.contains("served on separate instances (6 elements"), "{route}");
}

const REUSE_SRC: &str = r#"fn sq(i: Int, k: Int) -> Int = {
  var acc = 0
  for j in 0..<(200 + i) {
    acc = acc + (j * k + i) % 11
  }
  acc
}

fn halve(i: Int) -> (Int, Float) = (i / 2, float.from(i) / 2.0)

fn pick(i: Int) -> Int = {
  let xs = [1, 2, 3]
  xs[i]
}

effect fn round(k: Int) -> Unit = {
  let a = fan {
    list.map(list.range(0, 9), (i) => sq(i, k))
  }
  let b = fan {
    list.map(list.range(0, 7), (i) => halve(i + k))
  }
  println(list.join(list.map(a, (x) => int.to_string(x)), ","))
  for p in b {
    let (q, r) = p
    println("${q} ${r}")
  }
}

effect fn main() -> Unit = {
  round(1)!
  round(2)!
  let picked = fan {
    list.map(list.range(0, 3), (i) => pick(i))
  }
  println(int.to_string(list.len(picked)))
  round(3)!
}
"#;

#[test]
fn pooled_workers_serve_every_site_and_every_call() {
    let route = same_on_every_leg(REUSE_SRC);
    assert_eq!(route.matches("served on separate instances").count(), 7, "{route}");
}

#[test]
fn the_worker_cap_changes_nothing_observable_on_either_leg() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("m.almd"), REUSE_SRC).expect("write");
    let base = run(dir.path(), &[], false).stdout;
    assert_eq!(base.lines().count(), 25, "the program ran: {base}");
    for n in ["1", "2", "3"] {
        for extra in [&[][..], &["--target", "wasm"][..]] {
            let out = Command::new(almide())
                .current_dir(dir.path())
                .args(["run", "m.almd"])
                .args(extra)
                .env("ALMIDE_FAN_THREADS", n)
                .output()
                .expect("spawn almide");
            assert_eq!(String::from_utf8_lossy(&out.stdout), base, "ALMIDE_FAN_THREADS={n} {extra:?}");
        }
    }
}

#[test]
fn a_failed_offer_after_a_served_one_falls_back_like_native() {
    let src = r#"fn sq(i: Int) -> Int = i * i

fn pick(i: Int) -> Int = {
  let xs = [10, 20, 30]
  xs[i]
}

effect fn main() -> Unit = {
  let a = fan {
    list.map(list.range(0, 8), (i) => sq(i))
  }
  println(int.to_string(list.len(a)))
  let b = fan {
    list.map(list.range(0, 5), (i) => pick(i))
  }
  println(int.to_string(list.len(b)))
}
"#;
    let route = same_on_every_leg(src);
    assert!(route.contains("served on separate instances (8 elements"), "{route}");
    assert!(route.contains("not served (a chunk failed), sequential"), "{route}");
}

fn route_by_cost_model(src: &str, args: &[&str], env: &[(&str, &str)]) -> String {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("m.almd"), src).expect("write");
    let go = |wasm: bool, off: bool, dbg: bool| {
        let mut cmd = Command::new(almide());
        cmd.current_dir(dir.path()).args(["run", "m.almd"]);
        if wasm {
            cmd.args(["--target", "wasm"]);
        }
        cmd.arg("--").args(args).envs(env.iter().copied());
        if off {
            cmd.env("ALMIDE_FAN_COST_OFF", "1");
        }
        if dbg {
            cmd.env("ALMIDE_DBG_FAN", "1");
        }
        cmd.output().expect("spawn almide")
    };
    let native = go(false, false, false);
    assert!(native.status.success(), "{}", String::from_utf8_lossy(&native.stderr));
    for (wasm, off) in [(false, true), (true, false), (true, true)] {
        let o = go(wasm, off, false);
        assert_eq!(o.stdout, native.stdout, "wasm={wasm} cost_off={off}");
        assert_eq!(o.status.code(), native.status.code(), "wasm={wasm} cost_off={off}");
    }
    String::from_utf8_lossy(&go(true, false, true).stderr).into_owned()
}

const COST_SRC: &str = r#"import env

fn work(i: Int, iters: Int) -> Int = {
  var acc = 0
  for j in 0..<iters {
    acc = (acc + j * (i + 1)) % 1000003
  }
  acc
}

effect fn main() -> Unit = {
  let iters = int.parse(list.get(env.args(), 0) ?? "10") ?? 10
  for k in 0..<3 {
    let rs = fan {
      list.map(list.range(0, 8), (i) => work(i + k, iters))
    }
    println(list.join(list.map(rs, (x) => int.to_string(x)), ","))
  }
}
"#;

const CHEAP_ESTIMATE_NS: &str = "2000";

#[test]
fn the_cost_model_keeps_a_cheap_chunk_map_sequential() {
    let route = route_by_cost_model(COST_SRC, &["10"], &[("ALMIDE_DBG_FAN_ESTIMATE_NS", CHEAP_ESTIMATE_NS)]);
    let planned: Vec<&str> = route.lines().filter(|l| l.contains("__fan_site_0: planned ")).collect();
    let lines: Vec<&str> = route.lines().filter(|l| l.contains("__fan_site_0: served")).collect();
    assert_eq!((planned.len(), lines.len()), (3, 3), "{route}");
    assert!(planned[0].contains("with no estimate"), "{route}");
    assert!(lines[0].contains("separate instances (8 elements"), "{route}");
    let from = format!("planned 1 workers from an estimate of {CHEAP_ESTIMATE_NS} ns per element");
    assert!(planned[1..].iter().all(|l| l.contains(&from)), "{route}");
    assert!(lines[1..].iter().all(|l| l.contains("the cost model kept it sequential (8 elements)")), "{route}");
}

#[test]
fn the_cost_model_runs_an_expensive_chunk_map_in_parallel() {
    if std::thread::available_parallelism().map_or(1, |p| p.get()) < 2 {
        return;
    }
    let route = route_by_cost_model(COST_SRC, &["3000000"], &[]);
    assert_eq!(route.matches("served on separate instances (8 elements").count(), 3, "{route}");
}

#[test]
fn a_chunk_reading_captured_scalar_lists_is_served() {
    let src = r#"fn row(v: List[Float], w: List[Int], n: Int, i: Int) -> Float = {
  var s = 0.0
  var j = 0
  while j < n { s = s + v[j] * float.from(i + j + w[j % list.len(w)]); j = j + 1 }
  s + float.from(list.len(w))
}

effect fn rows(v: List[Float], w: List[Int], empty: List[Int], n: Int) -> List[Float] =
  fan { list.map(list.range(0, n), (i) => row(v, w, n, i) + float.from(list.len(empty))) }

effect fn main() -> Unit = {
  let v = list.map(list.range(0, 40), (i) => float.from(i) * 0.25)
  let w = [3, 1, 4, 1, 5]
  var u = v
  var k = 0
  while k < 3 {
    u = rows(u, w, [], 40)!
    k = k + 1
  }
  println("${u}")
}
"#;
    let route = same_on_every_leg(src);
    assert_eq!(route.matches("served on separate instances (40 elements").count(), 3, "{route}");
}

#[test]
fn a_chunk_writing_its_captured_list_copies_it_first() {
    let src = r#"fn bump(v: List[Int], i: Int) -> Int = {
  var c = v
  c[0] = c[0] + i
  c[0] + v[0]
}

effect fn main() -> Unit = {
  let v = [10, 20, 30]
  let rs = fan { list.map(list.range(0, 16), (i) => bump(v, i)) }
  println("${rs} ${v}")
}
"#;
    let route = same_on_every_leg(src);
    assert!(route.contains("__fan_site_0: served on separate instances (16 elements"), "{route}");
}

#[test]
fn strings_and_nested_lists_cross_in_and_out() {
    let src = r#"fn shout(s: String, table: List[String], i: Int) -> List[String] = {
  let loud = string.to_upper(s)
  let entry = table[i % list.len(table)]
  [loud, entry, ""]
}

effect fn main() -> Unit = {
  let table = ["alpha", "", "ガンマ"]
  let words = list.map(list.range(0, 21), (i) => string.repeat("w${i}é", i % 4))
  let rs = fan { list.map(words, (s) => shout(s, table, string.len(s))) }
  let rows = list.map(list.range(0, 9), (i) => list.range(0, i))
  let sums = fan { list.map(rows, (r) => list.fold(r, 0, (a, b) => a + b)) }
  println("${rs}")
  println("${sums} ${words} ${table}")
}
"#;
    let route = same_on_every_leg(src);
    assert!(route.contains("__fan_site_0: served on separate instances (21 elements"), "{route}");
    assert!(route.contains("__fan_site_1: served on separate instances (9 elements"), "{route}");
}

#[test]
fn records_variants_options_and_results_cross_in_and_out() {
    let src = r#"type Tree =
  | Leaf
  | Node(Tree, Int, Tree)
  | Tagged { name: String, sub: Tree }

type Job = { id: Int, label: Option[String], tree: Tree, pair: (Bool, String) }

fn grow(n: Int) -> Tree = if n <= 0 then Leaf else Node(grow(n - 1), n, grow(n - 2))

fn total(t: Tree) -> Int = match t {
  Leaf => 0,
  Node(a, n, b) => total(a) + n + total(b),
  Tagged { name, sub } => string.len(name) + total(sub),
}

fn step(j: Job, base: Tree) -> Result[Job, String] =
  if j.id % 5 == 4 then err("job ${j.id}: ${j.label ?? "no label"}")
  else ok({ ...j, id: j.id + total(base), tree: Tagged { name: j.pair.1, sub: j.tree } })

fn show(r: Result[Job, String]) -> String = match r {
  ok(j) => "${j.id} ${j.label ?? "-"} ${total(j.tree)} ${j.pair.0} ${j.pair.1}",
  err(e) => "err ${e}",
}

effect fn main() -> Unit = {
  let base = grow(4)
  let jobs = list.map(list.range(0, 14), (i) => {
    let label = if i % 3 == 0 then none else some("j${i}")
    { id: i, label: label, tree: grow(i % 6), pair: (i % 2 == 0, "p${i}") }
  })
  let rs = fan { list.map(jobs, (j) => step(j, base)) }
  for r in rs { println(show(r)) }
  println("${total(base)} ${list.len(jobs)}")
}
"#;
    let route = same_on_every_leg(src);
    assert!(route.contains("__fan_site_0: served on separate instances (14 elements"), "{route}");
}

#[test]
fn a_shared_result_block_stays_whole_when_one_holder_changes_it() {
    let src = r#"fn twice(i: Int) -> List[List[Int]] = {
  let a = [i, i + 1]
  [a, a, a]
}

effect fn main() -> Unit = {
  let rs = fan { list.map(list.range(0, 8), (i) => twice(i)) }
  var first = rs[3]
  var inner = first[0]
  inner[0] = 99
  first[1] = inner
  println("${first} ${rs}")
}
"#;
    let route = same_on_every_leg(src);
    assert!(route.contains("served on separate instances (8 elements"), "{route}");
}

#[test]
fn a_heap_chunk_offered_many_times_keeps_the_same_answer() {
    let src = r#"effect fn main() -> Unit = {
  var words = list.map(list.range(0, 12), (i) => "w${i}")
  for k in 0..<200 {
    let now = words
    words = fan { list.map(now, (s) => string.slice("${k}${s}", 0, 12)) }
  }
  println("${words}")
}
"#;
    let route = same_on_every_leg(src);
    assert_eq!(route.matches("served on separate instances").count(), 200, "{route}");
}

const MAP_SRC: &str = r#"fn step(s: String, k: String) -> Result[String, String] =
  if string.len(s) == 3 then err("three ${s}") else ok(string.to_upper(s) + k)

fn count(s: String, k: Int) -> Result[Int, String] =
  if string.len(s) > k then err("long ${s}") else ok(string.len(s))

fn show(r: Result[List[String], String]) -> String = match r {
  ok(xs) => "ok ${xs}",
  err(e) => "err ${e}",
}

fn show_int(r: Result[List[Int], String]) -> String = match r {
  ok(xs) => "ok ${xs}",
  err(e) => "err ${e}",
}

effect fn main() -> Unit = {
  let k = "!"
  let fine = ["a", "bb", "dddd", "", "eeeee"]
  let bad = ["a", "bb", "ccc", "dddd", "fff"]
  println(show(fan.map(fine, (s) => step(s, k))))
  println(show(fan.map(bad, (s) => step(s, k))))
  println(show(fan.map(bad, (s) => ok(step(s, k)! + "?"))))
  println(show_int(fan.map(bad, (s) => count(s, 9))))
  println(show_int(fan.map(bad, (s) => count(s, 2))))
}
"#;

#[test]
fn fan_map_is_served_and_answers_its_first_err_in_list_order() {
    let route = same_on_every_leg(MAP_SRC);
    assert_eq!(route.matches("served on separate instances (5 elements").count(), 5, "{route}");
}

#[test]
fn a_fan_map_chunk_that_aborts_past_an_err_ends_like_native() {
    let src = r#"fn pick(i: Int) -> Result[Int, String] = {
  let xs = [1, 2, 3]
  if i == 1 then err("one") else ok(xs[i])
}

effect fn main() -> Unit = {
  println("start")
  let rs = fan.map(list.range(0, 6), (i) => pick(i))!
  println("${rs}")
}
"#;
    let route = same_on_every_leg(src);
    assert!(route.contains("not served (a chunk failed), sequential"), "{route}");
}

#[test]
fn maps_and_sets_cross_in_and_out() {
    let src = r#"fn index(i: Int, names: Map[Int, String], seen: Set[String]) -> Map[String, List[Int]] = {
  var out: Map[String, List[Int]] = [:]
  for j in 0..<(i * 7) {
    let key = names[j % 40] ?? "none"
    if set.contains(seen, key) then { out[key] = (out[key] ?? []) + [j] }
  }
  map.remove(out, "n3")
}

fn tags(m: Map[String, List[Int]]) -> (Set[String], Set[Int], Map[Int, Bool]) = {
  let keys = map.keys(m)
  let sizes = list.map(map.values(m), (v) => list.len(v))
  (set.from_list(keys), set.from_list(sizes), map.from_list(list.map(sizes, (n) => (n, n > 1))))
}

effect fn main() -> Unit = {
  var names: Map[Int, String] = [:]
  for i in 0..<40 { names[i] = "n${i}" }
  names = map.remove(names, 5)
  let table = names
  let seen = set.from_list(["n1", "n2", "n3", "n5", "n21", "n33"])
  let ms = fan { list.map(list.range(0, 12), (i) => index(i, table, seen)) }
  let ts = fan { list.map(ms, (m) => tags(m)) }
  println("${ms}")
  println("${ts}")
  var last = ms[11]
  last["extra"] = [1]
  println("${map.len(last)} ${map.len(ms[11])} ${last["n21"] ?? []}")
}
"#;
    let route = same_on_every_leg(src);
    assert!(route.contains("__fan_site_0: served on separate instances (12 elements"), "{route}");
    assert!(route.contains("__fan_site_1: served on separate instances (12 elements"), "{route}");
}

#[test]
fn independent_arms_are_served_on_separate_instances() {
    let src = r#"fn sum(xs: List[Int], k: Int) -> Int = list.fold(xs, 0, (a, x) => (a * k + x) % 1000003)

fn names(n: Int) -> List[String] = list.map(list.range(0, n), (i) => "n${i}")

fn half(n: Int) -> Result[Int, String] = if n % 2 == 0 then ok(n / 2) else err("odd ${n}")

effect fn halves(a: Int, b: Int, c: Int) -> (Int, Int, Int) = fan { half(a)!, half(b)!, half(c)! }

effect fn main() -> Unit = {
  let xs = list.range(0, 500)
  let (a, b, c) = fan { sum(xs, 7), names(4), float.from(sum(xs, 3)) / 2.0 }
  println("${a} ${b} ${c}")
  println("${halves(8, 10, 12)!}")
  match halves(8, 7, 5) {
    ok(t) => println("ok ${t}"),
    err(e) => println("err ${e}"),
  }
  let r = fan { left: sum(xs, 5), right: names(2) }
  println("${r.left} ${r.right}")
}
"#;
    let route = same_on_every_leg(src);
    assert_eq!(route.matches("served on separate instances (3 elements").count(), 3, "{route}");
    assert_eq!(route.matches("served on separate instances (2 elements").count(), 1, "{route}");
}

#[test]
fn an_arm_that_aborts_ends_like_native() {
    let src = r#"fn pick(xs: List[Int], i: Int) -> Int = xs[i]

effect fn main() -> Unit = {
  let xs = [1, 2, 3]
  println("start")
  let (a, b) = fan { pick(xs, 1), pick(xs, 7) }
  println("${a} ${b}")
}
"#;
    let route = same_on_every_leg(src);
    assert!(route.contains("not served (a chunk failed), sequential"), "{route}");
}

#[test]
fn an_offer_under_every_unwrap_is_certified_and_served() {
    let src = r#"fn step(i: Int) -> Result[Int, String] = if i > 90 then err("big ${i}") else ok(i * i)

effect fn tail(n: Int) -> List[Int] = fan.map(list.range(0, n), (i) => step(i))!

effect fn main() -> Unit = {
  println("${tail(4)!}")
  let bound = fan.map(list.range(0, 5), (i) => step(i))!
  let or_else = fan.map(list.range(88, 94), (i) => step(i)) ?? [7]
  let as_option = fan.map(list.range(0, 7), (i) => step(i))?
  println("${bound} ${or_else} ${as_option ?? []}")
  println("${tail(95)!}")
}
"#;
    let route = same_on_every_leg(src);
    for n in [4, 5, 6, 7, 95] {
        assert!(route.contains(&format!("served on separate instances ({n} elements")), "{n}: {route}");
    }
}
