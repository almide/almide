use std::process::Command;

const SCALARS: &[(&str, &str)] = &[
    ("Int", "1"),
    ("Int8", "1"),
    ("Int16", "1"),
    ("Int32", "1"),
    ("Int64", "1"),
    ("UInt8", "1"),
    ("UInt16", "1"),
    ("UInt32", "1"),
    ("UInt64", "1"),
    ("Float", "1.0"),
    ("Float32", "1.0"),
    ("Float64", "1.0"),
    ("String", "\"a\""),
];

const OTHERS: &[&str] = &["Bytes", "Matrix", "Map[String, Int]", "Set[Int]", "(Int) -> Int", "T", "List[Int]", "Option[Int]"];

const SHAPES: &[(&str, &str, &str)] = &[
    ("(X, Bool)", "(_, true) => 1", "(_, false) => 2"),
    ("(Bool, X)", "(true, _) => 1", "(false, _) => 2"),
    ("Option[(X, Bool)]", "none => 0, some((_, true)) => 1", "some((_, false)) => 2"),
    ("Result[(X, Bool), String]", "err(_) => 0, ok((_, true)) => 1", "ok((_, false)) => 2"),
    ("List[(X, Bool)]", "[] => 0, [(_, true), ..] => 1", "[(_, false), ..] => 2"),
    ("Pair[X]", "Two(_, true) => 1, One => 0", "Two(_, false) => 2"),
];

fn check(ty: &str, arms: &str) -> String {
    let source = format!("type Pair[A] = | Two(A, Bool) | One\nfn f[T](x: {ty}, t: T) -> Int = match x {{ {arms} }}\nfn main() -> Unit = ()\n");
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("m.almd");
    std::fs::write(&file, source).expect("write");
    let out = Command::new(env!("CARGO_BIN_EXE_almide")).arg("check").arg(&file).output().expect("run almide");
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

fn types() -> Vec<&'static str> {
    SCALARS.iter().map(|(t, _)| *t).chain(OTHERS.iter().copied()).collect()
}

#[test]
fn a_column_of_any_type_does_not_hide_a_missing_arm_beside_it() {
    let mut wrong = Vec::new();
    for ty in types() {
        for (shape, some_arms, last_arm) in SHAPES {
            let subject = shape.replace('X', ty);
            let missing = check(&subject, some_arms);
            if !missing.contains("error[E010]") {
                wrong.push(format!("{subject} {{ {some_arms} }} is not refused:\n{missing}"));
            }
            let whole = check(&subject, &format!("{some_arms}, {last_arm}"));
            if whole.contains("error[") {
                wrong.push(format!("{subject} {{ {some_arms}, {last_arm} }} is refused:\n{whole}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn literals_alone_never_cover_a_number_or_a_string() {
    for (ty, literal) in SCALARS {
        for (subject, arm, rest) in [
            (ty.to_string(), literal.to_string(), "_"),
            (format!("Option[{ty}]"), format!("some({literal})"), "some(_)"),
            (format!("({ty}, Bool)"), format!("({literal}, _)"), "(_, _)"),
        ] {
            let none = if subject.starts_with("Option") { ", none => 0" } else { "" };
            let missing = check(&subject, &format!("{arm} => 1{none}"));
            assert!(missing.contains("error[E010]"), "{subject} {arm}:\n{missing}");
            let whole = check(&subject, &format!("{arm} => 1, {rest} => 2{none}"));
            assert!(!whole.contains("error["), "{subject} {arm}:\n{whole}");
        }
    }
}

#[test]
fn an_arm_after_a_catch_all_is_unreachable_for_every_type() {
    for ty in types() {
        let dead = check(ty, "_ => 1, y => 2");
        assert!(dead.contains("error[E014]"), "{ty}:\n{dead}");
        let alone = check(ty, "y => 1");
        assert!(!alone.contains("error["), "{ty}:\n{alone}");
    }
}
