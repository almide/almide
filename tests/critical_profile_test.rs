//! #567: `almide check --profile critical` — the bounded profile (ALS §B,
//! E070–E078) applied to EVERY function of the entry program, capabilities
//! deny-all with explicit `--allow` grants.
//!
//! The load-bearing invariant is the SUBSET PROPERTY (the CG-3 "subset, not
//! a dialect" rule): critical only widens what is rejected, so every
//! critical-valid program is normal-valid, and every negative fixture here
//! is asserted to PASS the normal check — proving the profile adds
//! rejections without changing the language underneath.

use std::path::Path;
use std::process::Command;

fn almide() -> &'static str {
    env!("CARGO_BIN_EXE_almide")
}

/// Run `almide check <args>` on a source string; returns (success, stderr).
fn check(source: &str, name: &str, args: &[&str]) -> (bool, String) {
    let dir = std::env::temp_dir().join("almide-critical-profile");
    std::fs::create_dir_all(&dir).expect("mkdir");
    let src = dir.join(name);
    std::fs::write(&src, source).expect("write");
    let out = Command::new(almide())
        .arg("check")
        .arg(&src)
        .args(args)
        .current_dir(&dir)
        .output()
        .expect("spawn almide check");
    (out.status.success(), String::from_utf8_lossy(&out.stderr).to_string())
}

const CLEAN: &str = "fn sum_to(n: Int) -> Int = {\n  var acc = 0\n  for i in 0..<10 {\n    acc = acc + i\n  }\n  acc + n\n}\n\nfn main() -> Unit = {\n  println(int.to_string(sum_to(1)))\n}\n";

const WHILE_LOOP: &str = "fn count(n: Int) -> Int = {\n  var i = 0\n  while i < n {\n    i = i + 1\n  }\n  i\n}\n\nfn main() -> Unit = {\n  println(int.to_string(count(5)))\n}\n";

const RECURSION: &str = "fn fact(n: Int) -> Int =\n  if n <= 1 then 1\n  else n * fact(n - 1)\n\nfn main() -> Unit = {\n  println(int.to_string(fact(5)))\n}\n";

const RANDOM: &str = "import random\n\neffect fn main() -> Unit = {\n  let r = random.int(10, 20)\n  println(int.to_string(r))\n}\n";

#[test]
fn critical_clean_program_passes_both_modes() {
    let (crit, err) = check(CLEAN, "clean.almd", &["--profile", "critical"]);
    assert!(crit, "critical rejected the clean program:\n{err}");
    // the subset witness: the same file under the NORMAL check
    let (normal, err) = check(CLEAN, "clean.almd", &[]);
    assert!(normal, "normal check rejected the critical-clean program:\n{err}");
}

#[test]
fn while_loop_rejected_under_critical_only() {
    let (crit, err) = check(WHILE_LOOP, "wh.almd", &["--profile", "critical"]);
    assert!(!crit, "critical accepted a while loop");
    assert!(err.contains("E070"), "expected E070, got:\n{err}");
    // addressed to the profile, not to an attribute the author never wrote
    assert!(err.contains("--profile critical"), "message not profile-addressed:\n{err}");
    assert!(!err.contains("@bounded"), "critical diagnostic leaked @bounded addressing:\n{err}");
    let (normal, err) = check(WHILE_LOOP, "wh.almd", &[]);
    assert!(normal, "subset property broken — normal check rejected it too:\n{err}");
}

#[test]
fn recursion_rejected_under_critical_only() {
    let (crit, err) = check(RECURSION, "rec.almd", &["--profile", "critical"]);
    assert!(!crit, "critical accepted recursion");
    assert!(err.contains("E073"), "expected E073, got:\n{err}");
    let (normal, err) = check(RECURSION, "rec.almd", &[]);
    assert!(normal, "subset property broken — normal check rejected it too:\n{err}");
}

