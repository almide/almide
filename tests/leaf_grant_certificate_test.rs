use std::collections::BTreeSet;
use std::process::Command;

use almide_ir::effect::Effect;

#[test]
fn both_certificates_count_every_leaf_as_the_same_capability() {
    for leaf in Effect::ALL {
        let allow = vec![leaf.name().to_string()];
        let native: BTreeSet<u32> = almide_mir::certificate::manifest_caps(&allow).iter().map(|c| c.id()).collect();
        assert_eq!(native, almide_wasm::cert_project::manifest_bound(&allow), "{leaf}");
    }
}

#[test]
fn a_leaf_with_a_host_operation_is_a_capability_on_the_certificate() {
    let without: Vec<&str> = Effect::ALL
        .into_iter()
        .filter(|leaf| almide_mir::certificate::leaf_capability(*leaf).is_none())
        .map(Effect::name)
        .collect();
    assert_eq!(without, ["Fan", "Abort"]);
}

const WRITES_A_VARIABLE: &str = "import env\n\neffect fn main() -> Unit = {\n  env.set(\"ALMIDE_LEAF_PROBE\", \"1\")!\n}\n";
const WRITES_TO_STDERR: &str = "effect fn main() -> Unit = eprintln(\"to stderr\")\n";

#[test]
fn a_grant_of_exactly_one_leaf_runs_on_both_targets() {
    for (tag, permissions, program) in [
        ("env-write", "allow = [\"Env.write\"]\nenv = [\"ALMIDE_LEAF_PROBE\"]\n", WRITES_A_VARIABLE),
        ("io-stderr", "allow = [\"IO.stderr\"]\n", WRITES_TO_STDERR),
    ] {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(dir.path().join("src")).expect("mkdir");
        std::fs::write(dir.path().join("almide.toml"), format!("[package]\nname = \"leaf\"\nversion = \"0.1.0\"\n\n[permissions]\n{permissions}")).expect("manifest");
        std::fs::write(dir.path().join("src/main.almd"), program).expect("program");
        for target in [&[][..], &["--target", "wasm"][..]] {
            let out = Command::new(env!("CARGO_BIN_EXE_almide"))
                .args(["run", "src/main.almd"])
                .args(target)
                .current_dir(dir.path())
                .output()
                .expect("spawn almide");
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(out.status.success(), "{tag} {target:?}:\n{stderr}");
            assert!(!stderr.contains("certificate-rejected"), "{tag} {target:?}:\n{stderr}");
        }
    }
}
