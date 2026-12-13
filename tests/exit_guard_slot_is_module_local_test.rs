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

fn tools_available() -> bool {
    Command::new(almide_bin()).arg("--version").output().is_ok()
}

fn scratch(name: &str, permissions: &str, files: &[(&str, &str)]) -> std::path::PathBuf {
    let root = std::env::temp_dir().join(format!("almide-issue2374-{}", name));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("src")).expect("mkdir");
    std::fs::write(
        root.join("almide.toml"),
        format!("[package]\nname = \"exitslot\"\nversion = \"0.1.0\"\n\n[permissions]\n{permissions}"),
    )
    .expect("write toml");
    for (file, body) in files {
        std::fs::write(root.join("src").join(file), body).expect("write module");
    }
    root
}

const RUNNER: &str = concat!(
    "import process\n",
    "type Node = { kind: Int }\n",
    "fn kind_of(n: Node) -> Int = n.kind\n",
    "effect fn run(code: Int) -> Unit = {\n",
    "  println(int.to_string(kind_of(Node { kind: code })))\n",
    "  process.exit(code)\n",
    "}\n",
);

fn build(dir: &Path, out: &str) -> (bool, String) {
    let output = Command::new(almide_bin())
        .args(["build", "src/main.almd", "-o", out])
        .current_dir(dir)
        .output()
        .expect("failed to spawn almide");
    let mut combined = String::from_utf8_lossy(&output.stdout).to_string();
    combined.push_str(&String::from_utf8_lossy(&output.stderr));
    (output.status.success(), combined)
}

#[test]
fn a_module_level_exit_does_not_borrow_the_programs_var_table() {
    if !tools_available() {
        eprintln!("skip: almide binary unavailable");
        return;
    }
    let dir = scratch(
        "module-exit",
        "allow = [\"IO.stdout\", \"Abort\"]\n",
        &[
            ("runner.almd", RUNNER),
            ("main.almd", "import self.runner\neffect fn main() -> Unit = runner.run(0)!\n"),
        ],
    );
    let out_bin = dir.join("exitslot_bin");
    let (ok, out) = build(&dir, out_bin.to_str().unwrap());
    assert!(ok, "a `process.exit(<parameter>)` in a module did not build:\n{out}");
    assert!(
        !out.contains("bound in two functions") && !out.contains("out of bounds"),
        "the guard slot still came from another table:\n{out}"
    );
}

#[test]
fn the_range_rule_still_holds_from_a_module() {
    if !tools_available() {
        eprintln!("skip: almide binary unavailable");
        return;
    }
    let dir = scratch(
        "module-exit-range",
        "allow = [\"IO.stdout\", \"Env.read\", \"Abort\"]\nenv = []\n",
        &[
            ("runner.almd", RUNNER),
            (
                "main.almd",
                concat!(
                    "import env\n",
                    "import self.runner\n",
                    "effect fn main() -> Unit =\n",
                    "  runner.run(int.parse(list.get(env.args(), 0) ?? \"0\") ?? 0)!\n",
                ),
            ),
        ],
    );
    let out_bin = dir.join("exitslot_range");
    let (ok, out) = build(&dir, out_bin.to_str().unwrap());
    assert!(ok, "build failed:\n{out}");

    for (arg, want_code, want_msg) in
        [("0", 0, false), ("3", 3, false), ("125", 125, false), ("126", 126, false), ("200", 200, false), ("256", 1, true), ("-1", 1, true)]
    {
        let run = Command::new(&out_bin).arg(arg).output().expect("failed to run");
        let code = run.status.code().unwrap_or(-1);
        let stderr = String::from_utf8_lossy(&run.stderr).to_string();
        assert_eq!(code, want_code, "exit({arg}) from a module gave {code}\nstderr: {stderr}");
        assert_eq!(
            stderr.contains("exit code must be in 0..=255"),
            want_msg,
            "exit({arg}) stderr was: {stderr}"
        );

        let wasm = Command::new(almide_bin())
            .args(["run", "src/main.almd", "--target", "wasm", "--", arg])
            .current_dir(&dir)
            .output()
            .expect("failed to run on the wasm leg");
        let wasm_code = wasm.status.code().unwrap_or(-1);
        let wasm_stderr = String::from_utf8_lossy(&wasm.stderr).to_string();
        assert_eq!(
            wasm_code, want_code,
            "exit({arg}) gave {code} natively and {wasm_code} on wasm\nwasm stderr: {wasm_stderr}"
        );
        assert_eq!(
            wasm_stderr.contains("exit code must be in 0..=255"),
            want_msg,
            "exit({arg}) wasm stderr was: {wasm_stderr}"
        );
    }
}

#[test]
fn an_in_range_literal_is_still_left_alone() {
    if !tools_available() {
        eprintln!("skip: almide binary unavailable");
        return;
    }
    let dir = scratch(
        "module-exit-literal",
        "allow = [\"IO.stdout\", \"Abort\"]\n",
        &[
            (
                "runner.almd",
                concat!(
                    "import process\n",
                    "type Node = { kind: Int }\n",
                    "fn kind_of(n: Node) -> Int = n.kind\n",
                    "effect fn run(code: Int) -> Unit = {\n",
                    "  println(int.to_string(kind_of(Node { kind: code })))\n",
                    "  process.exit(7)\n",
                    "}\n",
                ),
            ),
            ("main.almd", "import self.runner\neffect fn main() -> Unit = runner.run(0)!\n"),
        ],
    );
    let out_bin = dir.join("exitslot_lit");
    let (ok, out) = build(&dir, out_bin.to_str().unwrap());
    assert!(ok, "build failed:\n{out}");
    let run = Command::new(&out_bin).output().expect("failed to run");
    assert_eq!(run.status.code(), Some(7), "a literal exit from a module changed");
}
