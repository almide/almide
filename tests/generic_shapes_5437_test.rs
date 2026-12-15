use std::process::Command;

fn runs(source: &str, expected: &str) {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("main.almd");
    std::fs::write(&file, source).expect("write");
    for target in ["rust", "wasm"] {
        let out = Command::new(env!("CARGO_BIN_EXE_almide"))
            .args(["run", "--target", target])
            .arg(&file)
            .output()
            .expect("run almide");
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{target}:\n{source}\n{said}");
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim_end(), expected, "{target}:\n{source}\n{said}");
    }
}

#[test]
fn a_recursive_generic_variant_keyed_by_its_parameter() {
    runs(
        r#"type Node[A] = | Leaf | Branch(Map[A, A], Option[Node[A]])

fn show[A](v: Node[A], s: (A) -> String) -> String = match v {
  Leaf => "leaf",
  Branch(m, o) => int.to_string(map.len(m)) + (match o {
    some(t) => show(t, (x: A) => s(x)),
    none => "none",
  }),
}

effect fn main() -> Unit = {
  let t: Node[Int] = Branch([1: 1], some(Leaf))
  println(show(t, (x: Int) => int.to_string(x)))
  println("${t == Branch([1: 1], some(Leaf))}")
}
"#,
        "1leaf\ntrue",
    );
}

#[test]
fn a_list_pattern_on_a_field_typed_by_the_records_parameter() {
    runs(
        r#"type Holder[A] = { item: A, rest: List[A] }

fn two_or_more(h: Holder[List[Bool]]) -> Bool = match h {
  Holder { item: [_, _, ..], rest: _ } => true,
  _ => false,
}

effect fn main() -> Unit = {
  println("${two_or_more(Holder { item: [true], rest: [[true]] })}")
  println("${two_or_more(Holder { item: [true, false], rest: [] })}")
}
"#,
        "false\ntrue",
    );
}

#[test]
fn a_match_that_answers_a_map_of_the_parameters_lambdas() {
    runs(
        r#"fn labels[B](x: B) -> Int = {
  let m: Map[Int, (B) -> String] = (match 1 { _ => [1: ((y: B) => "b"), 2: ((y: B) => "")] })
  map.len(m)
}

effect fn main() -> Unit = println("${labels(1)} ${labels("a")}")
"#,
        "2 2",
    );
}

#[test]
fn a_recursive_type_that_holds_itself_as_its_argument() {
    runs(
        r#"type Chain[A] = | Table(Map[String, A]) | Value(A) | Link(Chain[A])

effect fn main() -> Unit = {
  let a: Chain[Chain[String]] = Table(["a": Value("x")])
  let b: Chain[Chain[Int]] = Link(Value(Value(3)))
  let n = match b {
    Link(Value(Value(v))) => v,
    _ => 0,
  }
  let size = match a {
    Table(m) => map.len(m),
    _ => 0,
  }
  println("${n} ${size}")
}
"#,
        "3 1",
    );
}

#[test]
fn a_nested_generic_variant_returned_directly() {
    runs(
        r#"type Slot[A, B] = | Held(Option[B]) | Given(A, B)

fn nested() -> Slot[Slot[Bool, Int], Slot[String, Bool]] = Held(none)

effect fn main() -> Unit = println("${match nested() { Held(_) => 1, Given(_, _) => 2 }}")
"#,
        "1",
    );
}
