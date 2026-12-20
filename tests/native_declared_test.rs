use std::path::Path;
use std::process::Command;

const HOST: &str = "pub fn read_len(p: &str) -> i64 {\n    std::fs::read_to_string(p).map(|s| s.len() as i64).unwrap_or(-1)\n}\n";

fn main_almd(call: &str) -> String {
    format!(
        "@extern(rs, \"crate::host\", \"read_len\")\n@category(\"FS.read\")\n@fs_path(p)\nfn read_len(p: String) -> Int\n\n\
         fn at(p: String) -> String = p\n\n\
         effect fn main() -> Unit = {{\n  {call}\n}}\n"
    )
}

const GRANTED: &str = "[permissions]\nallow = [\"FS.read\", \"IO.stdout\"]\nnative = [\".\"]\nfs = { read = [\"./data\"] }\n";

fn package(dir: &Path, permissions: &str, call: &str) {
    std::fs::write(dir.join("almide.toml"), format!("[package]\nname = \"reader\"\nversion = \"0.1.0\"\n\n{permissions}")).unwrap();
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::create_dir_all(dir.join("native")).unwrap();
    std::fs::create_dir_all(dir.join("data")).unwrap();
    std::fs::write(dir.join("data/a.txt"), "hello").unwrap();
    std::fs::write(dir.join("outside.txt"), "secret").unwrap();
    std::fs::write(dir.join("src/main.almd"), main_almd(call)).unwrap();
    std::fs::write(dir.join("native/host.rs"), HOST).unwrap();
}

fn almide(dir: &Path, args: &[&str]) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_almide"))
        .current_dir(dir)
        .env_remove("RUSTFLAGS")
        .env("ALMIDE_RUN_PROJECT_DIR", dir.join(".run"))
        .args(args)
        .output()
        .expect("run almide");
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    (out.status.success(), text)
}

fn check(dir: &Path, extra: &[&str]) -> (bool, String) {
    let mut args = vec!["check", "src/main.almd"];
    args.extend_from_slice(extra);
    almide(dir, &args)
}

fn try_block(text: &str, marker: &str) -> String {
    let from = text.find(marker).unwrap_or_else(|| panic!("`{marker}` not in:\n{text}"));
    let lines = text[from..].lines().skip_while(|l| l.trim() != "try:").skip(1);
    let mut out = String::new();
    for l in lines.take_while(|l| l.starts_with("      ")) {
        out.push_str(&l[6..]);
        out.push('\n');
    }
    assert!(!out.is_empty(), "no try: block after `{marker}`:\n{text}");
    out
}

fn review(dir: &Path) {
    let (_, text) = check(dir, &[]);
    let record = try_block(&text, "no review record covers them")
        .replace("why = \"\"", "why = \"reviewed for the test\"")
        .replace("no_malice = false", "no_malice = true")
        .replace("contained = false", "contained = true");
    std::fs::create_dir_all(dir.join("review")).unwrap();
    std::fs::write(dir.join("review/native.toml"), record).unwrap();
}

fn reviewed(permissions: &str, call: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    package(dir.path(), permissions, call);
    review(dir.path());
    dir
}

fn unreviewed(permissions: &str, call: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    package(dir.path(), permissions, call);
    dir
}

const READS_DATA: &str = "println(int.to_string(read_len(\"data/a.txt\")))";

#[test]
fn a_reviewed_fn_is_charged_what_it_declares() {
    let dir = reviewed(GRANTED, READS_DATA);
    let (ok, text) = check(dir.path(), &[]);
    assert!(ok, "{text}");
    assert!(!text.contains("E127") && !text.contains("E128") && !text.contains("E130"), "{text}");
    let (_, text) = check(dir.path(), &["--effects"]);
    assert!(text.contains("read_len  → {FS.read}"), "{text}");
    assert!(!text.contains("the native code of this package"), "{text}");
}

#[test]
fn a_reviewed_fn_is_refused_without_its_capability() {
    let dir = reviewed("[permissions]\nallow = [\"IO.stdout\"]\nnative = [\".\"]\n", READS_DATA);
    let (ok, text) = check(dir.path(), &[]);
    assert!(!ok && text.contains("FS.read is not in [permissions].allow"), "{text}");
    assert!(!text.contains("the native code of this package is not in"), "{text}");
}

#[test]
fn a_reviewed_package_still_needs_its_native_grant() {
    let dir = reviewed("[permissions]\nallow = [\"FS.read\", \"IO.stdout\"]\nfs = { read = [\"./data\"] }\n", READS_DATA);
    let (ok, text) = check(dir.path(), &[]);
    assert!(!ok && text.contains("the native code of this package is not in [permissions].native"), "{text}");
    assert!(!text.contains("FS.read is not in"), "{text}");
}

