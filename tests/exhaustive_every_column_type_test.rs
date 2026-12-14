use std::process::Command;

const TYPES: &[&str] = &[
    "(Int) -> Int",
    "Map[String, Int]",
    "Set[Int]",
    "Bytes",
    "Matrix",
    "Int8",
    "Int16",
    "Int32",
    "Int64",
    "UInt8",
    "UInt16",
    "UInt32",
    "UInt64",
    "Float32",
    "Float64",
    "T",
    "Int",
    "String",
];

fn check(source: &str) -> (bool, String) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("main.almd");
    std::fs::write(&file, source).unwrap();
    let bin = std::env::var("ALMIDE_BIN").unwrap_or_else(|_| format!("{}/target/release/almide", env!("CARGO_MANIFEST_DIR")));
    let out = Command::new(bin).arg("check").arg(&file).output().unwrap();
    (out.status.success(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
}

fn program(ty: &str, shape: &str, arms: &str) -> String {
    let generic = if ty == "T" { "[T]" } else { "" };
    let (param, subject, wrap) = match shape {
        "tuple" => (format!("v: {ty}, b: Bool"), "(v, b)", ("(", ")")),
        "option" => (format!("o: Option[({ty}, Bool)]"), "o", ("some((", "))")),
        "variant" => (format!("w: W{generic}"), "w", ("C(", ")")),
        _ => unreachable!(),
    };
    let decl = if shape == "variant" { format!("type W{generic} = | C({ty}, Bool)\n\n") } else { String::new() };
    let arms: Vec<String> = arms
        .split(';')
        .enumerate()
        .map(|(i, a)| match a {
            "_" => format!("_ => {i}"),
            pair => format!("{}{pair}{} => {i}", wrap.0, wrap.1),
        })
        .collect();
    let none = if shape == "option" && !arms.iter().any(|a| a.starts_with("_ ")) { ", none => 9" } else { "" };
    format!("{decl}fn f{generic}({param}) -> Int = match {subject} {{ {}{none} }}\n\nfn main() -> Unit = println(\"x\")\n", arms.join(", "))
}

#[test]
fn a_missing_arm_is_reported_whatever_the_column_type() {
    let mut wrong = Vec::new();
    for ty in TYPES {
        for shape in ["tuple", "option", "variant"] {
            let missing = program(ty, shape, "_, true");
            let (ok, out) = check(&missing);
            if ok || !out.contains("E010") {
                wrong.push(format!("{ty} in {shape}: a missing arm passed\n{missing}{out}"));
            }
            let after = program(ty, shape, "_, _;_, true");
            let (ok, out) = check(&after);
            if ok || !out.contains("E014") {
                wrong.push(format!("{ty} in {shape}: an arm after a catch-all passed\n{after}{out}"));
            }
            let whole = program(ty, shape, "_, true;_, false");
            let (ok, out) = check(&whole);
            if !ok {
                wrong.push(format!("{ty} in {shape}: a complete match was refused\n{whole}{out}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n---\n"));
}

#[test]
fn literals_alone_never_cover_a_sized_number() {
    for (ty, lits) in [("Int8", "1, 2"), ("UInt16", "1, 2"), ("Float32", "1.0, 2.0"), ("Int64", "1, 2")] {
        let arms: Vec<String> = lits.split(", ").enumerate().map(|(i, l)| format!("{l} => {i}")).collect();
        let (ok, out) = check(&format!("fn f(n: {ty}) -> Int = match n {{ {} }}\n\nfn main() -> Unit = println(\"x\")\n", arms.join(", ")));
        assert!(!ok && out.contains("E010"), "{ty}: {out}");
        let (ok, out) = check(&format!("fn f(n: {ty}) -> Int = match n {{ {}, _ => 9 }}\n\nfn main() -> Unit = println(\"x\")\n", arms.join(", ")));
        assert!(ok, "{ty} with a catch-all: {out}");
    }
}
