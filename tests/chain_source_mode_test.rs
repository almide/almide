use std::process::Command;

const PROGRAM: &str = r#"fn mapped(ns: List[Int]) -> List[Int] = ns |> list.map((n) => n * 2)

fn total(ns: List[Int]) -> Int = ns |> list.fold(0, (acc, n) => acc + n)

fn twice(xs: List[Int]) -> Int = list.len(mapped(xs)) + list.len(mapped(xs))

fn shouted(ws: List[String]) -> List[String] = ws |> list.map((w) => w + "!")

fn echo(ws: List[String]) -> List[String] = ws |> list.map((w) => w)

fn lens(ws: List[String]) -> List[Int] = ws |> list.map((w) => string.len(w))

fn interp(ws: List[String]) -> List[String] = ws |> list.map((w) => "<${w}>")

fn size(s: String) -> Int = string.len(s)

fn via(ws: List[String]) -> List[Int] = ws |> list.map((w) => size(w))

fn long(ws: List[String]) -> List[String] = ws |> list.filter((w) => string.len(w) > 1)

fn kept(ws: List[String]) -> Int = ws |> list.filter((w) => string.len(w) > 1) |> list.len

fn has(ws: List[String], t: String) -> Bool = ws |> list.any((w) => w == t)

fn first_long(ws: List[String]) -> String = list.find(ws, (w) => string.len(w) > 1) ?? "-"

fn loop_len(ws: List[String]) -> Int = {
  var n = 0
  for w in ws { n = n + string.len(w) }
  n
}

fn joined(ws: List[String]) -> String = {
  var s = ""
  for w in ws { s = s + w }
  s
}

fn main() -> Unit = {
  let ws = ["ab", "c"]
  println(int.to_string(twice([1, 2, 3]) + total([1, 2, 3])))
  println(list.join(shouted(ws), ",") + list.join(echo(ws), ","))
  println(int.to_string(list.sum(lens(ws)) + list.sum(via(ws)) + kept(ws) + loop_len(ws)))
  println(list.join(interp(ws), "") + list.join(long(ws), "") + joined(ws))
  println(if has(ws, "c") and not has(ws, "d") then "true" else "false")
  println(first_long(ws) + first_long(["x"]))
}
"#;

fn almide_bin() -> String {
    std::env::var("ALMIDE_BIN").unwrap_or_else(|_| format!("{}/target/release/almide", env!("CARGO_MANIFEST_DIR")))
}

fn fn_sig_and_body<'a>(rust: &'a str, name: &str) -> &'a str {
    let start = rust.find(&format!("pub fn {name}(")).unwrap_or_else(|| panic!("no fn {name}"));
    rust[start..].split("\n}").next().unwrap()
}

#[test]
fn a_chain_source_is_borrowed_unless_a_step_needs_the_element_owned() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("prog.almd");
    std::fs::write(&file, PROGRAM).unwrap();
    let out = Command::new(almide_bin()).arg(&file).arg("--target").arg("rust").output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let rust = String::from_utf8_lossy(&out.stdout).into_owned();

    for (name, sig, iter) in [
        ("mapped", "pub fn mapped(ns: &[i64])", "(ns).iter().cloned()"),
        ("total", "pub fn total(ns: &[i64])", "(ns).iter().cloned()"),
    ] {
        let s = fn_sig_and_body(&rust, name);
        assert!(s.starts_with(sig) && s.contains(iter), "{name}:\n{s}");
    }
    let s = fn_sig_and_body(&rust, "twice");
    assert!(s.starts_with("pub fn twice(xs: &[i64])") && !s.contains("clone"), "{s}");

    for (name, sig) in [
        ("lens", "pub fn lens(ws: &[AlmideString])"),
        ("interp", "pub fn interp(ws: &[AlmideString])"),
        ("via", "pub fn via(ws: &[AlmideString])"),
    ] {
        let s = fn_sig_and_body(&rust, name);
        assert!(s.starts_with(sig) && s.contains("(ws).iter().map("), "{name}:\n{s}");
        assert!(!s.contains("clone"), "{name} must not clone an element it only reads:\n{s}");
    }
    let s = fn_sig_and_body(&rust, "kept");
    assert!(s.starts_with("pub fn kept(ws: &[AlmideString])") && s.contains("(ws).iter().filter(") && s.contains("= (*w);"), "{s}");
    assert!(!s.contains("clone"), "{s}");
    let s = fn_sig_and_body(&rust, "has");
    assert!(s.starts_with("pub fn has(ws: &[AlmideString], t: &str)") && s.contains("(ws).iter().any(") && s.contains("w.as_str()"), "{s}");
    let s = fn_sig_and_body(&rust, "first_long");
    assert!(s.starts_with("pub fn first_long(ws: &[AlmideString])") && s.contains("(ws).iter().find(") && s.contains("}).cloned()"), "{s}");
    assert_eq!(s.matches("clone").count(), 1, "find clones only the element it returns:\n{s}");

    for (name, sig) in [
        ("shouted", "pub fn shouted(ws: AlmideList<AlmideString>)"),
        ("echo", "pub fn echo(ws: AlmideList<AlmideString>)"),
        ("long", "pub fn long(ws: AlmideList<AlmideString>)"),
    ] {
        let s = fn_sig_and_body(&rust, name);
        assert!(s.starts_with(sig) && (s.contains("(ws).into_iter()") || s.contains("AlmideList::map_owned(ws, ")), "{name}:\n{s}");
    }

    let s = fn_sig_and_body(&rust, "loop_len");
    assert!(s.starts_with("pub fn loop_len(ws: &[AlmideString])") && s.contains("for w in ws.iter() {"), "{s}");
    let s = fn_sig_and_body(&rust, "joined");
    assert!(s.starts_with("pub fn joined(ws: AlmideList<AlmideString>)"), "{s}");

    for target in ["rust", "wasm"] {
        let run = Command::new(almide_bin()).args(["run", file.to_str().unwrap(), "--target", target]).output().unwrap();
        assert!(run.status.success(), "{target}: {}", String::from_utf8_lossy(&run.stderr));
        assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "12\nab!,c!ab,c\n10\n<ab><c>ababc\ntrue\nab-", "{target}");
    }
}
