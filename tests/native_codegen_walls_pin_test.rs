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

fn wasmtime_available() -> bool {
    Command::new("wasmtime").arg("--version").output().is_ok_and(|o| o.status.success())
}

fn run(tag: &str, source: &str, wasm: bool) -> (bool, String, String) {
    let dir = std::env::temp_dir().join(format!("almd_1829_{tag}_{}_{}", if wasm { "wasm" } else { "native" }, std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join(format!("{tag}.almd"));
    std::fs::write(&src, source).unwrap();
    let mut cmd = Command::new(almide_bin());
    cmd.args(["run", src.to_str().unwrap()]).current_dir(&dir);
    if wasm {
        cmd.args(["--target", "wasm"]);
    } else {
        cmd.env("ALMIDE_NO_RTLIB", "1");
    }
    let out = cmd.output().expect("failed to spawn almide");
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    std::fs::remove_dir_all(&dir).ok();
    (out.status.success(), stdout, stderr)
}

fn assert_native_builds(tag: &str, source: &str, expected_stdout: &str) {
    let (ok, stdout, stderr) = run(tag, source, false);
    for code in ["E0107", "E0277", "E0425", "E0428", "E0433", "E0505"] {
        assert!(!stderr.contains(code), "`{tag}` hit the native wall again ({code}):\n{stderr}");
    }
    assert!(
        ok && stdout == expected_stdout,
        "`{tag}` must build and run on the inline native path:\nstdout={stdout}\nstderr={stderr}"
    );
}

#[test]
fn user_type_named_rc_cow_or_shared_mut_builds() {
    assert_native_builds(
        "RcCow",
        "import json\ntype RcCow = { n: Int }\neffect fn main() -> Unit = {\n  let x = RcCow { n: 7 }\n  let v = json.parse(\"{\\\"a\\\":1}\")!\n  println(\"${x.n} ${json.stringify(v)}\")\n}\n",
        "7 {\"a\":1}\n",
    );
    assert_native_builds(
        "SharedMut",
        "import json\ntype SharedMut = { n: Int }\neffect fn main() -> Unit = {\n  let x = SharedMut { n: 7 }\n  let v = json.parse(\"{\\\"a\\\":1}\")!\n  println(\"${x.n} ${json.stringify(v)}\")\n}\n",
        "7 {\"a\":1}\n",
    );
}

#[test]
fn top_let_named_after_a_runtime_const_builds() {
    assert_native_builds(
        "key_slots",
        "import json\nlet key_slots = 1\neffect fn main() -> Unit = {\n  let v = json.parse(\"{\\\"a\\\":1}\")!\n  println(\"${key_slots} ${json.stringify(v)}\")\n}\n",
        "1 {\"a\":1}\n",
    );
    assert_native_builds(
        "t_rng_state",
        "import random\nlet t = 3\nvar rng_state = 1\neffect fn main() -> Unit = {\n  rng_state = rng_state + t\n  println(\"${math.sin(0.0)} ${t} ${rng_state} ${random.int(1, 1)}\")\n}\n",
        "0 3 4 1\n",
    );
}

#[test]
fn naming_ip_addr_without_a_net_call_splices_its_module() {
    assert_native_builds(
        "ip_eq",
        "import net\neffect fn main() -> Unit = {\n  let e: IpAddr = V4(127, 0, 0, 1)\n  println(\"${e == V6([0, 0, 0, 0, 0, 0, 0, 1])}\")\n}\n",
        "false\n",
    );
    assert_native_builds(
        "ip_match",
        "import net\neffect fn main() -> Unit = {\n  let e: IpAddr = V6([0, 0, 0, 0, 0, 0, 0, 1])\n  let s = match e { V4(_, _, _, _) => \"v4\", V6(_) => \"v6\" }\n  println(s)\n  let f: IpAddr = V4(10, 0, 0, 1)\n  let t = match f { V4(a, _, _, _) => \"v4 ${a}\", V6(_) => \"v6\" }\n  println(t)\n}\n",
        "v6\nv4 10\n",
    );
}

#[test]
fn owned_variant_interpolation_has_a_repr_route() {
    assert_native_builds(
        "ip_repr",
        "import net\neffect fn main() -> Unit = {\n  let e = V4(10, 0, 0, 1)\n  println(\"${e}\")\n}\n",
        "V4(10, 0, 0, 1)\n",
    );
    assert_native_builds(
        "ip_repr_beside_a_call",
        "import net\neffect fn main() -> Unit = {\n  let e: IpAddr = V4(10, 0, 0, 1)\n  println(\"${e} ${net.ip_to_string(e)}\")\n}\n",
        "V4(10, 0, 0, 1) 10.0.0.1\n",
    );
    assert_native_builds(
        "ip_repr_module_qualified",
        "import net\neffect fn main() -> Unit = {\n  let e = net.V4(10, 0, 0, 1)\n  println(\"${e}\")\n}\n",
        "V4(10, 0, 0, 1)\n",
    );
}

const INTERP_MOVE_SOURCE: &str = "type Meta = { size: Int, name: String, is_dir: Bool }\nfn kind(m: Meta) -> String = match m { Meta { is_dir, .. } => if is_dir then \"dir\" else \"file\" }\neffect fn main() -> Unit = {\n  let m = Meta { size: 3, name: \"a.txt\", is_dir: false }\n  println(\"${m.size} ${m.name} ${kind(m)}\")\n  let d = Meta { size: 0, name: \"d\", is_dir: true }\n  println(\"${d} ${kind(d)}\")\n}\n";
const INTERP_MOVE_STDOUT: &str = "3 a.txt file\nMeta { size: 0, name: \"d\", is_dir: true } dir\n";

#[test]
fn moving_a_value_inside_a_borrowing_interpolation_clones() {
    assert_native_builds("interp_move", INTERP_MOVE_SOURCE, INTERP_MOVE_STDOUT);
    assert_native_builds(
        "interp_move_file_stat",
        "import fs\nfn kind(m: FileStat) -> String = match m { FileStat { is_dir, .. } => if is_dir then \"dir\" else \"file\" }\neffect fn main() -> Unit = {\n  let p = \"/tmp/almd_1829_interp_move_pin.txt\"\n  fs.write_text(p, \"abc\")!\n  let m = fs.stat(p)!\n  println(\"${m.size} ${m.is_file} ${kind(m)}\")\n}\n",
        "3 true file\n",
    );
}

#[test]
fn moving_a_value_inside_a_borrowing_interpolation_matches_wasm() {
    if !wasmtime_available() {
        eprintln!("skipping: wasmtime not on PATH");
        return;
    }
    let (ok, stdout, stderr) = run("interp_move", INTERP_MOVE_SOURCE, true);
    assert!(ok, "the wasm leg must accept the interpolation shape:\n{stderr}");
    assert_eq!(stdout, INTERP_MOVE_STDOUT, "wasm output drifted from the native pin");
}
