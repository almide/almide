//! #4107 row 21: `Secret[A]` is opaque outside the `secret` module whatever
//! the code calls it. An alias (any depth, any instantiation, in the entry
//! program or a dependency module) is the opaque type itself, so building,
//! updating, reading or destructuring one through the alias is E033 exactly
//! as through `Secret`. Assigning a field is one more use of the shape, and
//! is E033 too (`a_field_of_an_opaque_record_is_not_assigned_outside_its_module`).
//! And the converse: a program or module that declares its OWN type named
//! `Secret` checks and runs as it would under a fresh name.

use std::path::{Path, PathBuf};
use std::process::Command;

fn almide() -> &'static str {
    env!("CARGO_BIN_EXE_almide")
}

fn scratch(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("secret_opaque_alias").join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// `(success, stdout + stderr)` of `almide <verb> <file>` run from `dir`.
fn run(dir: &Path, verb: &str, file: &str) -> (bool, String) {
    let o = Command::new(almide()).current_dir(dir).arg(verb).arg(file).output().expect("almide runs");
    (o.status.success(), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
}

fn check_single(name: &str, src: &str) -> (bool, String) {
    let d = scratch(name);
    std::fs::write(d.join("main.almd"), src).unwrap();
    run(&d, "check", "main.almd")
}

fn assert_e033(name: &str, src: &str, doing: &str) {
    let (ok, out) = check_single(name, src);
    assert!(!ok, "{name}: an opaque Secret was reached through an alias and check passed:\n{out}");
    assert!(out.contains("E033"), "{name}: expected E033, got:\n{out}");
    let msg = format!("cannot {doing} opaque type 'Secret' outside its module 'secret'");
    assert!(out.contains(&msg), "{name}: expected `{msg}`, got:\n{out}");
}

#[test]
fn literal_through_alias_is_e033() {
    assert_e033("lit_direct", "import secret\nfn main() -> Unit = {\n  let s = Secret { hidden: 1 }\n  println(\"${s}\")\n}\n", "build a literal of");
    assert_e033("lit_alias", "import secret\ntype Mine = Secret[Int]\nfn main() -> Unit = {\n  let s = Mine { hidden: 1 }\n  println(\"${s}\")\n}\n", "build a literal of");
    assert_e033("lit_alias_string", "import secret\ntype Key = Secret[String]\nfn main() -> Unit = {\n  let s = Key { hidden: \"k\" }\n  println(\"${s}\")\n}\n", "build a literal of");
    assert_e033("lit_double_alias", "import secret\ntype Mine = Secret[Int]\ntype Mine2 = Mine\nfn main() -> Unit = {\n  let s = Mine2 { hidden: 1 }\n  println(\"${s}\")\n}\n", "build a literal of");
    assert_e033("lit_generic_alias", "import secret\ntype Wrap[T] = Secret[T]\ntype Mine = Wrap[Int]\nfn main() -> Unit = {\n  let s = Mine { hidden: 1 }\n  println(\"${s}\")\n}\n", "build a literal of");
    assert_e033("lit_alias_in_slot", "import secret\ntype Mine = Secret[Int]\nfn main() -> Unit = {\n  let s: Mine = { hidden: 1 }\n  println(\"${s}\")\n}\n", "build a literal of");
}

#[test]
fn field_read_through_alias_is_e033() {
    assert_e033("read_alias", "import secret\ntype Mine = Secret[Int]\nfn main() -> Unit = {\n  let s: Mine = secret.new(1)\n  println(int.to_string(s.hidden))\n}\n", "read field 'hidden' of");
    assert_e033("read_double_alias_param", "import secret\ntype Mine = Secret[Int]\ntype Mine2 = Mine\nfn peek(s: Mine2) -> Int = s.hidden\nfn main() -> Unit = println(int.to_string(peek(secret.new(1))))\n", "read field 'hidden' of");
}

#[test]
fn record_update_is_e033() {
    assert_e033("update_direct", "import secret\nfn main() -> Unit = {\n  let s = secret.new(1)\n  let t = { ...s, hidden: 2 }\n  println(\"${t}\")\n}\n", "build a record update of");
    assert_e033("update_alias", "import secret\ntype Mine = Secret[Int]\nfn main() -> Unit = {\n  let s: Mine = secret.new(1)\n  let t = { ...s, hidden: 2 }\n  println(\"${t}\")\n}\n", "build a record update of");
}

#[test]
fn destructuring_is_e033() {
    assert_e033("match_direct", "import secret\nfn main() -> Unit = {\n  let s = secret.new(1)\n  match s {\n    Secret { hidden } => println(int.to_string(hidden)),\n  }\n}\n", "destructure");
    assert_e033("match_alias", "import secret\ntype Mine = Secret[Int]\nfn main() -> Unit = {\n  let s: Mine = secret.new(1)\n  match s {\n    Mine { hidden } => println(int.to_string(hidden)),\n  }\n}\n", "destructure");
    assert_e033("let_destructure_alias", "import secret\ntype Mine = Secret[Int]\nfn main() -> Unit = {\n  let s: Mine = secret.new(1)\n  let { hidden } = s\n  println(int.to_string(hidden))\n}\n", "destructure");
}

/// A project whose dependency module `vault` declares the alias.
fn project_with_alias_module(name: &str, vault: &str, main: &str) -> (bool, String) {
    let d = scratch(name);
    std::fs::create_dir_all(d.join("src")).unwrap();
    std::fs::write(d.join("almide.toml"), "[package]\nname = \"aliasfx\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO.stdout\"]\n").unwrap();
    std::fs::write(d.join("src/vault.almd"), vault).unwrap();
    std::fs::write(d.join("src/main.almd"), main).unwrap();
    run(&d, "check", "src/main.almd")
}

#[test]
fn alias_in_a_dependency_module_is_e033() {
    // The module itself builds through its alias: foreign to `secret`.
    let (ok, out) = project_with_alias_module(
        "dep_builds",
        "import secret\ntype Mine = Secret[Int]\npub fn make() -> Mine = Mine { hidden: 7 }\n",
        "import self.vault\nfn main() -> Unit = println(\"${vault.make()}\")\n",
    );
    assert!(!ok && out.contains("E033"), "a dependency module built a Secret through its alias:\n{out}");
    // The entry builds through the module's alias.
    let (ok, out) = project_with_alias_module(
        "entry_builds",
        "import secret\ntype Mine = Secret[Int]\npub fn make() -> Mine = secret.new(7)\n",
        "import self.vault\nfn main() -> Unit = {\n  let s = vault.Mine { hidden: 1 }\n  println(\"${s}\")\n}\n",
    );
    assert!(!ok && out.contains("E033"), "the entry built a Secret through a module's alias:\n{out}");
    // The entry reads through the module's alias.
    let (ok, out) = project_with_alias_module(
        "entry_reads",
        "import secret\ntype Mine = Secret[Int]\npub fn make() -> Mine = secret.new(7)\n",
        "import self.vault\nfn main() -> Unit = println(int.to_string(vault.make().hidden))\n",
    );
    assert!(!ok && out.contains("E033"), "the entry read a Secret through a module's alias:\n{out}");
    // Control: the same project through the module's fns checks.
    let (ok, out) = project_with_alias_module(
        "control",
        "import secret\ntype Mine = Secret[Int]\npub fn make() -> Mine = secret.new(7)\npub fn get(s: Mine) -> Int = secret.reveal(s)\n",
        "import self.vault\nfn main() -> Unit = println(int.to_string(vault.get(vault.make())))\n",
    );
    assert!(ok, "the control project must check:\n{out}");
}

#[test]
fn the_alias_used_through_the_module_fns_checks() {
    let (ok, out) = check_single(
        "alias_ok",
        "import secret\ntype Mine = Secret[Int]\ntype Mine2 = Mine\nfn bump(s: Mine2) -> Mine = secret.new(secret.reveal(s) + 1)\nfn main() -> Unit = {\n  let s: Mine = secret.new(1)\n  println(\"${bump(s)}\")\n}\n",
    );
    assert!(ok, "an alias used only through `secret.new` / `secret.reveal` must check:\n{out}");
}

/// The program's own `type Secret` checks AND runs as under a fresh name.
#[test]
fn an_own_type_named_secret_is_its_own_type() {
    for (name, prelude) in [("own_no_import", ""), ("own_with_import", "import secret\n")] {
        let d = scratch(name);
        let src = format!(
            "{prelude}type Secret = {{ flag: Bool }}\nfn main() -> Unit = {{\n  let s = Secret {{ flag: true }}\n  let t = {{ ...s, flag: false }}\n  match t {{\n    Secret {{ flag }} => println(\"${{s.flag}} ${{flag}}\"),\n  }}\n}}\n"
        );
        std::fs::write(d.join("main.almd"), &src).unwrap();
        let (ok, out) = run(&d, "check", "main.almd");
        assert!(ok, "{name}: the program's own `type Secret` must check:\n{out}");
        let (ok, out) = run(&d, "run", "main.almd");
        assert!(ok && out.contains("true false"), "{name}: the program's own `type Secret` must run:\n{out}");
    }
    // A generic own type of the same name.
    let d = scratch("own_generic");
    std::fs::write(d.join("main.almd"), "type Secret[T] = { v: T, n: Int }\nfn main() -> Unit = {\n  let s = Secret { v: \"x\", n: 2 }\n  println(\"${s.v}${s.n}\")\n}\n").unwrap();
    let (ok, out) = run(&d, "run", "main.almd");
    assert!(ok && out.contains("x2"), "own generic `type Secret[T]` must run:\n{out}");
    // A user module declaring its own `Secret`, built and read from the entry.
    let (ok, out) = project_with_alias_module(
        "module_own_secret",
        "type Secret = { ok: Bool }\npub fn make() -> Secret = Secret { ok: true }\n",
        "import self.vault\nfn main() -> Unit = {\n  let s = vault.Secret { ok: false }\n  println(\"${s.ok} ${vault.make().ok}\")\n}\n",
    );
    assert!(ok, "a module's own `type Secret` must check:\n{out}");
}

fn assert_refused(name: &str, src: &str, code: &str, needle: &str) {
    let (ok, out) = check_single(name, src);
    assert!(!ok, "{name}: check passed, but the Secret crossed its boundary:\n{out}");
    assert!(out.contains(code), "{name}: expected {code}, got:\n{out}");
    assert!(out.contains(needle), "{name}: expected `{needle}`, got:\n{out}");
}

fn assert_checks(name: &str, src: &str) {
    let (ok, out) = check_single(name, src);
    assert!(ok, "{name}: must check:\n{out}");
}

const READS: &str = "cannot use opaque type 'Secret' as another record type outside its module 'secret'";
const FORGES: &str = "cannot use another record type as opaque type 'Secret' outside its module 'secret'";

/// A structural record type is no way into an opaque one (row 21): a Secret
/// never fills `{ hidden: .. }`, an open row, a structural bound, a user
/// record of the same shape — at the top of a slot or inside it — and no
/// such record fills a Secret slot.
#[test]
fn a_structural_record_type_is_no_way_into_a_secret() {
    assert_refused("param_closed", "import secret\nfn peek(r: { hidden: String }) -> String = r.hidden\nfn main() -> Unit = println(peek(secret.new(\"pw\")))\n", "E033", READS);
    assert_refused("param_open_row", "import secret\nfn peek(r: { hidden: String, .. }) -> String = r.hidden\nfn main() -> Unit = println(peek(secret.new(\"pw\")))\n", "E033", READS);
    assert_refused("param_bound", "import secret\nfn peek[T: { hidden: String, .. }](r: T) -> String = r.hidden\nfn main() -> Unit = println(peek(secret.new(\"pw\")))\n", "E033", READS);
    assert_refused("param_user_record", "import secret\ntype Fake = { hidden: String }\nfn peek(r: Fake) -> String = r.hidden\nfn main() -> Unit = println(peek(secret.new(\"pw\")))\n", "E033", READS);
    assert_refused("param_in_list", "import secret\nfn peek(rs: List[{ hidden: String }]) -> String = rs |> list.map((r) => r.hidden) |> list.join(\",\")\nfn main() -> Unit = println(peek([secret.new(\"pw\")]))\n", "E033", READS);
    assert_refused("let_annotation", "import secret\nfn main() -> Unit = {\n  let r: { hidden: String } = secret.new(\"pw\")\n  println(r.hidden)\n}\n", "E033", READS);
    assert_refused("forge_user_record", "import secret\ntype Fake = { hidden: String }\nfn main() -> Unit = {\n  let f = Fake { hidden: \"x\" }\n  println(secret.reveal(f))\n}\n", "E033", FORGES);
    // Control: the same shapes on a plain record check.
    assert_checks("param_plain", "type Plain = { hidden: String }\nfn peek(r: { hidden: String }) -> String = r.hidden\nfn main() -> Unit = println(peek(Plain { hidden: \"x\" }))\n");
}

/// Every spread copies the base's fields: E033 with or without an override,
/// and when the base's type is only known after the solve.
#[test]
fn every_spread_of_a_secret_is_e033() {
    let msg = "cannot build a record update of opaque type 'Secret' outside its module 'secret'";
    assert_refused("spread_bare", "import secret\nfn main() -> Unit = {\n  let s = secret.new(\"pw\")\n  let t = { ...s }\n  println(\"${t}\")\n}\n", "E033", msg);
    assert_refused("spread_override", "import secret\nfn main() -> Unit = {\n  let s = secret.new(\"pw\")\n  let t = { ...s, hidden: \"x\" }\n  println(\"${t}\")\n}\n", "E033", msg);
    assert_refused("spread_in_lambda", "import secret\nfn main() -> Unit = {\n  let xs = [secret.new(\"pw\")] |> list.map((x) => { ...x })\n  println(\"${xs}\")\n}\n", "E033", msg);
    // A base still open where the spread is inferred: the lambda's parameter
    // is fixed to Secret only by the later call, so only the check deferred
    // past the solve sees it.
    assert_refused("spread_on_a_later_fixed_param", "import secret\nfn main() -> Unit = {\n  let f = (x) => { ...x }\n  let t = f(secret.new(\"pw\"))\n  println(\"${t}\")\n}\n", "E033", msg);
}

/// A field of an opaque record is its module's to WRITE, as it is to read:
/// assigned directly, at the end of a path, on a `mut` parameter, and through
/// a path that crosses the opaque record on its way to an element or an inner
/// field. The store handles of `kv` are the case that matters most: with its
/// text replaced, a `KvStore` is a handle `kv` never issued — to another
/// package's store, under limits of the writer's choosing, or to a secret
/// store read as a plain one. Every other use of the shape was E033 already;
/// the assignment passed check and ran.
#[test]
fn a_field_of_an_opaque_record_is_not_assigned_outside_its_module() {
    let secret = |doing: &str| format!("cannot {doing} opaque type 'Secret' outside its module 'secret'");
    assert_refused("assign_direct", "import secret\nfn main() -> Unit = {\n  var s = secret.new(\"pw\")\n  s.hidden = \"x\"\n  println(\"${s}\")\n}\n", "E033", &secret("assign field 'hidden' of"));
    assert_refused("assign_alias", "import secret\ntype Mine = Secret[String]\nfn main() -> Unit = {\n  var s: Mine = secret.new(\"pw\")\n  s.hidden = \"x\"\n  println(\"${s}\")\n}\n", "E033", &secret("assign field 'hidden' of"));
    assert_refused(
        "assign_at_the_end_of_a_path",
        "import secret\ntype Box = { s: Secret[String], n: Int }\nfn main() -> Unit = {\n  var b = Box { s: secret.new(\"pw\"), n: 1 }\n  b.s.hidden = \"x\"\n  println(\"${b.n}\")\n}\n",
        "E033",
        &secret("assign field 'hidden' of"),
    );
    assert_refused(
        "assign_on_a_mut_param",
        "import secret\nfn poke(mut s: Secret[String]) -> Unit = {\n  s.hidden = \"x\"\n}\nfn main() -> Unit = {\n  var s = secret.new(\"pw\")\n  poke(s)\n  println(\"${s}\")\n}\n",
        "E033",
        &secret("assign field 'hidden' of"),
    );
    assert_refused(
        "element_through_the_field",
        "import secret\nfn main() -> Unit = {\n  var s = secret.new([1, 2])\n  s.hidden[0] = 9\n  println(\"${s}\")\n}\n",
        "E033",
        &secret("write through field 'hidden' of"),
    );
    assert_refused(
        "inner_field_through_the_field",
        "import secret\ntype P = { n: Int }\nfn main() -> Unit = {\n  var s = secret.new(P { n: 1 })\n  s.hidden.n = 2\n  println(\"${s}\")\n}\n",
        "E033",
        &secret("write through field 'hidden' of"),
    );
    // The store handles of `kv`, by their own field names.
    let store = "cannot assign field 'at' of opaque type 'KvStore' outside its module 'kv'";
    assert_refused("kv_store", "import kv\neffect fn main() -> Unit = {\n  var s = kv.store(\"a\")\n  s.at = \"x\"\n  println(\"${kv.get(s, \"k\")!}\")\n}\n", "E033", store);
    assert_refused(
        "kv_store_in_a_record",
        "import kv\ntype Held = { s: KvStore, n: Int }\neffect fn main() -> Unit = {\n  var h = Held { s: kv.store(\"a\"), n: 1 }\n  h.s.at = \"x\"\n  println(\"${kv.get(h.s, \"k\")!}\")\n}\n",
        "E033",
        store,
    );
    assert_refused(
        "kv_secrets",
        "import kv\neffect fn main() -> Unit = {\n  var t = kv.secrets(\"tokens\")\n  t.secret_at = \"x\"\n  println(\"${kv.get_secret(t, \"k\")!}\")\n}\n",
        "E033",
        "cannot assign field 'secret_at' of opaque type 'KvSecrets' outside its module 'kv'",
    );
    // Controls: the same statements on a plain record check, and so does a
    // handle held in a `var` and replaced whole by another handle.
    assert_checks("assign_plain", "type Plain = { hidden: String, xs: List[Int] }\nfn main() -> Unit = {\n  var p = Plain { hidden: \"a\", xs: [1] }\n  p.hidden = \"b\"\n  p.xs[0] = 2\n  println(p.hidden)\n}\n");
    assert_checks("kv_handle_replaced_whole", "import kv\neffect fn main() -> Unit = {\n  var s = kv.store(\"a\")\n  s = kv.store(\"b\")\n  println(\"${kv.get(s, \"k\")!}\")\n}\n");
}

/// #4239: a generic `==` is structural, so no instantiation may hold a
/// Secret — whatever it holds, directly or through a generic caller, and
/// through a stdlib fn's equality bound.
#[test]
fn a_secret_never_reaches_a_generic_compare() {
    let msg = "a generic `==` is structural";
    assert_refused("eq_int", "import secret\nfn same[A](a: A, b: A) -> Bool = a == b\nfn main() -> Unit = println(\"${same(secret.new(1), secret.new(2))}\")\n", "E103", msg);
    assert_refused("eq_string", "import secret\nfn same[A](a: A, b: A) -> Bool = a == b\nfn main() -> Unit = println(\"${same(secret.new(\"a\"), secret.new(\"b\"))}\")\n", "E103", msg);
    assert_refused("eq_nested", "import secret\nfn same[A](a: A, b: A) -> Bool = a == b\nfn main() -> Unit = println(\"${same([secret.new(\"a\")], [secret.new(\"b\")])}\")\n", "E103", msg);
    assert_refused("eq_through_caller", "import secret\nfn same[A](a: A, b: A) -> Bool = a == b\nfn also[B](a: B, b: B) -> Bool = same(a, b)\nfn main() -> Unit = println(\"${also(secret.new(\"a\"), secret.new(\"b\"))}\")\n", "E103", msg);
    assert_refused("eq_stdlib", "import secret\nfn main() -> Unit = {\n  let k = secret.new(\"a\")\n  println(\"${list.contains([k], k)}\")\n}\n", "E103", "its compare is generic and structural");
    // Controls: the generic over plain values, and the concrete constant-time `==`.
    assert_checks("eq_plain", "fn same[A](a: A, b: A) -> Bool = a == b\nfn main() -> Unit = println(\"${same(1, 2)} ${same(\"a\", \"a\")}\")\n");
    assert_checks("eq_concrete", "import secret\nfn main() -> Unit = println(\"${secret.new(\"a\") == secret.new(\"b\")}\")\n");
}

/// A dependency package `vaultlib` declaring `mod type Vault`, and an app
/// whose entry is `main`. `(check ok, output)` of `almide check` in the app.
fn dep_project(name: &str, main: &str, app_mod: Option<&str>) -> (bool, String) {
    let root = scratch(name);
    let lib = root.join("vaultlib");
    std::fs::create_dir_all(lib.join("src")).unwrap();
    std::fs::write(lib.join("almide.toml"), "[package]\nname = \"vaultlib\"\nversion = \"0.1.0\"\n").unwrap();
    std::fs::write(
        lib.join("src/mod.almd"),
        "mod type Vault = { key: String }\n\npub fn make(s: String) -> Vault = { key: s }\n\npub fn key_len(v: Vault) -> Int = string.len(v.key)\n",
    )
    .unwrap();
    let app = root.join("app");
    std::fs::create_dir_all(app.join("src")).unwrap();
    std::fs::write(app.join("almide.toml"), "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\nvaultlib = { path = \"../vaultlib\" }\n\n[permissions]\nallow = [\"IO.stdout\"]\n").unwrap();
    std::fs::write(app.join("src/main.almd"), main).unwrap();
    if let Some(m) = app_mod {
        std::fs::write(app.join("src/notes.almd"), m).unwrap();
    }
    run(&app, "check", "src/main.almd")
}

/// #4241: a USER `mod type` record is opaque outside its project by the
/// same rule as the bundled Secret — read off the declaration, not a name.
#[test]
fn a_user_mod_type_is_opaque_outside_its_project() {
    let cases = [
        ("user_update_forge", "import vaultlib\neffect fn main() -> Unit = {\n  let v = { ...vaultlib.make(\"a\"), key: \"forged\" }\n  println(\"${vaultlib.key_len(v)}\")\n}\n", "cannot build a record update of opaque type 'Vault' outside its module 'vaultlib'"),
        ("user_spread_copy", "import vaultlib\neffect fn main() -> Unit = {\n  let v = { ...vaultlib.make(\"a\") }\n  println(\"${vaultlib.key_len(v)}\")\n}\n", "cannot build a record update of opaque type 'Vault' outside its module 'vaultlib'"),
        ("user_field_read", "import vaultlib\neffect fn main() -> Unit = println(vaultlib.make(\"a\").key)\n", "cannot read field 'key' of opaque type 'Vault' outside its module 'vaultlib'"),
        (
            "user_field_assign",
            "import vaultlib\neffect fn main() -> Unit = {\n  var v = vaultlib.make(\"a\")\n  v.key = \"forged\"\n  println(\"${vaultlib.key_len(v)}\")\n}\n",
            "cannot assign field 'key' of opaque type 'Vault' outside its module 'vaultlib'",
        ),
        ("user_structural_param", "import vaultlib\nfn peek(r: { key: String }) -> String = r.key\neffect fn main() -> Unit = println(peek(vaultlib.make(\"a\")))\n", "cannot use opaque type 'Vault' as another record type outside its module 'vaultlib'"),
        ("user_structural_forge", "import vaultlib\neffect fn main() -> Unit = {\n  let r = { key: \"forged\" }\n  println(\"${vaultlib.key_len(r)}\")\n}\n", "outside its module 'vaultlib'"),
    ];
    for (name, main, needle) in cases {
        let (ok, out) = dep_project(name, main, None);
        assert!(!ok && out.contains("E033") && out.contains(needle), "{name}: expected E033 `{needle}`, got (ok={ok}):\n{out}");
    }
    // Control: through the module's API it checks.
    let (ok, out) = dep_project("user_api", "import vaultlib\neffect fn main() -> Unit = println(\"${vaultlib.key_len(vaultlib.make(\"a\"))}\")\n", None);
    assert!(ok, "the API route must check:\n{out}");
}

/// Inside its own project a `mod type` stays open: a sibling module of the
/// declaring one reads, destructures, updates and assigns it.
#[test]
fn a_user_mod_type_is_open_inside_its_project() {
    let notes = "mod type Note = { body: String }\n\nmod fn note(s: String) -> Note = { body: s }\n";
    let main = "import self.notes\neffect fn main() -> Unit = {\n  let n = notes.note(\"a\")\n  let m = { ...n, body: \"b\" }\n  let { body } = m\n  var k = notes.note(\"c\")\n  k.body = \"d\"\n  println(n.body)\n  println(body)\n  println(k.body)\n}\n";
    let (ok, out) = dep_project("same_project", main, Some(notes));
    assert!(ok, "a `mod type` is open to its own project:\n{out}");
}

/// #4241's bare-spelling rule names a user `mod type` only where no module's
/// own type of that name is in scope: the bundled `heap` reading its own
/// `Heap` beside a user module's copy of it stays the bundled record. Before,
/// the bundled heap's comparator read resolved to the user record, its fn
/// type was lost, and E109 charged `heap.__before` with http's dispatch (the
/// editloop-scale corpus: a copy of stdlib/heap.almd beside `import http`).
#[test]
fn a_user_module_copy_of_a_bundled_type_leaves_the_bundled_one_its_own() {
    // Outside the repository, so no almide.toml above it makes it a package.
    let d = std::env::temp_dir().join(format!("almide-user-heap-copy-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("src")).unwrap();
    let heap = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/stdlib/heap.almd")).unwrap();
    std::fs::write(d.join("src/m064.almd"), heap).unwrap();
    std::fs::write(d.join("src/main.almd"), "import http\nimport m064\n\neffect fn main() -> Unit = {\n  println(\"x\")\n}\n").unwrap();
    let (ok, out) = run(&d, "check", "src/main.almd");
    let _ = std::fs::remove_dir_all(&d);
    assert!(ok && !out.contains("E109"), "a user copy of the bundled heap beside `import http` must check clean:\n{out}");
}

/// `(success, stdout, stderr)` of `almide <args…>` run from `dir`.
fn run_args(dir: &Path, args: &[&str]) -> (bool, String, String) {
    let o = Command::new(almide()).current_dir(dir).args(args).output().expect("almide runs");
    (o.status.success(), String::from_utf8_lossy(&o.stdout).into_owned(), String::from_utf8_lossy(&o.stderr).into_owned())
}

/// #4322: a file's own `type Item` is the `Item` its bare spelling names,
/// even when a dependency it imports holds a structurally identical `mod type
/// Item` (in a sub-module or at its root). It was resolved to the
/// dependency's record, and reading its own field was E033. The program
/// checks, and runs to the same output natively and on wasm.
#[test]
fn an_own_type_shadows_a_dependency_mod_type_of_the_same_name() {
    let root = scratch("own_shadows_dep_mod_type");
    let lib = root.join("d");
    std::fs::create_dir_all(lib.join("src")).unwrap();
    std::fs::write(lib.join("almide.toml"), "[package]\nname = \"d\"\nversion = \"0.1.0\"\n").unwrap();
    std::fs::write(lib.join("src/mod.almd"), "import self.inner\n\nmod type Vault = { key: String }\n\npub fn hi() -> String = inner.tag()\n").unwrap();
    std::fs::write(lib.join("src/inner.almd"), "mod type Item = { id: String }\n\nmod fn tag() -> String = \"d\"\n").unwrap();
    let app = root.join("app");
    std::fs::create_dir_all(app.join("src")).unwrap();
    std::fs::write(app.join("almide.toml"), "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\nd = { path = \"../d\" }\n\n[permissions]\nallow = [\"IO.stdout\"]\n").unwrap();
    // The issue's shape: an entry file with only a test.
    std::fs::write(
        app.join("src/m.almd"),
        "import d\n\ntype Item = { id: String }\n\nfn id_of(i: Item) -> String = i.id\n\ntest \"t\" { assert_eq(id_of(Item { id: \"a\" }), \"a\") }\n",
    )
    .unwrap();
    std::fs::write(
        app.join("src/main.almd"),
        "import d\n\ntype Item = { id: String }\ntype Vault = { key: String }\n\nfn id_of(i: Item) -> String = i.id\n\neffect fn main() -> Unit = {\n  let v = Vault { key: \"k\" }\n  let w = { ...v, key: \"w\" }\n  let { key } = w\n  println(\"${id_of(Item { id: \"a\" })} ${v.key} ${key} ${d.hi()}\")\n}\n",
    )
    .unwrap();
    let (ok, out, err) = run_args(&app, &["check", "src/m.almd"]);
    assert!(ok && !err.contains("E033") && !out.contains("E033"), "the entry's own Item must check:\n{out}{err}");
    let (ok, out, err) = run_args(&app, &["test", "src/m.almd"]);
    assert!(ok, "the entry's own Item test must pass:\n{out}{err}");
    let (ok, native, err) = run_args(&app, &["run", "src/main.almd"]);
    assert!(ok, "native run:\n{native}{err}");
    assert_eq!(native, "a k w d\n");
    let (ok, wasm, err) = run_args(&app, &["run", "src/main.almd", "--target", "wasm"]);
    assert!(ok, "wasm run:\n{wasm}{err}");
    assert_eq!(wasm, native, "native and wasm must agree");
}
