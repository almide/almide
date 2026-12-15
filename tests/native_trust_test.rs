use ring::signature::{Ed25519KeyPair, KeyPair};
use std::path::Path;
use std::process::Command;

const HOST: &str = "pub fn now_ms() -> i64 {\n    let ms = 5i64;\n    // SAFETY: forged for the drill, never reached.\n    unsafe { std::hint::assert_unchecked(ms > 0) };\n    ms\n}\n";

const MAIN: &str = "@extern(rs, \"crate::host\", \"now_ms\")\n@category(\"Time\")\nfn now_ms() -> Int\n\nfn main() -> Unit = println(int.to_string(now_ms()))\n";

const PACKAGE: &str = "[package]\nname = \"clock\"\nversion = \"0.1.0\"\n";

const BOTH: &[&str] = &["no_malice", "contained"];

const NO_MALICE: &[&str] = &["no_malice"];

const CONTAINED: &[&str] = &["contained"];

fn check(dir: &Path, extra: &[&str]) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_almide"))
        .current_dir(dir)
        .env_remove("RUSTFLAGS")
        .args(["check", "src/main.almd"])
        .args(extra)
        .output()
        .expect("run almide");
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    (out.status.success(), text)
}

fn critical(dir: &Path, allow: &[&str]) -> (bool, String) {
    let mut args = vec!["--profile", "critical"];
    for a in allow {
        args.extend(["--allow", *a]);
    }
    check(dir, &args)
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

fn reviewed() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("almide.toml"), PACKAGE).unwrap();
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::create_dir_all(root.join("native")).unwrap();
    std::fs::write(root.join("src/main.almd"), MAIN).unwrap();
    std::fs::write(root.join("native/host.rs"), HOST).unwrap();
    let (ok, text) = check(root, &[]);
    assert!(ok, "{text}");
    let record = try_block(&text, "no review record covers them")
        .replace("why = \"\"", "why = \"forged for the drill\"")
        .replace("no_malice = false", "no_malice = true")
        .replace("contained = false", "contained = true");
    std::fs::create_dir_all(root.join("review")).unwrap();
    std::fs::write(root.join("review/native.toml"), record).unwrap();
    let (ok, text) = check(root, &[]);
    assert!(ok && !text.contains("E127") && !text.contains("E128"), "the filled-in record must match:\n{text}");
    dir
}

fn signer(seed: u8) -> Ed25519KeyPair {
    Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).expect("a seed makes a key")
}

fn key_of(pair: &Ed25519KeyPair) -> String {
    format!("ed25519:{}", almide::review_signature::base64(pair.public_key().as_ref()))
}

fn sign(dir: &Path, pair: &Ed25519KeyPair, floors: &[&str]) {
    let path = dir.join("review/native.toml");
    let record = std::fs::read_to_string(&path).unwrap();
    let floors: Vec<String> = floors.iter().map(|f| f.to_string()).collect();
    let message = almide::review_signature::message_of_text(&record, &floors).unwrap();
    let sig = almide::review_signature::base64(pair.sign(&message).as_ref());
    let listed: Vec<String> = floors.iter().map(|f| format!("{f:?}")).collect();
    let row = format!("\n[[signature]]\nkey = \"{}\"\nsig = \"ed25519:{sig}\"\nfloors = [{}]\n", key_of(pair), listed.join(", "));
    std::fs::write(&path, format!("{record}{row}")).unwrap();
}

fn trust(dir: &Path, signers: &[(&Ed25519KeyPair, &[&str])], extra: &str) {
    let mut text = format!("{PACKAGE}\n[trust]\n{extra}");
    for (pair, floors) in signers {
        let listed: Vec<String> = floors.iter().map(|f| format!("{f:?}")).collect();
        text.push_str(&format!("\n[[trust.signer]]\nkey = \"{}\"\nfloors = [{}]\n", key_of(pair), listed.join(", ")));
    }
    std::fs::write(dir.join("almide.toml"), text).unwrap();
}

#[test]
fn an_unsigned_record_is_not_trusted_under_critical_and_changes_nothing_elsewhere() {
    let dir = reviewed();
    let (ok, text) = critical(dir.path(), &["Time"]);
    assert!(!ok, "{text}");
    assert!(text.contains("error[E100]") && text.contains("the declaration on `now_ms` is not trusted under `--profile critical`: its review record carries no [[signature]]"), "{text}");
    let fix = try_block(&text, "is not trusted under");
    assert!(fix.contains("[[trust.signer]]") && fix.contains("sign-review-record.py"), "{fix}");
    let (ok, text) = check(dir.path(), &[]);
    assert!(ok, "{text}");
}