#[test]
fn capability_deny_all_with_explicit_grant() {
    // deny-all start: entropy is rejected and the hint names the grant flag
    let (crit, err) = check(RANDOM, "rand.almd", &["--profile", "critical"]);
    assert!(!crit, "critical accepted random.int without a grant");
    assert!(err.contains("E076"), "expected E076, got:\n{err}");
    assert!(err.contains("--allow"), "hint does not name the grant flag:\n{err}");
    // the explicit grant admits exactly that capability
    let (granted, err) =
        check(RANDOM, "rand.almd", &["--profile", "critical", "--allow", "Rand"]);
    assert!(granted, "--allow Rand did not admit random.int:\n{err}");
    // and the grant is per-capability: Time does not cover entropy
    let (wrong, _) = check(RANDOM, "rand.almd", &["--profile", "critical", "--allow", "Time"]);
    assert!(!wrong, "--allow Time wrongly admitted random.int");
    let (normal, err) = check(RANDOM, "rand.almd", &[]);
    assert!(normal, "subset property broken — normal check rejected it too:\n{err}");
}

#[test]
fn cli_vocabulary_is_closed() {
    let (ok, err) = check(CLEAN, "clean.almd", &["--profile", "bogus"]);
    assert!(!ok);
    assert!(err.contains("unknown profile"), "{err}");
    let (ok, err) = check(CLEAN, "clean.almd", &["--profile", "critical", "--allow", "Bogus"]);
    assert!(!ok);
    assert!(err.contains("unknown capability"), "{err}");
    let (ok, err) = check(CLEAN, "clean.almd", &["--allow", "Rand"]);
    assert!(!ok);
    assert!(err.contains("--allow requires --profile critical"), "{err}");
}

#[test]
fn attribute_mode_unchanged_by_the_profile_machinery() {
    // a plain check of a file with NO @bounded attribute must not run the
    // profile: the while loop passes, exactly as before #567
    let (normal, err) = check(WHILE_LOOP, "wh.almd", &[]);
    assert!(normal, "{err}");
    // and the e07x attribute fixtures still pin @bounded mode — this test
    // only guards the flag default staying off
    assert!(Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("crates/almide-frontend/src/check/bounded.rs")
        .exists());
}

