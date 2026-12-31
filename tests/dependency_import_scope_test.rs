use std::path::{Path, PathBuf};

fn write_dependency(root: &Path) -> PathBuf {
    let dep = root.join("dep");
    std::fs::create_dir_all(dep.join("src")).unwrap();
    std::fs::write(
        dep.join("almide.toml"),
        "[package]\nname = \"dep\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO.stdout\"]\n",
    )
    .unwrap();
    std::fs::write(
        dep.join("src").join("view.almd"),
        "type View = { kind: String, text: String }\n\nfn text(s: String) -> View = View { kind: \"text\", text: s }\n",
    )
    .unwrap();
    std::fs::write(
        dep.join("src").join("demo.almd"),
        "fn banner() -> String = \"demo\"\n",
    )
    .unwrap();
    std::fs::write(
        dep.join("src").join("mod.almd"),
        "import self.demo as demo\n\nfn headline() -> String = demo.banner()\n",
    )
    .unwrap();
    dep
}

fn resolve(entry: &Path, dep: &Path) -> Vec<String> {
    let src = std::fs::read_to_string(entry).unwrap();
    let mut parser = almide::parser::Parser::new(almide::lexer::Lexer::tokenize(&src));
    let program = parser.parse().expect("entry parses");
    let pkg_id = almide::project::PkgId::from_version_str("dep", "1.0.0");
    let resolved = almide::resolve::resolve_imports_with_deps(
        entry.to_str().unwrap(),
        &program,
        &[almide::project::DepSource { module: "dep".into(), pkg_id, source_dir: dep.join("src"), requires: vec![], direct: true }],
    )
    .expect("resolution succeeds");
    resolved.modules.into_iter().map(|(n, _, _, _)| n).collect()
}

fn consumer(root: &Path, files: &[(&str, &str)]) -> PathBuf {
    let app = root.join("app");
    std::fs::create_dir_all(app.join("src")).unwrap();
    std::fs::write(
        app.join("almide.toml"),
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO.stdout\"]\n",
    )
    .unwrap();
    for (name, body) in files {
        std::fs::write(app.join("src").join(name), body).unwrap();
    }
    app.join("src").join("mod.almd")
}

#[test]
fn importing_a_submodule_from_the_root_loads_only_that_submodule() {
    let td = tempfile::TempDir::new().unwrap();
    let dep = write_dependency(td.path());
    let entry = consumer(
        td.path(),
        &[("mod.almd", "import dep.view as v\n\nfn main() -> Unit = println(v.text(\"hi\").text)\n")],
    );
    let mods = resolve(&entry, &dep);
    assert!(mods.iter().any(|m| m == "dep.view"), "got {mods:?}");
    assert!(!mods.iter().any(|m| m == "dep"), "the package ROOT must not be loaded: {mods:?}");
    assert!(!mods.iter().any(|m| m == "dep.demo"), "an unreached sibling must not be loaded: {mods:?}");
}

#[test]
fn importing_a_submodule_from_a_self_submodule_loads_the_same_set() {
    let td = tempfile::TempDir::new().unwrap();
    let dep = write_dependency(td.path());
    let entry = consumer(
        td.path(),
        &[
            ("app.almd", "import dep.view as v\n\nfn label() -> String = v.text(\"hi\").text\n"),
            ("mod.almd", "import self.app as app\n\nfn main() -> Unit = println(app.label())\n"),
        ],
    );
    let mods = resolve(&entry, &dep);
    assert!(mods.iter().any(|m| m == "dep.view"), "got {mods:?}");
    assert!(
        !mods.iter().any(|m| m == "dep"),
        "the package ROOT must not be loaded from a self submodule either: {mods:?}"
    );
    assert!(
        !mods.iter().any(|m| m == "dep.demo"),
        "an unreached sibling must not be loaded from a self submodule either: {mods:?}"
    );
}

#[test]
fn importing_the_whole_package_still_loads_its_siblings() {
    let td = tempfile::TempDir::new().unwrap();
    let dep = write_dependency(td.path());
    let entry = consumer(
        td.path(),
        &[("mod.almd", "import dep\n\nfn main() -> Unit = println(dep.headline())\n")],
    );
    let mods = resolve(&entry, &dep);
    assert!(mods.iter().any(|m| m == "dep"), "got {mods:?}");
    assert!(mods.iter().any(|m| m == "dep.demo"), "the root's sibling must come along: {mods:?}");
}

#[test]
fn update_advances_a_branch_pin_but_never_a_tag_pin() {
    let dir = std::env::temp_dir().join(format!("almide-update-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("tempdir");
    std::fs::write(
        dir.join("almide.toml"),
        "[package]\nname = \"probe\"\n\n[dependencies]\npinned = { git = \"https://github.com/almide/base64.git\", tag = \"v0.1.0\" }\n\n[permissions]\nallow = [\"IO.stdout\"]\n",
    ).expect("write toml");
    std::fs::write(
        dir.join("almide.lock"),
        "# almide.lock — auto-generated, do not edit\n\npinned = { git = \"https://github.com/almide/base64.git\", ref = \"v0.1.0\", commit = \"0000000000000000000000000000000000000000\", sum = \"h1:VH/000Gq8cfO+7r0jMmLL6qlPCbm2ngd4G30fdTGqnI=\" }\n",
    ).expect("write lock");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_almide"))
        .args(["update"])
        .current_dir(&dir)
        .output()
        .expect("run almide update");
    let combined = format!("{}{}",
        String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(
        combined.contains("pinned to tag"),
        "a tag-pinned dep must be reported as skipped, got:\n{combined}"
    );
    let lock = std::fs::read_to_string(dir.join("almide.lock")).expect("read lock");
    assert!(
        lock.contains("0000000000000000000000000000000000000000"),
        "a tag-pinned dep's lock entry must stay byte-identical, got:\n{lock}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
