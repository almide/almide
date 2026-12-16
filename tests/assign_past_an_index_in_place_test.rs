use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

const LIMIT: Duration = Duration::from_secs(20);

fn build(dir: &std::path::Path, source: &str) -> std::path::PathBuf {
    let file = dir.join("place.almd");
    std::fs::write(&file, source).expect("write");
    let app = dir.join("app");
    let built = Command::new(env!("CARGO_BIN_EXE_almide")).arg("build").arg(&file).arg("-o").arg(&app).output().expect("build");
    assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));
    app
}

fn finish(mut command: Command, what: &str) -> Output {
    let mut child = command.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().expect("spawn");
    let start = Instant::now();
    while child.try_wait().expect("wait").is_none() {
        if start.elapsed() > LIMIT {
            let _ = child.kill();
            panic!("{what}: {LIMIT:?} passed, so each write copies the whole list");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    child.wait_with_output().expect("output")
}

fn run_both(source: &str) -> Vec<(&'static str, Output)> {
    let dir = tempfile::tempdir().expect("tempdir");
    let app = build(dir.path(), source);
    let mut wasm = Command::new(env!("CARGO_BIN_EXE_almide"));
    wasm.args(["run", "--target", "wasm"]).arg(dir.path().join("place.almd"));
    vec![("native", finish(Command::new(app), "native")), ("wasm", finish(wasm, "wasm"))]
}

fn check(source: &str, expected: &str) {
    for (target, out) in run_both(source) {
        assert!(out.status.success(), "{target}: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout), expected, "{target}");
    }
}

fn long_row(setup: &str, write: &str, read: &str) -> String {
    format!(
        "type R = {{ xs: List[Int], n: Int }}\n\ntype Deep = {{ r: R, name: String }}\n\ntype Buf = {{ b: Bytes, n: Int }}\n\n\
         effect fn main() -> Unit = {{\n  let row = list.repeat(0, 1000000)\n  {setup}\n  for k in 0..<200000 {{\n    {write}\n  }}\n  println(\"${{{read}}}\")\n}}\n"
    )
}

#[test]
fn a_write_through_an_index_does_not_copy_the_row() {
    check(&long_row("var g = [row, [0]]", "g[0][k] = k", "g[0][199999]"), "199999\n");
}

#[test]
fn a_write_through_a_field_does_not_copy_the_list() {
    check(&long_row("var r = R { xs: row, n: 1 }", "r.xs[k] = k", "r.xs[199999]"), "199999\n");
}

#[test]
fn a_write_through_an_index_and_fields_does_not_copy_the_list() {
    check(
        &long_row("var ds = [Deep { r: R { xs: row, n: 1 }, name: \"d\" }]", "ds[0].r.xs[k] = k", "ds[0].r.xs[199999]"),
        "199999\n",
    );
}

#[test]
fn a_write_into_bytes_through_a_field_does_not_copy_them() {
    check(&long_row("var r = Buf { b: bytes.zeros(1000000), n: list.len(row) }", "r.b[k] = k % 7", "r.b[199999]"), "2\n");
}

const TAKEN_OUT_BY_HAND: &str = r#"type P = { n: Int, tags: List[String] }

type B = { ps: List[P], k: Int }

effect fn main() -> Unit = {
  var b = B { ps: [P { n: 1, tags: ["x", "y"] }], k: 1 }
  let joined = b.ps[0].tags[0] + "!"
  var ps = b.ps
  var rec = ps[0]
  var tags = rec.tags
  b.ps = []
  rec.tags = []
  ps[0] = rec
  tags[1] = joined
  rec.tags = tags
  ps[0] = rec
  b.ps = ps
  println("${b.ps[0].tags} ${b.ps[0].n}")
}
"#;

#[test]
fn a_record_read_out_of_a_moved_list_outlives_a_write_to_the_list() {
    check(TAKEN_OUT_BY_HAND, "[\"x\", \"x!\"] 1\n");
}

const READS_ITSELF: &str = r#"type P = { n: Int, tags: List[String] }

type Board = { rows: List[List[Int]], ps: List[P], m: Map[String, List[Int]] }

var world = [[1, 2], [3, 4]]

fn total(g: List[List[Int]]) -> Int = list.sum(list.map(g, (r) => list.sum(r)))

effect fn main() -> Unit = {
  var g = [[1, 2], [3, 4]]
  let kept = g
  let row = g[0]
  g[0][0] = g[0][1]
  g[0][g[0][0] - 1] = total(g)
  g[g[1][0] - 2][g[0][0] - 1] = list.len(g[1]) + g[1][1]
  println("${g} ${kept} ${row}")
  var names = [["a", "b"], ["c"]]
  names[0][1] = names[0][0] + names[1][0]
  names[1] = names[0]
  names[1][0] = "z"
  println("${names}")
  var b = Board { rows: g, ps: [P { n: 1, tags: ["x", "y"] }], m: ["k": [1]] }
  let before = b
  b.ps[0].tags[1] = b.ps[0].tags[0] + "!"
  b.ps[0].n = list.len(b.ps[0].tags)
  b.rows[1][0] = b.rows[1][1] + list.len(b.ps)
  var boards = [b, before]
  boards[0].m["new"] = boards[0].rows[0]
  println("${b.rows} ${b.ps[0].tags} ${b.ps[0].n} ${before.ps[0].tags} ${before.rows}")
  println("${boards[0].m} ${boards[1].m} ${b.m}")
  world[0][1] = world[1][1] + world[0][0]
  println("${world}")
}
"#;

#[test]
fn the_right_side_reads_the_list_as_it_was() {
    check(
        READS_ITSELF,
        "[[2, 11], [3, 6]] [[1, 2], [3, 4]] [1, 2]\n\
         [[\"a\", \"ac\"], [\"z\", \"ac\"]]\n\
         [[2, 11], [7, 6]] [\"x\", \"x!\"] 2 [\"x\", \"y\"] [[2, 11], [3, 6]]\n\
         [\"k\": [1], \"new\": [2, 11]] [\"k\": [1]] [\"k\": [1]]\n\
         [[1, 5], [3, 4]]\n",
    );
}

#[test]
fn a_push_through_an_index_does_not_copy_the_row() {
    check(&long_row("var g = [row, [0]]", "g[0].push(k)", "list.len(g[0])"), "1200000\n");
}

#[test]
fn a_push_through_an_index_and_fields_does_not_copy_the_list() {
    check(
        &long_row("var ds = [Deep { r: R { xs: row, n: 1 }, name: \"d\" }]", "list.push(ds[0].r.xs, k)", "list.len(ds[0].r.xs)"),
        "1200000\n",
    );
}