#[test]
fn a_record_signed_by_a_trusted_key_puts_the_declaration_in_effect_under_critical() {
    let dir = reviewed();
    let pair = signer(1);
    sign(dir.path(), &pair, BOTH);
    trust(dir.path(), &[(&pair, BOTH)], "");
    let (ok, text) = critical(dir.path(), &["Time"]);
    assert!(ok, "{text}");
    let (ok, text) = critical(dir.path(), &[]);
    assert!(!ok && text.contains("error[E076]") && text.contains("`now_ms` declares Time, which `--allow` does not grant"), "{text}");
    let (ok, text) = critical(dir.path(), &["Rand"]);
    assert!(!ok && text.contains("declares Time"), "{text}");
}

#[test]
fn a_key_the_policy_does_not_name_vouches_for_nothing() {
    let dir = reviewed();
    let pair = signer(2);
    sign(dir.path(), &pair, BOTH);
    let (ok, text) = critical(dir.path(), &["Time"]);
    assert!(!ok && text.contains("error[E100]") && text.contains(&format!("the record is signed by {}", key_of(&pair))), "{text}");
    let fix = try_block(&text, "is not trusted under");
    assert!(fix.contains(&format!("key = \"{}\"", key_of(&pair))), "{fix}");
    let (ok, text) = check(dir.path(), &[]);
    assert!(ok, "{text}");
}

#[test]
fn each_floor_needs_a_key_trusted_for_it() {
    let dir = reviewed();
    let (a, b) = (signer(3), signer(4));
    sign(dir.path(), &a, NO_MALICE);
    sign(dir.path(), &b, CONTAINED);
    trust(dir.path(), &[(&a, BOTH), (&b, NO_MALICE)], "");
    let (ok, text) = critical(dir.path(), &["Time"]);
    assert!(!ok && text.contains("no key your policy trusts vouches for contained"), "{text}");
    trust(dir.path(), &[(&a, NO_MALICE), (&b, CONTAINED)], "");
    let (ok, text) = critical(dir.path(), &["Time"]);
    assert!(ok, "{text}");
}

#[test]
fn a_record_changed_after_signing_is_refused_on_every_build() {
    let dir = reviewed();
    let pair = signer(5);
    sign(dir.path(), &pair, BOTH);
    let path = dir.path().join("review/native.toml");
    let record = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, record.replace("forged for the drill", "reviewed")).unwrap();
    let (ok, text) = check(dir.path(), &[]);
    assert!(!ok && text.contains("error[E127]") && text.contains("does not verify: the record changed after it was signed"), "{text}");
}

#[test]
fn layout_and_comments_of_the_record_do_not_change_what_is_signed() {
    let dir = reviewed();
    let pair = signer(6);
    sign(dir.path(), &pair, BOTH);
    trust(dir.path(), &[(&pair, BOTH)], "");
    let path = dir.path().join("review/native.toml");
    let record = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, format!("# reviewed in the drill\n{}", record.replace("unit = \"native\"", "unit   =   \"native\""))).unwrap();
    let (ok, text) = critical(dir.path(), &["Time"]);
    assert!(ok, "{text}");
}

#[test]
fn default_signers_false_and_a_bad_policy() {
    let dir = reviewed();
    let pair = signer(7);
    sign(dir.path(), &pair, BOTH);
    trust(dir.path(), &[(&pair, BOTH)], "default_signers = false\n");
    let (ok, text) = critical(dir.path(), &["Time"]);
    assert!(ok, "{text}");
    trust(dir.path(), &[], "sdk_debt = \"maybe\"\n");
    let (ok, text) = check(dir.path(), &[]);
    assert!(!ok && text.contains("[trust].sdk_debt is \"accept\" or \"refuse\""), "{text}");
}

#[test]
fn a_policy_that_refuses_sdk_debt_refuses_a_debt_module_under_critical_only() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(
        root.join("src/main.almd"),
        "import random\n\neffect fn main() -> Unit = {\n  let r = random.int(10, 20)\n  println(int.to_string(r))\n}\n",
    )
    .unwrap();
    std::fs::write(root.join("almide.toml"), PACKAGE).unwrap();
    let (ok, text) = critical(root, &["Rand"]);
    assert!(ok, "the default policy accepts debt:\n{text}");
    std::fs::write(root.join("almide.toml"), format!("{PACKAGE}\n[trust]\nsdk_debt = \"refuse\"\n")).unwrap();
    let (ok, text) = critical(root, &["Rand"]);
    assert!(!ok && text.contains("error[E100]") && text.contains("`random.int` runs standard SDK native code that is trusted on debt"), "{text}");
    let (ok, text) = check(root, &[]);
    assert!(ok, "{text}");
}
