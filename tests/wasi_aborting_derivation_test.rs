#[path = "support/novel.rs"]
mod novel;

use almide::codegen::runtime_reach::{intrinsic_fns_reaching, reaching_fns, wasip1_aborting_fns, WASIP1_ABORTING_CALLS};

fn shapes(aborting: &str) -> (String, String, String, String) {
    let sym = novel::runtime_symbol();
    let helper = novel::ident("helper");
    let module = novel::module();
    let func = novel::ident("f");
    let rt = format!("pub fn {sym}() -> i64 {{ {helper}() }}\nfn {helper}() -> i64 {{ {aborting} }}\n");
    let src = format!("@intrinsic(\"{sym}\")\neffect fn {func}() -> Int = _\n");
    (rt, src, module, format!("{func}"))
}

#[test]
fn novel_a_fresh_intrinsic_reaching_an_aborting_call_is_derived_unavailable() {
    for call in WASIP1_ABORTING_CALLS {
        let (rt, src, module, func) = shapes(&format!("{call}) as i64"));
        let reached = reaching_fns(&[("rtmod", rt.as_str())], WASIP1_ABORTING_CALLS);
        let fns = intrinsic_fns_reaching(&[(module.as_str(), src.as_str())], &reached);
        assert!(fns.contains_key(&format!("{module}.{func}")), "{call}: a fresh fn reaching it was not derived: {fns:?}");
    }
    let (rt, src, module, _) = shapes("std::net::TcpStream::connect(\"a:1\").map_or(0, |_| 1)");
    let reached = reaching_fns(&[("rtmod", rt.as_str())], WASIP1_ABORTING_CALLS);
    assert!(intrinsic_fns_reaching(&[(module.as_str(), src.as_str())], &reached).is_empty());
}

const PUBLIC_CALLS: &[(&str, &str, &str)] = &[
    ("process.pid", "process", "let _ = process.pid()"),
    (
        "process.__os_spawn_detached",
        "process",
        "let _ = process.spawn_detached(process.ProcessCommand { cmd: \"/bin/true\", args: [] }, \"detached.log\")!",
    ),
    ("unix.__os_shm_create", "unix", "let _ = unix.shm_create(4096)!"),
];

#[test]
fn every_derived_fn_is_refused_by_check_on_the_wasi_route() {
    let fns = wasip1_aborting_fns();
    assert!(!fns.is_empty(), "the derivation found nothing: the runtime scan went blind");
    for (key, symbol) in fns {
        let Some((_, module, call)) = PUBLIC_CALLS.iter().find(|(k, _, _)| k == key) else {
            panic!("derived `{key}` ({symbol}) has no public call in PUBLIC_CALLS: add the stdlib fn that reaches it");
        };
        let t = check_wasi(&format!("import {module}\n\neffect fn main() -> Unit = {{\n  {call}\n  println(\"x\")\n}}\n"));
        assert!(t.0 == false && t.1.contains("error[E081]") && t.1.contains("--target wasi"), "{key} ({symbol}) not refused through `{call}`:\n{}", t.1);
    }
}

#[test]
fn exec_and_output_are_not_refused_on_the_wasi_route() {
    let fns = wasip1_aborting_fns();
    for f in ["process.exec", "process.output", "process.__os_output", "process.run", "process.run_code", "process.__os_run"] {
        assert!(!fns.contains_key(f), "{f} derived as aborting: {fns:?}");
    }
    let (ok, text) = check_wasi("import process\n\neffect fn main() -> Unit = {\n  let r = process.exec(\"true\", [])!\n  let o = process.output(process.ProcessCommand { cmd: \"true\", args: [] })!\n  println(\"${r}${o.code}\")\n}\n");
    assert!(ok, "exec / output refused on the wasi route:\n{text}");
}

fn check_wasi(src: &str) -> (bool, String) {
    let d = std::env::temp_dir().join(format!("almide-4918-{}-{}", novel::ident("d"), std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("p.almd"), src).unwrap();
    let o = std::process::Command::new(env!("CARGO_BIN_EXE_almide")).args(["check", "p.almd", "--target", "wasi"]).current_dir(&d).output().unwrap();
    let _ = std::fs::remove_dir_all(&d);
    (o.status.success(), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
}
