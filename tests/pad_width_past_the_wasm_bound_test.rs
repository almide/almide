use std::path::Path;
use std::process::Command;

fn almide_bin() -> String {
    if let Ok(bin) = std::env::var("ALMIDE_BIN") {
        return bin;
    }
    let cargo_bin = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/release/almide");
    if cargo_bin.exists() {
        return cargo_bin.to_str().unwrap().to_string();
    }
    "almide".to_string()
}

fn run_on_wasm(name: &str, src: &str) -> Option<(i32, String, String)> {
    if Command::new(almide_bin()).arg("--version").output().is_err() {
        eprintln!("skip: almide binary unavailable");
        return None;
    }
    let dir = std::env::temp_dir().join(format!("almide-issue2385-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    let f = dir.join("m.almd");
    std::fs::write(&f, src).expect("write");
    let out = Command::new(almide_bin())
        .args(["run", "m.almd", "--target", "wasm"])
        .current_dir(&dir)
        .output()
        .expect("spawn almide run --target wasm");
    Some((
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).trim().to_string(),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
    ))
}

fn program(width: &str, f: &str) -> String {
    format!(
        "fn main() -> Unit = {{\n  let r: String = string.{f}(\"ab\", {width}, \"x\")\n  \
         println(\"len=${{string.len(r)}}\")\n}}\n"
    )
}

#[test]
fn string_pad_width_past_the_i32_bound_aborts() {
    for f in ["pad_start", "pad_end"] {
        let Some((code, out, err)) = run_on_wasm(&format!("wrap-{f}"), &program("4294967301", f))
        else {
            return;
        };
        assert_ne!(
            out, "len=5",
            "{f} answered with the width taken mod 2^32 — the narrowing is unguarded again"
        );
        assert_eq!(code, 1, "{f} did not take C-197's abort: stdout={out:?} stderr={err:?}");
        assert!(
            err.contains("Error: out of memory"),
            "{f} aborted, but not on C-197's defined line: {err:?}"
        );
    }
}

#[test]
fn a_width_that_wraps_below_the_char_count_aborts_too() {
    let Some((code, out, err)) = run_on_wasm("wrap-zero", &program("4294967296", "pad_start"))
    else {
        return;
    };
    assert_ne!(out, "len=0", "the width wrapped to zero and the result lost its input");
    assert_eq!(code, 1, "no abort: stdout={out:?} stderr={err:?}");
    assert!(err.contains("Error: out of memory"), "not the defined line: {err:?}");
}

#[test]
fn widths_the_leg_can_serve_are_unchanged() {
    let Some((code, out, err)) = run_on_wasm("in-range", &program("5", "pad_start")) else {
        return;
    };
    assert_eq!((code, out.as_str()), (0, "len=5"), "stderr={err:?}");

    let Some((code, out, err)) = run_on_wasm("narrower", &program("1", "pad_start")) else {
        return;
    };
    assert_eq!((code, out.as_str()), (0, "len=2"), "stderr={err:?}");
}
