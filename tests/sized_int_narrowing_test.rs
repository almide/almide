use std::process::Command;

fn almide() -> &'static str {
    env!("CARGO_BIN_EXE_almide")
}

fn check(dir: &std::path::Path, source: &str) -> String {
    let file = dir.join("narrow.almd");
    std::fs::write(&file, source).expect("write fixture");
    let out = Command::new(almide())
        .arg("check")
        .arg(&file)
        .output()
        .expect("run almide check");
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

const REJECTED: &[&str] = &[
    "effect fn main() -> Unit = {\n  let u: UInt8 = 200\n  println(int.to_string(int32.from(u)))\n}",
    "effect fn main() -> Unit = {\n  let u: UInt16 = 9\n  println(int.to_string(int8.from_wrapping(u)))\n}",
    "effect fn main() -> Unit = {\n  let f: Float32 = 1.5\n  println(float.to_string(f))\n}",
    "effect fn main() -> Unit = {\n  let u: UInt8 = 200\n  let a: Int = int32.from(u)\n  println(int.to_string(a))\n}",
    "effect fn main() -> Unit = {\n  let f: Float32 = 1.5\n  var g: Float = f\n  g = 2.0\n  println(float.to_string(g))\n}",
];

const ACCEPTED: &[&str] = &[
    "effect fn main() -> Unit = {\n  let u: UInt8 = 200\n  println(int.to_string(int64.from(u)))\n}",
    "fn f(x: Int32) -> Int32 = x\n\neffect fn main() -> Unit = {\n  println(int32.to_string(f(5)))\n}",
    "effect fn main() -> Unit = {\n  let u: UInt8 = 7\n  let w: Int64 = int64.from(u)\n  println(int.to_string(w))\n}",
    "effect fn main() -> Unit = {\n  let u: UInt8 = 3\n  if u == 3 then println(\"a\") else println(\"b\")\n  assert_eq(u, 3)\n}",
    "effect fn main() -> Unit = {\n  let a: Int32 = 42\n  let b: UInt64 = 100\n  let f: Float32 = 1.5\n  println(int32.to_string(a))\n}",
];

#[test]
fn narrow_sized_value_into_int_slot_is_rejected() {
    let dir = tempfile::tempdir().expect("tempdir");
    for src in REJECTED {
        let out = check(dir.path(), src);
        assert!(
            out.contains("error["),
            "must be rejected by check (it cannot build):\n{src}\ngot:\n{out}"
        );
        assert!(
            out.contains("int.from(x)") || out.contains("float.from(x)"),
            "the hint must name the explicit widening idiom:\n{src}\ngot:\n{out}"
        );
    }
}

#[test]
fn literal_coercion_and_explicit_widening_still_check() {
    let dir = tempfile::tempdir().expect("tempdir");
    for src in ACCEPTED {
        let out = check(dir.path(), src);
        assert!(
            !out.contains("error["),
            "must stay accepted:\n{src}\ngot:\n{out}"
        );
    }
}