#[test]
fn an_unreviewed_declaration_keeps_the_native_charge_and_e130() {
    let dir = unreviewed(GRANTED, READS_DATA);
    let (_, text) = check(dir.path(), &[]);
    assert!(text.contains("warning[E130]: declaration on 'read_len' is not in effect yet"), "{text}");
    let (_, text) = check(dir.path(), &["--effects"]);
    assert!(text.contains("read_len  → {} + the native code of this package"), "{text}");
}

#[test]
fn a_tampered_record_is_e127() {
    let dir = reviewed(GRANTED, READS_DATA);
    let main = std::fs::read_to_string(dir.path().join("src/main.almd")).unwrap();
    std::fs::write(dir.path().join("src/main.almd"), main.replace("@category(\"FS.read\")", "@category(\"Time\")")).unwrap();
    let (ok, text) = check(dir.path(), &[]);
    assert!(!ok && text.contains("error[E127]"), "{text}");
}

#[test]
fn a_literal_place_outside_the_list_is_refused_at_check_time() {
    let dir = reviewed(GRANTED, "println(int.to_string(read_len(\"outside.txt\")))");
    let (ok, text) = check(dir.path(), &[]);
    assert!(!ok, "{text}");
    assert!(text.contains("read_len(\"outside.txt\")") && text.contains("is not in [permissions] fs.read"), "{text}");
    let dir = unreviewed(GRANTED, "println(int.to_string(read_len(\"outside.txt\")))");
    let (_, text) = check(dir.path(), &[]);
    assert!(!text.contains("is not in [permissions] fs.read"), "an unreviewed declaration places nothing:\n{text}");
}

#[test]
fn a_computed_place_outside_the_list_is_refused_at_run_time_on_native() {
    let call = "println(int.to_string(read_len(at(\"data/a.txt\"))))\n  println(int.to_string(read_len(at(\"outside.txt\"))))";
    let dir = reviewed(GRANTED, call);
    let (ok, text) = check(dir.path(), &[]);
    assert!(ok, "a computed place passes the check:\n{text}");
    let (ok, text) = almide(dir.path(), &["run", "src/main.almd"]);
    assert!(!ok, "{text}");
    assert!(text.lines().any(|l| l == "5"), "a place inside the list is admitted:\n{text}");
    assert!(!text.lines().any(|l| l == "6"), "the place outside the list was read:\n{text}");
    assert!(text.contains("[permissions] fs.read"), "{text}");
}

const GUEST_HOST: &str = "pub fn run_guest(n: i64) -> i64 {\n    n\n}\n";

fn a_wasm_entry_beside_a_reviewed_wasm_extern(extra: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    std::fs::write(
        d.join("almide.toml"),
        format!("[package]\nname = \"pages\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO.stdout\", \"Wasm\"{extra}]\nnative = [\".\"]\n"),
    )
    .unwrap();
    std::fs::create_dir_all(d.join("src")).unwrap();
    std::fs::create_dir_all(d.join("native")).unwrap();
    std::fs::write(d.join("native/host.rs"), GUEST_HOST).unwrap();
    std::fs::write(
        d.join("src/main.almd"),
        "@extern(rs, \"crate::host\", \"run_guest\")\n@category(\"Wasm\")\nfn run_guest(n: Int) -> Int\n\n\
         effect fn main() -> Unit = {\n  println(int.to_string(run_guest(7)))\n}\n",
    )
    .unwrap();
    std::fs::write(d.join("src/page.almd"), "effect fn main() -> Unit = println(\"a page\")\n").unwrap();
    review(d);
    dir
}

#[test]
fn a_kind_another_entry_reaches_through_a_reviewed_extern_is_not_unused() {
    let dir = a_wasm_entry_beside_a_reviewed_wasm_extern("");
    let (ok, text) = almide(dir.path(), &["entry-reach", "src/main.almd"]);
    assert!(ok && text.lines().any(|l| l == "program kind . Wasm"), "the other entry's reach names its declared kind:\n{text}");
    let (ok, text) = almide(dir.path(), &["build", "src/page.almd", "--target", "wasm", "-o", "page.wasm"]);
    assert!(ok, "the entry that does not reach Wasm builds:\n{text}");
    let (ok, text) = almide(dir.path(), &["build", "src/main.almd", "-o", "main"]);
    assert!(ok, "the entry that reaches Wasm builds:\n{text}");
}

#[test]
fn a_kind_no_entry_reaches_is_still_unused() {
    let dir = a_wasm_entry_beside_a_reviewed_wasm_extern(", \"Time\"");
    let (ok, text) = almide(dir.path(), &["build", "src/page.almd", "--target", "wasm", "-o", "page.wasm"]);
    assert!(!ok && text.contains("Time is in [permissions].allow and nothing the program reaches uses it"), "{text}");
    assert!(!text.contains("Wasm is in [permissions].allow"), "{text}");
}
