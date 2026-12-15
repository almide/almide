use std::path::Path;

fn write(path: &Path, content: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).expect("mkdir");
    std::fs::write(path, content).expect("write");
}

fn run_project(tag: &str, files: &[(&str, &str)]) -> almide_interp::RunOutcome {
    let root = std::env::temp_dir().join(format!("almide-interp-spaced-{tag}"));
    let _ = std::fs::remove_dir_all(&root);
    for (name, content) in files {
        write(&root.join(name), content);
    }
    let entry = root.join("main.almd");
    let source = std::fs::read_to_string(&entry).expect("read entry");
    let ir = almide::wasm_leg::lower_to_ir(entry.to_str().unwrap(), &source)
        .expect("front failed");
    almide_interp::Interpreter::new(&ir).run_main()
}

#[test]
fn colliding_module_globals_resolve_per_space() {
    let out = run_project("collide", &[
        (
            "alpha.almd",
            "pub let TAG = \"alpha\"\n\npub fn get() -> String = TAG\n",
        ),
        (
            "beta.almd",
            "pub let TAG = \"beta\"\n\npub fn get() -> String = TAG\n",
        ),
        (
            "main.almd",
            "import alpha\nimport beta\n\nfn main() -> Unit = {\n  println(alpha.get())\n  println(beta.get())\n  println(alpha.TAG)\n  println(beta.TAG)\n}\n",
        ),
    ]);
    assert_eq!(
        out.status,
        almide_interp::RunStatus::Ok,
        "run failed: stderr=<{}>",
        out.stderr
    );
    assert_eq!(out.stdout, "alpha\nbeta\nalpha\nbeta\n", "wrong global resolution");
}

#[test]
fn cross_module_initializer_reads_through_alias() {
    let out = run_project("xinit", &[
        ("base.almd", "pub let NAME = \"almide\"\n"),
        (
            "banner.almd",
            "import base\n\npub let LINE = \"[\" + base.NAME + \"]\"\n",
        ),
        (
            "main.almd",
            "import banner\n\nfn main() -> Unit = {\n  println(banner.LINE)\n}\n",
        ),
    ]);
    assert_eq!(
        out.status,
        almide_interp::RunStatus::Ok,
        "run failed: stderr=<{}>",
        out.stderr
    );
    assert_eq!(out.stdout, "[almide]\n");
}

#[test]
fn mutable_cross_space_alias_abstains() {
    let out = run_project("mutalias", &[
        (
            "counter.almd",
            "pub var count = 0\n\npub fn bump() -> Unit = {\n  count = count + 1\n}\n",
        ),
        (
            "main.almd",
            "import counter\n\nfn main() -> Unit = {\n  counter.bump()\n  println(\"${counter.count}\")\n}\n",
        ),
    ]);
    assert!(
        matches!(out.status, almide_interp::RunStatus::Unsupported(_)),
        "expected the mutable cross-space abstain; got {:?} stdout=<{}> stderr=<{}>",
        out.status,
        out.stdout,
        out.stderr
    );
}

#[test]
fn same_space_mutable_global_still_evaluates() {
    let out = run_project("mutlocal", &[
        (
            "counter.almd",
            "var count = 10\n\npub fn bump() -> Unit = {\n  count = count + 1\n}\n\npub fn read() -> Int = count\n",
        ),
        (
            "main.almd",
            "import counter\n\nfn main() -> Unit = {\n  counter.bump()\n  counter.bump()\n  println(\"${counter.read()}\")\n}\n",
        ),
    ]);
    assert_eq!(
        out.status,
        almide_interp::RunStatus::Ok,
        "run failed: stderr=<{}>",
        out.stderr
    );
    assert_eq!(out.stdout, "12\n");
}

#[test]
fn a_module_tail_call_reaches_its_own_sibling_not_the_roots_namesake() {
    let out = run_project("tailsibling", &[
        (
            "walker.almd",
            "fn step(n: Int, acc: Int) -> Int = if n == 0 then acc else step(n - 1, acc + 1)\n\npub fn count(n: Int) -> Int = step(n, 0)\n",
        ),
        (
            "main.almd",
            "import walker\n\nfn step(n: Int, acc: Int) -> Int = if n > 100 then step(n - 1, acc) else 999 + n + acc\n\nfn main() -> Unit = {\n  println(int.to_string(walker.count(3)))\n  println(int.to_string(step(1, 2)))\n}\n",
        ),
    ]);
    assert_eq!(out.status, almide_interp::RunStatus::Ok, "run failed: stderr=<{}>", out.stderr);
    assert_eq!(out.stdout, "3\n1002\n");
}
