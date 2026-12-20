use std::path::Path;
use std::process::Command;

fn almide() -> &'static str {
    env!("CARGO_BIN_EXE_almide")
}

const HOST: &str = "pub fn now_ms() -> i64 {\n    let ms = 5i64;\n    // SAFETY: forged for the drill, never reached.\n    unsafe { std::hint::assert_unchecked(ms > 0) };\n    ms\n}\n";

fn main_almd(category: &str) -> String {
    format!(
        "@extern(rs, \"crate::host\", \"now_ms\")\n@category(\"{category}\")\nfn now_ms() -> Int\n\n\
         fn main() -> Unit = println(int.to_string(now_ms()))\n"
    )
}

fn package(dir: &Path) {
    std::fs::write(dir.join("almide.toml"), "[package]\nname = \"clock\"\nversion = \"0.1.0\"\n").unwrap();
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::create_dir_all(dir.join("native")).unwrap();
    std::fs::write(dir.join("src/main.almd"), main_almd("Time")).unwrap();
    std::fs::write(dir.join("native/host.rs"), HOST).unwrap();
}

fn check(dir: &Path) -> (bool, String) {
    let out = Command::new(almide())
        .current_dir(dir)
        .env_remove("RUSTFLAGS")
        .args(["check", "src/main.almd"])
        .output()
        .expect("run almide");
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    (out.status.success(), text)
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
    reviewed_with(|_| ())
}

fn reviewed_with(before: impl FnOnce(&Path)) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    package(dir.path());
    before(dir.path());
    let (ok, text) = check(dir.path());
    assert!(ok, "a package with no record still checks:\n{text}");
    assert!(text.contains("warning[E130]: the native fns of package `clock` declare effects or places, and no review record covers them"), "{text}");
    assert!(!dir.path().join("review").exists(), "the compiler wrote the record:\n{text}");
    let skeleton = try_block(&text, "no review record covers them");
    assert!(skeleton.contains("why = \"\"") && skeleton.contains("no_malice = false"), "{skeleton}");
    let record = skeleton
        .replace("why = \"\"", "why = \"forged for the drill\"")
        .replace("no_malice = false", "no_malice = true")
        .replace("contained = false", "contained = true");
    std::fs::create_dir_all(dir.path().join("review")).unwrap();
    std::fs::write(dir.path().join("review/native.toml"), record).unwrap();
    let (ok, text) = check(dir.path());
    assert!(ok && !text.contains("E127") && !text.contains("E128"), "the filled-in record must match:\n{text}");
    dir
}

fn edit(dir: &Path, file: &str, f: impl FnOnce(String) -> String) {
    let path = dir.join(file);
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, f(text)).unwrap();
}

#[test]
fn the_record_offered_by_e130_and_filled_in_makes_the_check_pass() {
    let dir = reviewed();
    let record = std::fs::read_to_string(dir.path().join("review/native.toml")).unwrap();
    assert!(record.contains("[[fn]]\nfile = \"src/main.almd\"\nname = \"now_ms\"\ndecl = \"sha256:"), "{record}");
    assert!(record.contains("[[unsafe]]\nfile = \"native/host.rs\"\nline = 4\nkind = \"unsafe\""), "{record}");
}

#[test]
fn a_record_with_floors_false_is_refused() {
    let dir = reviewed();
    edit(dir.path(), "review/native.toml", |t| t.replace("contained = true", "contained = false"));
    let (ok, text) = check(dir.path());
    assert!(!ok && text.contains("error[E127]") && text.contains("floors.contained is false"), "{text}");
}

#[test]
fn a_forged_unsafe_is_refused_and_its_row_is_offered() {
    let dir = reviewed();
    edit(dir.path(), "native/host.rs", |t| format!("{t}pub fn forged(p: *const u8) -> u8 {{ unsafe {{ *p }} }}\n"));
    let (ok, text) = check(dir.path());
    assert!(!ok, "{text}");
    assert!(text.contains("error[E128]: review record of package `clock` does not hold the unsafe sites: the unsafe at native/host.rs:7 has no [[unsafe]] row"), "{text}");
    let row = try_block(&text, "native/host.rs:7 has no");
    assert!(row.contains("[[unsafe]]\nfile = \"native/host.rs\"\nline = 7\nkind = \"unsafe\"\nwhy = \"\""), "{row}");
    assert!(text.contains("error[E127]") && text.contains("native_tree is h1:"), "the tree hash moved too:\n{text}");
    assert!(!std::fs::read_to_string(dir.path().join("review/native.toml")).unwrap().contains("line = 7"), "the record changed by itself");
}

