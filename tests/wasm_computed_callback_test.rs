use std::path::PathBuf;
use std::process::Command;

fn almide() -> String {
    std::env::var("ALMIDE_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_almide").to_string())
}

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("almide-computed-callback-{}-{tag}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn prints(tag: &str, source: &str, expected: &str) {
    let dir = scratch(tag);
    let src = dir.join("prog.almd");
    std::fs::write(&src, source).unwrap();
    for target in [None, Some("wasm")] {
        let mut cmd = Command::new(almide());
        cmd.arg("run").arg(&src);
        if let Some(t) = target {
            cmd.args(["--target", t]);
        }
        let out = cmd.output().expect("almide");
        let (stdout, stderr) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert_eq!(stdout, expected, "{tag} on {target:?}:\n{stderr}");
        assert!(out.status.success(), "{tag} on {target:?}:\n{stderr}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

const CHOSEN: &str = r#"fn mk(k: Int) -> (Int) -> Int = (x: Int) => x + k

fn sel(n: Int, s: String) -> (Int) -> String = match n { 0 => (x: Int) => s, _ => (x: Int) => "${x}${s}" }

fn by_match(n: Int) -> List[Int] = list.filter([1, 2, 3], match n { 0 => (x: Int) => x > 1, _ => (x: Int) => x < 3 })

fn by_if(n: Int) -> List[Int] = list.filter([1, 2, 3], if n > 1 then (x: Int) => x > 1 else (x: Int) => x < 3)

effect fn main() -> Unit = {
  println("${list.filter([1, 2], match 1 { _ => ((x: Int) => x > 1) })}")
  println("${by_match(0)} ${by_match(1)} ${by_if(2)} ${by_if(0)}")
  let r = list.map({ println("a"); [1, 2] }, { println("b"); mk(10) })
  println("${r}")
  let k = 5
  let t = list.fold([1, 2, 3], { println("c"); 0 }, match k { 5 => (acc: Int, x: Int) => acc + x * k, _ => (acc: Int, x: Int) => acc })
  println("${t}")
  println("${list.map([1, 2], sel(1, "z"))} ${list.map([1, 2], sel(0, "w"))}")
}
"#;

#[test]
fn a_list_callback_chosen_by_a_match_an_if_or_a_call_runs_on_both_targets() {
    prints(
        "chosen",
        CHOSEN,
        "[2]\n[2, 3] [1, 2] [2, 3] [1, 2]\na\nb\n[11, 12]\nc\n30\n[\"1z\", \"2z\"] [\"w\", \"w\"]\n",
    );
}
