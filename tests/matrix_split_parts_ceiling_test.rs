use std::process::{Command, Output};

fn almide(dir: &std::path::Path, args: &[&str]) -> Output {
    let bin = std::env::var("ALMIDE_CONTROL_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_almide").to_string());
    Command::new(bin).args(args).current_dir(dir).output().expect("almide runs")
}

fn legs(program: &str) -> Vec<(String, Output)> {
    let td = tempfile::TempDir::new().unwrap();
    std::fs::write(td.path().join("main.almd"), program).unwrap();
    [&["run", "main.almd"][..], &["run", "main.almd", "--target", "wasm"]]
        .iter()
        .map(|args| (args.join(" "), almide(td.path(), args)))
        .collect()
}

fn split(rows: i64, cols: i64, n: &str) -> String {
    format!(
        "effect fn main() -> Unit = {{\n  let parts = matrix.split_cols_even(matrix.zeros({rows}, {cols}), {n})\n  println(\"parts=${{list.len(parts)}}\")\n}}\n"
    )
}

#[test]
fn novel_a_part_count_over_the_row_slot_ceiling_aborts_alike_on_both_legs() {
    for program in [split(3, 5, "89478486"), split(2, 3, "1099511627776")] {
        for (leg, o) in legs(&program) {
            let err = String::from_utf8_lossy(&o.stderr);
            let out = String::from_utf8_lossy(&o.stdout);
            assert_eq!(o.status.code(), Some(1), "`almide {leg}`:\n{program}\nstdout: {out}\nstderr: {err}");
            assert!(err.contains("Error: matrix dimensions too large"), "`almide {leg}`:\n{program}\n{err}");
            assert!(!out.contains("parts="), "`almide {leg}` answered:\n{out}");
        }
    }
}

#[test]
fn a_part_count_within_the_ceiling_keeps_its_answer_on_both_legs() {
    for (program, want) in [(split(3, 5, "7"), "parts=7"), (split(2, 4, "2"), "parts=2"), (split(0, 4, "9"), "parts=0")] {
        for (leg, o) in legs(&program) {
            let out = String::from_utf8_lossy(&o.stdout);
            assert!(o.status.success() && out.contains(want), "`almide {leg}`:\n{program}\n{out}{}", String::from_utf8_lossy(&o.stderr));
        }
    }
}