/// The profile walk reaches every expression kind (#2296). Its container
/// recursion once ended in a wildcard, so a violation nested in any kind it
/// did not list was never seen: a `while` loop inside a pipe stage, an
/// `ok(..)` / `some(..)` / `err(..)` payload, a tuple index, an `if let`, a
/// spread record, an optional chain or a type-ascribed call argument, a Float
/// operation inside an interpolation hole, and a function composition all
/// passed `--profile critical` clean. Each program here is valid under the
/// normal check (the subset witness) and must be rejected with its code.
#[test]
fn a_violation_is_seen_through_every_expression_kind() {
    const LOOP: &str = "{\n    var i = 0\n    while i < n { i = i + 1 }\n    i\n  }";
    let cases: Vec<(&str, String, &str)> = vec![
        ("pipe stage", format!("fn f(n: Int) -> Int = n |> ((m) => m + {LOOP})\n\nfn main() -> Unit = println(int.to_string(f(3)))\n"), "E070"),
        ("function composition", "fn double(x: Int) -> Int = x * 2\n\nfn f(n: Int) -> Int = {\n  let g = double >> double\n  n\n}\n\nfn main() -> Unit = println(int.to_string(f(3)))\n".to_string(), "E074"),
        ("spread record", format!("type P = {{ x: Int, y: Int }}\n\nfn f(p: P, n: Int) -> P = {{ ...p, x: {LOOP} }}\n\nfn main() -> Unit = println(int.to_string(f({{ x: 1, y: 2 }}, 3).x))\n"), "E070"),
        ("tuple index", "fn f(n: Int) -> Int = ({\n    var i = 0\n    while i < n { i = i + 1 }\n    (i, 0)\n  }).0\n\nfn main() -> Unit = println(int.to_string(f(3)))\n".to_string(), "E070"),
        ("if let", format!("fn f(o: Int?, n: Int) -> Int = if let v = o {{ v + {LOOP} }} else {{ 0 }}\n\nfn main() -> Unit = println(int.to_string(f(some(1), 3)))\n"), "E070"),
        ("optional chain", format!("type P = {{ x: Int, y: Int }}\n\nfn f(n: Int) -> Int? = (some({{ x: {LOOP}, y: 0 }}))?.x\n\nfn main() -> Unit = println(int.to_string(f(3) ?? 0))\n"), "E070"),
        ("some payload", format!("fn f(n: Int) -> Int? = some({LOOP})\n\nfn main() -> Unit = println(int.to_string(f(3) ?? 0))\n"), "E070"),
        ("ok payload", format!("fn f(n: Int) -> Result[Int, String] = ok({LOOP})\n\nfn main() -> Unit = println(int.to_string(f(3) ?? 0))\n"), "E070"),
        ("err payload", format!("fn f(n: Int) -> Result[Int, Int] = err({LOOP})\n\nfn main() -> Unit = println(int.to_string(f(3) ?? 0))\n"), "E070"),
        ("type-ascribed argument", format!("fn f(n: Int) -> String = int.to_string({LOOP}: Int)\n\nfn main() -> Unit = println(f(3))\n"), "E070"),
        ("interpolation hole", "fn f(x: Float) -> String = \"${x * 2.0}\"\n\nfn main() -> Unit = println(f(1.5))\n".to_string(), "E077"),
        ("variant payload", format!("type B = | Holds(Int) | Empty\n\nfn f(n: Int) -> B = Holds({LOOP})\n\nfn main() -> Unit = println(match f(3) {{ Holds(v) => int.to_string(v), Empty => \"-\" }})\n"), "E070"),
    ];
    for (i, (kind, src, code)) in cases.iter().enumerate() {
        let name = format!("kind{i}.almd");
        let (normal, err) = check(src, &name, &[]);
        assert!(normal, "{kind}: the normal check must accept the program (subset witness):\n{err}");
        let (crit, err) = check(src, &name, &["--profile", "critical"]);
        assert!(!crit, "{kind}: --profile critical accepted a violation nested in it");
        assert!(err.contains(code), "{kind}: expected {code}, got:\n{err}");
    }
}

/// A pipe is judged as the call it lowers to, including through a trailing
/// `??` on the stage (ADR-0005): a first-order pure stdlib stage stays
/// admissible, and so does the rest of the chain.
#[test]
fn a_pipe_into_a_first_order_stdlib_member_stays_admissible() {
    let src = "fn head(xs: List[String]) -> String = xs |> list.first ?? \"none\"\n\nfn main() -> Unit = println(head([\"a\"]))\n";
    let (crit, err) = check(src, "pipe_first.almd", &["--profile", "critical"]);
    assert!(crit, "critical rejected a first-order pipe stage:\n{err}");
}

/// A variant constructor application builds a value, as a record literal or a
/// tuple does (ALS-B7, #2297). The profile once classified its `TypeName`
/// callee as an indirect call, so every Critical program that built a variant
/// value was rejected with E074. It is admissible in a function body and
/// inside a counted loop, and its payload stays judged (the "variant payload"
/// row of `a_violation_is_seen_through_every_expression_kind`).
#[test]
fn a_variant_constructor_is_a_value_not_a_call() {
    let src = "type Shape = | Circle(Int) | Dot\n\nfn mk(n: Int) -> Shape = if n > 0 then Circle(n) else Dot\n\nfn count() -> Int = {\n  var c = 0\n  for i in 0..<6 {\n    let s = if i % 2 == 0 then Circle(i) else Dot\n    c = c + (match s { Circle(_) => 1, Dot => 0 })\n  }\n  c\n}\n\nfn main() -> Unit = println(match mk(2) { Circle(r) => int.to_string(r + count()), Dot => \"dot\" })\n";
    let (crit, err) = check(src, "variant_ctor.almd", &["--profile", "critical"]);
    assert!(crit, "critical rejected a variant constructor:\n{err}");
    let (normal, err) = check(src, "variant_ctor.almd", &[]);
    assert!(normal, "normal check rejected the program:\n{err}");
    let payload = "type Box = | Holds(Int) | Empty\n\nfn f(xs: List[Int]) -> Box = Holds(list.fold(xs, 0, (a, x) => a + x))\n\nfn main() -> Unit = println(match f([1]) { Holds(v) => int.to_string(v), Empty => \"-\" })\n";
    let (crit, err) = check(payload, "variant_payload_hof.almd", &["--profile", "critical"]);
    assert!(!crit && err.contains("E074"), "a higher-order call inside a constructor payload must stay E074:\n{err}");
}

