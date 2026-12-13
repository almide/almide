use std::process::Command;

const PLACES: &[&str] = &[
    "{ let x: SLOT = @; \"${x}\" }",
    "{ var x: SLOT = filler; x = @; \"${x}\" }",
    "{ var xs: List[SLOT] = [filler]; list.push(xs, @); \"${xs}\" }",
    "{ var xs: List[SLOT] = [filler]; xs[0] = @; \"${xs}\" }",
    "{ var m: Map[String, SLOT] = [\"k\": filler]; m[\"k\"] = @; \"${m}\" }",
    "{ let xs: List[SLOT] = [filler, @]; \"${xs}\" }",
    "{ let x: Option[SLOT] = some(@); \"${x}\" }",
    "{ let x: Result[SLOT, String] = ok(@); \"${x}\" }",
    "{ let x: (SLOT, Int) = (@, 1); \"${x}\" }",
    "{ let x: { b: SLOT, n: Int } = { b: @, n: 1 }; \"${x.b}\" }",
    "{ let x = Held { v: @ }; \"${x.v}\" }",
    "{ let f: (Int) -> SLOT = (i) => @; \"${f(1)}\" }",
    "\"${[filler] + [@]}\"",
    "\"${list.contains([filler], @)}\"",
    "\"${some(filler) ?? @}\"",
    "\"${if filler == filler then @ else filler}\"",
    "take(@)",
    "@ |> take",
    "\"${give()}\"",
];

fn program(slot: &str, filler: &str, value: &str, declare: &str) -> String {
    let mut out = format!(
        "type Held = {{ v: {slot} }}\n\nfn take(x: {slot}) -> String = \"${{x}}\"\n\n"
    );
    let mut calls = String::new();
    for (i, place) in PLACES.iter().enumerate() {
        let body = place.replace('@', value).replace("SLOT", slot);
        if place.contains("give()") {
            let parameter = if declare.is_empty() { String::new() } else { format!("v: {declare}") };
            out.push_str(&format!("fn give({parameter}) -> {slot} = {value}\n"));
            let argument = if declare.is_empty() { "" } else { "v" };
            out.push_str(&row(i, &body.replace("give()", &format!("give({argument})")), slot, declare));
        } else {
            out.push_str(&row(i, &body, slot, declare));
        }
        let sample = if declare.contains("Float") { "1.5" } else { "5" };
        let argument = if declare.is_empty() { String::new() } else { format!(", {sample}") };
        calls.push_str(&format!("  println(row{i}({filler}{argument}))\n"));
    }
    format!("{out}\nfn main() -> Unit = {{\n{calls}}}\n")
}

fn row(i: usize, body: &str, slot: &str, declare: &str) -> String {
    let value = if declare.is_empty() { String::new() } else { format!(", v: {declare}") };
    format!("fn row{i}(filler: {slot}{value}) -> String = {body}\n")
}

fn almide(args: &[&str], source: &str) -> (bool, String, String) {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("main.almd");
    std::fs::write(&file, source).expect("write");
    let out = Command::new(env!("CARGO_BIN_EXE_almide")).args(args).arg(&file).output().expect("run almide");
    (out.status.success(), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
}

#[test]
fn a_value_keeps_its_width_in_every_place() {
    for (slot, declare, filler) in [
        ("Int8", "Int", "1"),
        ("UInt64", "Int", "1"),
        ("Int", "Int8", "1"),
        ("Int16", "Int8", "1"),
        ("Float32", "Float", "1.5"),
        ("Float", "Float32", "1.5"),
    ] {
        let source = program(slot, filler, "v", declare);
        let (ok, out, err) = almide(&["check"], &source);
        let errors = format!("{out}{err}").matches("error[").count();
        assert!(!ok && errors >= PLACES.len(), "{declare} into {slot}: {errors} of {} places refused:\n{out}{err}", PLACES.len());
    }
}

#[test]
fn a_literal_takes_the_width_of_its_place_on_both_targets() {
    for (slot, literal, filler) in [("Int8", "-7", "1"), ("UInt64", "7", "1"), ("Int", "7", "1"), ("Float32", "2.5", "1.5"), ("Float", "2.5", "1.5")] {
        let source = program(slot, filler, literal, "");
        let (native_ok, native, native_err) = almide(&["run"], &source);
        let (wasm_ok, wasm, wasm_err) = almide(&["run", "--target", "wasm"], &source);
        assert!(native_ok && wasm_ok, "{slot}:\n{source}\n{native_err}\n{wasm_err}");
        assert_eq!(native, wasm, "{slot}");
        assert_eq!(native.matches(literal).count(), PLACES.len() - 2, "{slot}:\n{native}");
    }
}

#[test]
fn a_literal_keeps_its_freedom_only_until_it_meets_a_value() {
    for source in [
        "fn small(x: Int8) -> Int8 = x\nfn f(n: Int) -> Int8 = small(1 * n)\nfn main() -> Unit = println(\"${f(300)}\")\n",
        "fn small(x: Int8) -> Int8 = x\nfn f(n: Int) -> Int8 = small(1 + n)\nfn main() -> Unit = println(\"${f(300)}\")\n",
        "fn small(x: Int8) -> Int8 = x\nfn main() -> Unit = {\n  let n = 300\n  println(\"${small(n)}\")\n}\n",
        "fn small(x: Int8) -> Int8 = x\nfn main() -> Unit = {\n  for i in 0..<300 { println(\"${small(i)}\") }\n}\n",
        "fn f(n: Int) -> List[Int8] = [1, n]\nfn main() -> Unit = println(\"${f(300)}\")\n",
        "fn f(x: Int8) -> Float = x * 1.5\nfn main() -> Unit = println(\"${f(1)}\")\n",
    ] {
        let (ok, out, err) = almide(&["check"], source);
        assert!(!ok, "want it refused:\n{source}\n{out}{err}");
    }
    let (ok, out, err) = almide(&["check"], "fn small(x: Int8) -> Int8 = x\nfn main() -> Unit = println(\"${small(300)}\")\n");
    assert!(!ok && format!("{out}{err}").contains("error[E024]"), "a literal out of range is E024:\n{out}{err}");
}

#[test]
fn a_type_already_found_is_not_replaced_by_another() {
    for body in [
        "let g = (a, b) => [a, b]\n  println(\"${g(1, \"a\")}\")",
        "let g = (a, b) => if a == b then a else b\n  println(\"${g(true, \"a\")}\")",
        "let g = (a, b) => [a, b]\n  println(\"${g(\"a\", true)}\")",
    ] {
        let (ok, out, err) = almide(&["check"], &format!("fn main() -> Unit = {{\n  {body}\n}}\n"));
        assert!(!ok && format!("{out}{err}").contains("error[E"), "want it refused:\n{body}\n{out}{err}");
    }
    let (ok, out, err) = almide(&["run"], "fn main() -> Unit = {\n  let g = (a, b) => [a, b]\n  println(\"${g(1, 2)}\")\n}\n");
    assert!(ok && out == "[1, 2]\n", "{out}{err}");
}
