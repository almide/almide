use std::path::{Path, PathBuf};
use std::process::Command;

fn almide() -> &'static str {
    env!("CARGO_BIN_EXE_almide")
}

fn program(module: &str) -> String {
    let call = match module {
        "zlib" => "zlib.deflate(bytes.from_string(\"hello hello hello\"))",
        "http" => "http.get(\"http://127.0.0.1:1/\")",
        other => panic!("no program for {other}"),
    };
    let import = if module == "zlib" { "zlib" } else { "http" };
    format!(
        "import {import}\n\n\
         effect fn probe() -> String = match {call} {{\n  ok(_) => \"ok\",\n  err(_) => \"err\",\n}}\n\n\
         effect fn main() -> Unit = println(probe()!)\n\n\
         test \"the {module} runtime links\" {{\n  let r = probe()!\n  assert(r == \"ok\" or r == \"err\")\n}}\n"
    )
}

fn scratch(module: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("almide-runtime-crate-matrix-{}-{module}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch dir");
    dir
}

fn run(dir: &Path, args: &[&str]) -> (bool, String) {
    let out = Command::new(almide())
        .args(args)
        .current_dir(dir)
        .env_remove("CARGO_TARGET_DIR")
        .output()
        .expect("spawn almide");
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    (out.status.success(), text)
}

fn route_matrix(module: &str) {
    let dir = scratch(module);
    std::fs::write(dir.join("p.almd"), program(module)).expect("write program");
    let routes: [(&str, &[&str]); 5] = [
        ("bin", &["build", "p.almd", "-o", "p_bin"]),
        ("cdylib", &["build", "p.almd", "--cdylib", "-o", "p_cdylib"]),
        ("repr-c", &["build", "p.almd", "--repr-c", "-o", "p_reprc"]),
        ("repr-c cdylib", &["build", "p.almd", "--repr-c", "--cdylib", "-o", "p_reprc_cdylib"]),
        ("test", &["test", "p.almd"]),
    ];
    let failures: Vec<String> = routes
        .iter()
        .filter_map(|(route, args)| {
            let (ok, text) = run(&dir, args);
            (!ok).then(|| format!("--- {module} × {route} (`almide {}`):\n{text}", args.join(" ")))
        })
        .collect();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(failures.is_empty(), "{} route(s) failed:\n{}", failures.len(), failures.join("\n"));
}

#[test]
fn zlib_builds_on_every_route() {
    route_matrix("zlib");
}

#[test]
fn http_builds_on_every_route() {
    route_matrix("http");
}

#[test]
fn the_table_matches_the_runtime_manifest() {
    let manifest = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("runtime/rs/Cargo.toml"))
        .expect("runtime/rs/Cargo.toml");
    for (module, crates) in almide_codegen::RUNTIME_MODULE_CRATES {
        for (name, spec) in crates.iter() {
            let line = if spec.starts_with('{') { format!("{name} = {spec}") } else { format!("{name} = \"{spec}\"") };
            if *name == "flate2" || *name == "miniz_oxide" {
                continue;
            }
            assert!(manifest.lines().any(|l| l.trim() == line), "{module}: `{line}` is not runtime/rs/Cargo.toml's spelling");
        }
    }
    let src = |f: &str| std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(f)).unwrap();
    assert!(src("runtime/rs/src/zlib.rs").contains("flate2::"), "the zlib runtime module no longer names flate2 — update RUNTIME_MODULE_CRATES");
    assert!(src("runtime/rs/src/zlib.rs").contains("miniz_oxide::"), "the zlib runtime module no longer names miniz_oxide — update RUNTIME_MODULE_CRATES");
    assert!(src("crates/almide-rt-core/src/http_client_core.rs").contains("rustls::"), "the http client core no longer uses rustls — update RUNTIME_MODULE_CRATES");
}

#[test]
fn runtime_crate_deps_per_module() {
    let names = |code: &str| almide_codegen::runtime_crate_deps(code).into_iter().map(|(n, _)| n).collect::<Vec<_>>();
    assert_eq!(names("fn f() { almide_rt_zlib_deflate(x) }"), ["flate2", "miniz_oxide"]);
    let tls = ["rustls", "webpki-roots", "rustls-native-certs", "libcrux-ml-kem"];
    assert_eq!(names("fn f() { almide_rt_http_get(x) }"), tls);
    assert_eq!(names("fn f() { almide_rt_sse_anthropic_messages(x); almide_rt_http_get(y) }"), tls);
    assert!(names("fn f() { almide_rt_list_len(x) }").is_empty());
    assert_eq!(names("fn tls() { rustls /* comment */ :: ClientConfig::builder(); }"), tls);
    assert_eq!(names("fn kx() { libcrux_ml_kem::mlkem768::portable::generate_key_pair(seed); }"), tls);
    assert!(names("fn f() { let rustls = 1; let s = \"rustls::ClientConfig\"; /* rustls::Error */ }").is_empty());
}