/// #4008: `--profile critical` admits only code inside the memory-safety
/// guarantee. Every `ffi.*` call — the bounds-checked Region surface of
/// ADR-0031 included — and an `@extern` declaration are E100, and no
/// `--allow` grant brings them back, unlike a capability. Each program passes
/// the normal check (the subset witness).
#[test]
fn memory_unsafe_surface_is_refused_under_critical() {
    let cases: Vec<(&str, &str)> = vec![
        ("`ffi.region`", "import ffi\n\nfn main() -> Unit = {\n  let r = ffi.region(bytes.from_string(\"abc\"))\n  println(\"ok\")\n}\n"),
        ("`ffi.len`", "import ffi\n\nfn main() -> Unit = println(int.to_string(ffi.len(ffi.region(bytes.from_string(\"abc\")))))\n"),
        ("`ffi.read`", "import ffi\n\neffect fn main() -> Unit = {\n  let b = bytes.from_string(\"abc\")\n  let c = ffi.read(ffi.region(b), 0, 3)!\n  println(int.to_string(bytes.len(c)))\n}\n"),
        ("`ffi.alloc`", "import ffi\n\neffect fn main() -> Unit = {\n  let r = ffi.alloc(3)!\n  ffi.write(r, 0, bytes.from_string(\"abc\"))!\n  println(\"ok\")\n}\n"),
        ("an `@extern` function", "@extern(rs, \"std::cmp\", \"max\")\nfn imax(a: Int, b: Int) -> Int\n\nfn main() -> Unit = println(int.to_string(imax(1, 2)))\n"),
    ];
    for (i, (what, src)) in cases.iter().enumerate() {
        let name = format!("mem_unsafe{i}.almd");
        let (normal, err) = check(src, &name, &[]);
        assert!(normal, "{what}: the normal check must accept the program (subset witness):\n{err}");
        for grants in [&["--profile", "critical"][..], &["--profile", "critical", "--allow", "IO"][..]] {
            let (crit, err) = check(src, &name, grants);
            assert!(!crit, "{what}: {grants:?} accepted it");
            assert!(err.contains("E100"), "{what}: expected E100, got:\n{err}");
            assert!(err.contains(what), "{what}: the diagnostic does not name it:\n{err}");
            assert!(err.contains("memory-safety guarantee"), "{what}: the reason is not named:\n{err}");
            assert!(err.contains("--profile critical"), "{what}: the profile is not named:\n{err}");
        }
    }
}

/// The refusal is the critical profile's, not ALS §B's: a plain `@bounded`
/// fn keeps the E070–E079 vocabulary (an `ffi` call there is the E076 of any
/// module outside the declared capability).
#[test]
fn memory_safety_refusal_is_critical_only() {
    let src = "import ffi\n\n@bounded\nfn size(b: Bytes) -> Int = ffi.len(ffi.region(b))\n\nfn main() -> Unit = println(int.to_string(size(bytes.from_string(\"abc\"))))\n";
    let (ok, err) = check(src, "bounded_ffi.almd", &[]);
    assert!(!ok, "a @bounded fn accepted an ffi call");
    assert!(err.contains("E076") && !err.contains("E100"), "expected E076 under @bounded, got:\n{err}");
}

