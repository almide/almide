use std::process::Command;

const DECLS: &str = "type Box = { n: Int }\n\
fn double(n: Int) -> Int = n * 2\n\
fn shout(n: Int) -> Int = {\n  println(\"n\")\n  n\n}\n\
effect fn ping(n: Int) -> Int = n\n\
fn bump(mut xs: List[Int]) -> Int = {\n  list.push(xs, 1)\n  list.len(xs)\n}\n\
fn grow(mut b: Box, k: Int) -> Int = {\n  b.n = b.n + k\n  b.n\n}\n\
fn half(n: Int) -> Option[Int] = if n % 2 == 0 then some(n / 2) else none\n";

const REFUSED: &[&str] = &[
    "map.set(m, \"a\", 1)",
    "set.insert(s, 1)",
    "list.sort(xs)",
    "string.to_upper(t)",
    "xs + [3]",
    "1 + 2",
    "xs",
    "double(2)",
    "shout(2)",
    "half(3)",
    "xs |> list.reverse",
    "xs |> list.map((x) => println(int.to_string(x)))",
    "if xs == [] then double(1) else double(2)",
    "match 1 { 0 => double(1), _ => double(2) }",
    "{ double(1) }",
    "b.n",
];

const ACCEPTED: &[&str] = &[
    "list.pop(xs)",
    "xs |> list.pop",
    "xs.pop()",
    "bump(xs)",
    "grow(b, 1)",
    "b.grow(1)",
    "ping(1)!",
    "g(1)!",
    "f(1)",
    "list.get(xs, 0)!",
    "int.parse(t)!",
    "println(\"x\")",
    "list.push(xs, 4)",
    "let _ = double(2)",
    "let _ = map.set(m, \"a\", 1)",
    "for x in xs { println(int.to_string(x)) }",
    "if xs == [] then println(\"a\") else println(\"b\")",
    "m = map.set(m, \"a\", 1)",
];

fn program(row: &str) -> String {
    format!(
        "{DECLS}effect fn main() -> Unit = {{\n  var xs = [3, 1, 2]\n  var m: Map[String, Int] = map.new()\n  var s: Set[Int] = set.new()\n  var b = Box {{ n: 1 }}\n  let t = \"a\"\n  let f = (n: Int) => n + 1\n  let g = ping\n  {row}\n  println(\"${{list.len(xs)}}${{map.len(m)}}${{set.len(s)}}${{b.n}}${{t}}${{f(0)}}\")\n}}\n"
    )
}

fn check(source: &str) -> (bool, String) {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("main.almd");
    std::fs::write(&file, source).expect("write");
    let out = Command::new(env!("CARGO_BIN_EXE_almide")).arg("check").arg(&file).output().expect("run almide");
    (out.status.success(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
}

#[test]
fn a_statement_that_throws_away_a_value_is_refused() {
    let wrong: Vec<String> = REFUSED
        .iter()
        .filter_map(|row| {
            let (ok, text) = check(&program(row));
            (ok || !text.contains("error[E042]: this statement discards a value")).then(|| format!("{row}\n{text}"))
        })
        .collect();
    assert!(wrong.is_empty(), "{} of {} not refused:\n{}", wrong.len(), REFUSED.len(), wrong.join("\n"));
}

#[test]
fn a_call_declared_for_its_effect_may_be_a_statement() {
    let wrong: Vec<String> = ACCEPTED
        .iter()
        .filter_map(|row| {
            let (ok, text) = check(&program(row));
            (!ok).then(|| format!("{row}\n{text}"))
        })
        .collect();
    assert!(wrong.is_empty(), "{} of {} refused:\n{}", wrong.len(), ACCEPTED.len(), wrong.join("\n"));
}

#[test]
fn a_discarded_result_keeps_its_own_message() {
    let (ok, text) = check(&program("ping(1)"));
    assert!(!ok && text.contains("this statement discards a Result") && !text.contains("discards a value"), "{text}");
}
