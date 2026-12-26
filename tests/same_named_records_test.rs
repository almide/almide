use std::path::Path;
use std::process::Command;

const A: &str = "type Tag = { text: String }\nfn make(s: String) -> Tag = { text: s }\nfn show(t: Tag) -> String = \"a:\" + t.text\n";
const B: &str = "import self.a\ntype Tag = { text: String }\ntype Held = a.Tag\nfn make(s: String) -> Tag = { text: s }\nfn show(t: Tag) -> String = \"b:\" + t.text\nfn both(s: String) -> String = show(make(s)) + a.show(a.make(s))\nfn give(s: String) -> Held = a.make(s)\nfn turn(t: a.Tag) -> Tag = { text: t.text }\n";

fn almide(args: &[&str], b: &str, main: &str) -> (bool, String) {
    let dir = tempfile::tempdir().expect("tempdir");
    let write = |file: &str, text: &str| {
        let path = dir.path().join(file);
        std::fs::create_dir_all(Path::new(&path).parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write("almide.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO.stdout\"]\n");
    write("src/a.almd", A);
    write("src/b.almd", b);
    write("src/main.almd", main);
    let out = Command::new(env!("CARGO_BIN_EXE_almide")).current_dir(dir.path()).args(args).arg("src/main.almd").output().expect("run almide");
    (out.status.success(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
}

fn entry(expr: &str) -> String {
    format!(
        "import self.a\nimport self.b\ntype Tag = {{ text: String }}\nfn own(s: String) -> Tag = {{ text: s }}\nfn show(t: Tag) -> String = \"m:\" + t.text\n\
         effect fn main() -> Unit = println({expr})\n"
    )
}

#[test]
fn a_record_is_not_the_same_named_record_of_another_module() {
    for expr in [
        "b.show(a.make(\"x\"))",
        "a.show(b.make(\"x\"))",
        "show(a.make(\"x\"))",
        "a.show(own(\"x\"))",
        "list.map([a.make(\"x\")], b.show) |> list.join(\"\")",
        "if a.make(\"x\") == b.make(\"x\") then \"1\" else \"0\"",
        "int.to_string(list.len([a.make(\"x\"), own(\"x\")]))",
    ] {
        let (ok, text) = almide(&["check"], B, &entry(expr));
        assert!(!ok && text.contains("error[E"), "`{expr}`: want it refused, got:\n{text}");
    }
    let (ok, text) = almide(&["check"], &format!("{B}fn wrong(s: String) -> String = show(a.make(s))\n"), &entry("\"\""));
    assert!(!ok && text.contains("error[E"), "inside a module: want it refused, got:\n{text}");
}

#[test]
fn its_own_module_an_alias_and_an_unnamed_record_are_accepted_and_run() {
    for (expr, want) in [
        ("show(own(\"x\"))", "m:x"),
        ("b.both(\"x\")", "b:xa:x"),
        ("a.show(b.give(\"x\"))", "a:x"),
        ("b.show(b.turn(a.make(\"x\")))", "b:x"),
        ("a.show({ text: \"x\" })", "a:x"),
        ("list.map([a.make(\"x\")], a.show) |> list.join(\"\")", "a:x"),
    ] {
        for target in [&["run"][..], &["run", "--target", "wasm"][..]] {
            let (ok, text) = almide(target, B, &entry(expr));
            assert!(ok && text.lines().any(|l| l == want), "`{expr}` on {target:?}: want {want}, got:\n{text}");
        }
    }
}
