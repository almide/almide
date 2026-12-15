use std::process::Command;

fn check(body: &str) -> (bool, String) {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("index.almd");
    std::fs::write(&file, format!("fn at[A](xs: List[A], i: Int) -> A = xs[i]\n\nfn main() -> Unit = {{\n  {body}\n}}\n")).expect("write");
    let out = Command::new(env!("CARGO_BIN_EXE_almide")).arg("check").arg(&file).output().expect("run almide");
    (out.status.success(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
}

#[test]
fn an_index_its_value_does_not_take_is_refused() {
    for (code, body) in [
        ("E127", "let xs = [1]\n  println(\"${xs[\"a\"]}\")"),
        ("E127", "let xs = [1]\n  println(\"${xs[1.5]}\")"),
        ("E127", "var xs = [1]\n  xs[\"a\"] = 2"),
        ("E127", "var g = [[1]]\n  g[\"a\"][0] = 2"),
        ("E127", "var xs = [1, 2]\n  xs[0..<1] = [5]"),
        ("E127", "let b = bytes.from_list([1])\n  println(\"${b[\"x\"]}\")"),
        ("E001", "let m = [\"a\": 1]\n  println(\"${m[1]}\")"),
        ("E127", "let m = [\"a\": 1]\n  println(\"${m[0..<1]}\")"),
        ("E127", "let o = some([1])\n  println(\"${o[0]}\")"),
        ("E127", "let t = (1, 2)\n  println(\"${t[0]}\")"),
        ("E127", "let n = 5\n  println(\"${n[0]}\")"),
        ("E127", "var n = 5\n  n[0] = 1"),
        ("E127", "var s = \"abc\"\n  s[0] = \"z\""),
        ("E026", "let s = \"abc\"\n  println(s[0])"),
    ] {
        let (accepted, said) = check(body);
        assert!(!accepted && said.contains(&format!("error[{code}]")), "{body}\n{said}");
    }
}

#[test]
fn an_index_its_value_takes_is_accepted() {
    for body in [
        "let xs = [1]\n  println(\"${xs[0]} ${at(xs, 0)} ${xs[0 - 0]}\")",
        "let i: UInt8 = 0\n  let xs = [1]\n  println(\"${xs[i]}\")",
        "let m = [1.5: \"a\"]\n  println(\"${m[1.5]}\")",
        "let m = [(1, 2): \"a\"]\n  println(\"${m[(1, 2)]}\")",
        "let m: Map[Int, List[Int]] = [:]\n  println(\"${(m[3] ?? [7])[0]}\")",
        "let b = bytes.from_list([1, 2])\n  println(\"${b[0]} ${bytes.len(b[0..<1])}\")",
        "println(\"${\"abc\"[0..<2]}\")",
        "println(\"${[[1, 2], [3]] |> list.map((xs) => xs[0])}\")",
        "var g = [[1]]\n  for i in 0..<1 { g[i][i] = g[i][i] + 1 }\n  println(\"${g}\")",
    ] {
        let (accepted, said) = check(body);
        assert!(accepted, "{body}\n{said}");
    }
}