/// #4823: a bare callee is decided by what it resolves to. A selectively
/// imported fn whose name starts with `print` was admitted by the name alone,
/// whatever it reached; it is now judged as its `module.member` spelling.
#[test]
fn a_selectively_imported_print_named_fn_is_judged_by_its_target() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("almide.toml"), "[package]\nname = \"crit\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO.stdout\"]\n").unwrap();
    std::fs::write(
        dir.path().join("src/helper.almd"),
        "import process\neffect fn print_report(cmd: String) -> String = process.exec(cmd, [])!\neffect fn run_report(cmd: String) -> String = process.exec(cmd, [])!\n",
    )
    .unwrap();
    for f in ["print_report", "run_report"] {
        std::fs::write(
            dir.path().join("src/main.almd"),
            format!("import helper.{{{f}}}\neffect fn main() -> Unit = println({f}(\"id\"))\n"),
        )
        .unwrap();
        let out = Command::new(almide())
            .args(["check", "src/main.almd", "--profile", "critical"])
            .current_dir(dir.path())
            .output()
            .expect("spawn almide check");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "`{f}` passed --profile critical with no --allow:\n{err}");
        assert!(err.contains("E074") || err.contains("E076"), "`{f}`: {err}");
    }
}

/// #4840: a receiver named like a pure stdlib module (`math`) but bound to a
/// value made `math.run(n)` read as a stdlib member; it is an indirect call
/// through the value's field, E074 under the profile.
#[test]
fn a_value_named_like_a_module_is_an_indirect_callee() {
    let src = "type Box = { run: (Int) -> Int }\n\nfn go(math: Box, n: Int) -> Int = math.run(n)\n\nfn main() -> Unit = {\n  let b = Box { run: (x) => x + 1 }\n  println(int.to_string(go(b, 1)))\n}\n";
    let (crit, err) = check(src, "shadow_math.almd", &["--profile", "critical"]);
    assert!(!crit, "`math.run(n)` through a value passed --profile critical:\n{err}");
    assert!(err.contains("indirect call") && err.contains("shadow_math.almd:3:"), "no E074 at `math.run(n)` (line 3):\n{err}");
    let (normal, err) = check(src, "shadow_math.almd", &[]);
    assert!(normal, "the normal check rejected the program:\n{err}");
}

/// #4885: `--profile` / `--allow` belong to `almide check`. `run` used to hand
/// them to the program and run it unprofiled (exit 0); it now refuses them
/// on both targets before compiling anything, and a program argument spelled
/// the same still reaches the program after `--`.
#[test]
fn run_refuses_the_check_profile_flags_instead_of_running_unprofiled() {
    let dir = tempfile::TempDir::new().unwrap();
    let src = dir.path().join("argv.almd");
    std::fs::write(&src, "import env\n\neffect fn main() -> Unit = {\n  var i = 0\n  while i < 2 { i = i + 1 }\n  println(\"args=${env.args()}\")\n}\n").unwrap();
    let run = |args: &[&str]| {
        let o = Command::new(almide()).arg("run").arg(&src).args(args).current_dir(dir.path()).output().expect("spawn almide run");
        (o.status.success(), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    for flags in [&["--profile", "critical"][..], &["--target", "wasm", "--profile", "critical"], &["--allow", "IO"], &["--profile", "critical", "--allow", "IO"]] {
        let (ok, out) = run(flags);
        assert!(!ok, "`almide run argv.almd {}` ran the program:\n{out}", flags.join(" "));
        assert!(out.contains("almide check") && !out.contains("args="), "`{}`: not refused as a check flag:\n{out}", flags.join(" "));
    }
    // control: after `--` the same words are the program's own arguments
    let (ok, out) = run(&["--target", "wasm", "--", "--profile", "critical"]);
    assert!(ok && out.contains("args=") && out.contains("--profile"), "`-- --profile critical` did not reach the program:\n{out}");
}