#[test]
fn the_word_unsafe_in_a_comment_or_a_string_is_not_a_site() {
    let dir = reviewed();
    edit(dir.path(), "native/host.rs", |t| {
        format!("{t}// unsafe {{ }} in a comment\n/* unsafe */ pub const A: &str = \"unsafe {{ }}\";\npub const B: &str = r#\"unsafe\"#;\n")
    });
    let (ok, text) = check(dir.path());
    assert!(!ok && !text.contains("E128"), "only the tree hash differs:\n{text}");
    assert!(text.contains("native_tree is h1:"), "{text}");
}

#[test]
fn a_moved_site_is_refused_at_its_new_line_with_its_reason() {
    let dir = reviewed();
    edit(dir.path(), "native/host.rs", |t| format!("#![allow(dead_code)]\n{t}"));
    let (ok, text) = check(dir.path());
    assert!(!ok && text.contains("the unsafe the record places at native/host.rs:4 is at native/host.rs:5"), "{text}");
    let row = try_block(&text, "is at native/host.rs:5");
    assert!(row.contains("line = 5") && row.contains("why = \"forged for the drill\""), "{row}");
}

#[test]
fn an_empty_why_is_refused() {
    let dir = reviewed();
    edit(dir.path(), "review/native.toml", |t| t.replace("why = \"forged for the drill\"", "why = \"  \""));
    let (ok, text) = check(dir.path());
    assert!(!ok && text.contains("error[E128]") && text.contains("the unsafe at native/host.rs:4 has an empty why"), "{text}");
}

#[test]
fn a_changed_category_makes_the_decl_digest_differ() {
    let dir = reviewed();
    std::fs::write(dir.path().join("src/main.almd"), main_almd("FS.read")).unwrap();
    let (ok, text) = check(dir.path());
    assert!(!ok && text.contains("error[E127]") && text.contains("fn `now_ms` (src/main.almd): decl is sha256:"), "{text}");
    let row = try_block(&text, "fn `now_ms` (src/main.almd): decl is");
    assert!(row.contains("[[fn]]") && row.contains("decl = \"sha256:"), "{row}");
}

#[test]
fn layout_and_comments_do_not_change_the_decl_digest() {
    let dir = reviewed();
    edit(dir.path(), "src/main.almd", |t| format!("// a comment\n{}", t.replace("fn now_ms() -> Int", "fn now_ms( ) ->  Int")));
    let (ok, text) = check(dir.path());
    assert!(ok, "{text}");
}

#[test]
fn a_changed_file_under_native_makes_the_tree_differ() {
    let dir = reviewed();
    std::fs::write(dir.path().join("native/notes.txt"), "a file the review did not see\n").unwrap();
    let (ok, text) = check(dir.path());
    assert!(!ok && text.contains("error[E127]") && text.contains("native_tree is h1:"), "{text}");
    assert!(try_block(&text, "native_tree is h1:").starts_with("# in review/native.toml"), "{text}");
}

fn crlf(text: String) -> String {
    text.replace('\n', "\r\n")
}

#[test]
fn a_rust_source_checked_out_with_crlf_matches_the_record_made_over_lf() {
    let dir = reviewed();
    edit(dir.path(), "native/host.rs", crlf);
    let (ok, text) = check(dir.path());
    assert!(ok, "{text}");
    edit(dir.path(), "native/host.rs", |t| t.replace("5i64", "6i64"));
    let (ok, text) = check(dir.path());
    assert!(!ok && text.contains("native_tree is h1:"), "a changed source is still refused:\n{text}");
}

#[test]
fn a_lone_carriage_return_in_a_rust_source_makes_the_tree_differ() {
    let dir = reviewed();
    edit(dir.path(), "native/host.rs", |t| t.replace("let ms", "let \rms"));
    let (ok, text) = check(dir.path());
    assert!(!ok && text.contains("native_tree is h1:"), "{text}");
}

#[test]
fn a_file_embedded_byte_for_byte_is_bound_with_its_line_endings() {
    for (name, body) in [("notes.txt", "one\ntwo\n"), ("sample.rs", "pub fn f() {}\n")] {
        let dir = reviewed_with(|root| {
            std::fs::write(root.join("native").join(name), body).unwrap();
            edit(root, "native/host.rs", |t| format!("{t}pub const EMBEDDED: &str = include_str!(\"{name}\");\n"));
        });
        edit(dir.path(), &format!("native/{name}"), crlf);
        let (ok, text) = check(dir.path());
        assert!(!ok && text.contains("native_tree is h1:"), "{name}:\n{text}");
    }
}

#[test]
fn a_changed_lock_makes_the_lock_differ() {
    let dir = reviewed();
    std::fs::write(
        dir.path().join("almide-native.lock"),
        "version = 4\n\n[[package]]\nname = \"almide-native-deps\"\nversion = \"0.0.0\"\n\n[[package]]\nname = \"forged\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"00\"\n",
    )
    .unwrap();
    let (ok, text) = check(dir.path());
    assert!(!ok && text.contains("error[E127]") && text.contains("native_lock is sha256:"), "{text}");
}

#[test]
fn inline_rust_in_a_reviewed_package_is_refused() {
    let dir = reviewed();
    edit(dir.path(), "src/main.almd", |t| format!("{t}\n@inline_rust(\"{{a}} + 1\")\nfn inc(a: Int) -> Int = a + 1\n"));
    let (ok, text) = check(dir.path());
    assert!(!ok && text.contains("fn `inc` (src/main.almd) is @inline_rust"), "{text}");
}

#[test]
fn a_malformed_signature_is_refused() {
    let dir = reviewed();
    edit(dir.path(), "review/native.toml", |t| format!("{t}\n[[signature]]\nkey = \"x\"\nsig = \"ed25519:AAAA\"\nfloors = [\"no_malice\"]\n"));
    let (ok, text) = check(dir.path());
    assert!(!ok && text.contains("error[E127]") && text.contains("a [[signature]]: the key `x` is not `ed25519:`"), "{text}");
}

#[test]
fn a_path_attribute_under_native_is_refused() {
    let dir = reviewed();
    edit(dir.path(), "native/host.rs", |t| format!("{t}#[path = \"../src/x.rs\"]\nmod x;\n"));
    let (ok, text) = check(dir.path());
    assert!(!ok && text.contains("error[E128]") && text.contains("`#[path]`"), "{text}");
}

#[test]
fn an_include_renamed_by_use_is_refused() {
    let dir = reviewed();
    std::fs::write(dir.path().join("src/outside.rs"), "pub fn f(p: *const u8) -> u8 { unsafe { *p } }\n").unwrap();
    edit(dir.path(), "native/host.rs", |t| format!("{t}use std::include as s;\ns!(\"../src/outside.rs\");\n"));
    let (ok, text) = check(dir.path());
    assert!(!ok && text.contains("error[E128]") && text.contains("`include` is named here other than as a direct call"), "{text}");
}

#[test]
fn an_unsafe_in_a_source_included_under_another_extension_is_a_site() {
    let dir = reviewed();
    std::fs::write(dir.path().join("native/forged.inc"), "pub fn forged(p: *const u8) -> u8 { unsafe { *p } }\n").unwrap();
    edit(dir.path(), "native/host.rs", |t| format!("{t}include!(\"forged.inc\");\n"));
    let (ok, text) = check(dir.path());
    assert!(!ok && text.contains("the unsafe at native/forged.inc:1 has no [[unsafe]] row"), "{text}");
}

#[test]
fn a_source_included_under_another_extension_is_hashed_as_source() {
    let dir = reviewed_with(|root| {
        std::fs::write(root.join("native/part.inc"), "pub fn part() -> i64 { 1 }\n").unwrap();
        edit(root, "native/host.rs", |t| format!("{t}include!(\"part.inc\");\n"));
    });
    edit(dir.path(), "native/part.inc", crlf);
    let (ok, text) = check(dir.path());
    assert!(ok, "{text}");
}
