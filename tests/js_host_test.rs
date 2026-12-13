use std::process::Command;

const PROGRAM: &str = "@extern(wasm, \"js\", \"js_log\")\nfn js_log(msg: String) -> Unit\n\npub fn greet(n: Int) -> Int = n + 1\npub fn shout(s: String) -> String = string.to_upper(s)\nfn main() -> Unit = js_log(\"hi ${greet(1)}\")\n";

const UNMARSHALLABLE: &str = "pub fn total(xs: Map[String, Int]) -> Int = map.len(xs)\nfn main() -> Unit = println(int.to_string(total(map.new())))\n";

fn almide() -> String {
    std::env::var("ALMIDE_BIN").unwrap_or_else(|_| format!("{}/target/release/almide", env!("CARGO_MANIFEST_DIR")))
}

fn build(dir: &std::path::Path, src: &str, args: &[&str]) -> (bool, String) {
    std::fs::write(dir.join("main.almd"), src).unwrap();
    let out = Command::new(almide()).current_dir(dir).args(["build", "main.almd"]).args(args).output().unwrap();
    (out.status.success(), String::from_utf8_lossy(&out.stderr).to_string())
}

#[test]
fn host_js_writes_the_module_the_glue_and_the_typings() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("dist")).unwrap();
    let (ok, stderr) = build(dir.path(), PROGRAM, &["--target", "wasm", "--host", "js", "-o", "dist/app.wasm"]);
    assert!(ok, "{stderr}");
    let line = stderr.lines().find(|l| l.starts_with("Built ")).unwrap_or_else(|| panic!("no Built line:\n{stderr}"));
    assert!(line.contains("dist/app.wasm + dist/app.js + dist/app.d.ts"), "{line}");
    let js = std::fs::read_to_string(dir.path().join("dist/app.js")).unwrap();
    let dts = std::fs::read_to_string(dir.path().join("dist/app.d.ts")).unwrap();
    let wasm = std::fs::read(dir.path().join("dist/app.wasm")).unwrap();
    assert!(js.contains("new URL(\"./app.wasm\", import.meta.url)"), "{js}");
    assert!(js.contains("export async function init("), "{js}");
    assert!(js.contains("export function run()"), "{js}");
    assert!(js.contains("function $greet($0)") && js.contains("function $shout($0)"), "{js}");
    assert!(js.contains("export { $greet as greet, $shout as shout };"), "{js}");
    assert!(js.contains("jsImports.js_log = (a0) =>") && js.contains("readString(a0)"), "{js}");
    assert!(js.contains("wasiImports.fd_write = wasi.fd_write"), "{js}");
    assert!(line.contains("structural leg"), "{line}");
    assert!(js.contains("const h0 = allocString($0);"), "{js}");
    assert!(js.contains("takeString(instance.exports.shout(h0))") && !js.contains("__release(h0)"), "{js}");
    assert!(dts.contains("export function greet(n: number): number;"), "{dts}");
    assert!(dts.contains("export function shout(s: string): string;"), "{dts}");
    assert!(dts.contains("js_log: (msg: string) => void;"), "{dts}");
    assert!(dts.contains("export function run(): void;"), "{dts}");
    let has = |needle: &[u8]| wasm.windows(needle.len()).any(|w| w == needle);
    assert!(has(b"__alloc") && has(b"__release"), "the host's allocator/release exports are missing");
    let (ok, stderr) = build(dir.path(), PROGRAM, &["--target", "wasm", "-o", "dist/plain.wasm"]);
    assert!(ok, "{stderr}");
    let plain = std::fs::read(dir.path().join("dist/plain.wasm")).unwrap();
    let has_plain = |needle: &[u8]| plain.windows(needle.len()).any(|w| w == needle);
    assert!(!has_plain(b"__alloc") && !has_plain(b"__release"), "a build without --host js must not carry the host exports");
}

const SCALAR_ONLY: &str = "pub fn fib(n: Int) -> Int = if n <= 1 then n else fib(n - 1) + fib(n - 2)\nfn main() -> Unit = println(int.to_string(fib(10)))\n";

#[test]
fn a_scalar_only_surface_keeps_the_module_bytes_and_ships_only_its_shims() {
    let dir = tempfile::tempdir().unwrap();
    let (ok, stderr) = build(dir.path(), SCALAR_ONLY, &["--target", "wasm", "--host", "js", "-o", "app.wasm"]);
    assert!(ok, "{stderr}");
    let (ok, stderr) = build(dir.path(), SCALAR_ONLY, &["--target", "wasm", "-o", "plain.wasm"]);
    assert!(ok, "{stderr}");
    assert_eq!(std::fs::read(dir.path().join("app.wasm")).unwrap(), std::fs::read(dir.path().join("plain.wasm")).unwrap(), "--host js must not change a scalar-only module");
    let js = std::fs::read_to_string(dir.path().join("app.js")).unwrap();
    assert!(!js.contains("function allocString(") && !js.contains("function takeString(") && !js.contains("__alloc"), "no String on the surface, no string helpers:\n{js}");
    let start = js.find("const wasi = {\n").expect("the wasi object") + "const wasi = {\n".len();
    let object = &js[start..start + js[start..].find("\n};\n").expect("the object's end")];
    let shims: Vec<&str> = object
        .lines()
        .filter(|l| l.starts_with("  ") && !l.starts_with("   ") && l.as_bytes()[2].is_ascii_lowercase() && l.contains('('))
        .map(|l| l.trim_start().split('(').next().unwrap())
        .collect();
    assert_eq!(shims, ["fd_write"], "{shims:?}");
    assert!(!shims.contains(&"path_open") && !shims.contains(&"poll_oneoff") && !shims.contains(&"fd_readdir"), "unlinked shims must not ship: {shims:?}");
    for name in &shims {
        assert!(js.contains(&format!("wasiImports.{name} = wasi.{name};")), "every emitted shim is wired: {name}\n{js}");
    }
    for line in js.lines().filter(|l| l.contains("wasiImports.")) {
        let name = line.trim().trim_start_matches("wasiImports.").split(' ').next().unwrap();
        assert!(shims.contains(&name), "every wired import has its shim: {name}");
    }
}

#[test]
fn a_boundary_type_the_host_cannot_marshal_is_refused_by_name() {
    let dir = tempfile::tempdir().unwrap();
    let (ok, stderr) = build(dir.path(), UNMARSHALLABLE, &["--target", "wasm", "--host", "js", "-o", "app.wasm"]);
    assert!(!ok, "a Map on the boundary must be refused:\n{stderr}");
    assert!(stderr.contains("--host js cannot marshal parameter `xs` of `total`"), "{stderr}");
    assert!(stderr.contains("Map"), "{stderr}");
    assert!(!stderr.contains("Applied("), "{stderr}");
    assert!(stderr.contains("local fn total"), "{stderr}");
    assert!(!dir.path().join("app.js").exists() && !dir.path().join("app.wasm").exists(), "a refused build writes nothing");
    let (ok, stderr) = build(dir.path(), UNMARSHALLABLE, &["--target", "wasm", "-o", "app.wasm"]);
    assert!(ok, "{stderr}");
}

#[test]
fn a_wasm_extern_is_a_declared_import_of_the_structural_module() {
    let dir = tempfile::tempdir().unwrap();
    let (ok, stderr) = build(dir.path(), PROGRAM, &["--target", "wasm", "-o", "app.wasm"]);
    assert!(ok, "{stderr}");
    assert!(stderr.contains("structural leg"), "{stderr}");
    let wasm = std::fs::read(dir.path().join("app.wasm")).unwrap();
    let mut imports: Vec<(String, String)> = Vec::new();
    let mut defined = 0usize;
    for payload in wasmparser::Parser::new(0).parse_all(&wasm) {
        match payload.unwrap() {
            wasmparser::Payload::ImportSection(r) => {
                for i in r.into_imports() {
                    let i = i.unwrap();
                    imports.push((i.module.to_string(), i.name.to_string()));
                }
            }
            wasmparser::Payload::FunctionSection(r) => defined = r.count() as usize,
            _ => {}
        }
    }
    assert!(imports.contains(&("js".to_string(), "js_log".to_string())), "{imports:?}");
    let pos = imports.iter().position(|(m, _)| m == "js").unwrap();
    assert!(imports[..pos].iter().all(|(m, _)| m == "wasi_snapshot_preview1"), "{imports:?}");
    assert!(defined > 0);
    let out = Command::new(almide()).current_dir(dir.path()).args(["run", "main.almd", "--target", "wasm"]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success() && stderr.contains("imports `js.js_log`") && stderr.contains("--host js"), "{stderr}");
}

const NATIVE_EXTERN: &str = "@extern(rs, \"fast_lib\", \"reverse_it\")\nfn reverse_it(s: String) -> String\n\nfn main() -> Unit = println(reverse_it(\"abc\"))\n";

#[test]
fn a_native_extern_is_refused_on_the_wasm_target() {
    let dir = tempfile::tempdir().unwrap();
    let (ok, stderr) = build(dir.path(), NATIVE_EXTERN, &["--target", "wasm", "-o", "app.wasm"]);
    assert!(!ok, "a native extern must not build for wasm:\n{stderr}");
    assert!(!dir.path().join("app.wasm").exists(), "a refused build writes nothing");
    let (ok, stderr) = build(dir.path(), NATIVE_EXTERN, &["--target", "wasm", "-o", "app.wasm"]);
    let _ = (ok, stderr);
    let out = Command::new(almide()).current_dir(dir.path()).env("ALMIDE_WASM_SKIP_STOCK_AUDIT", "1").args(["build", "main.almd", "--target", "wasm", "-o", "app.wasm"]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success() && stderr.contains("extern-native:reverse_it"), "{stderr}");
}

#[test]
fn host_is_a_wasm_option() {
    let dir = tempfile::tempdir().unwrap();
    let (ok, stderr) = build(dir.path(), PROGRAM, &["--host", "js"]);
    assert!(!ok && stderr.contains("--host is a wasm option"), "{stderr}");
    let (ok, stderr) = build(dir.path(), PROGRAM, &["--target", "wasm", "--host", "wasi"]);
    assert!(!ok && stderr.contains("accepts only `js`"), "{stderr}");
}

const HOST_MODULE: &str = "@extern(wasm, \"js\", \"js_twice\")\nfn js_twice(x: Int) -> Int\n\n@extern(wasm, \"js\", \"js_inc\")\nfn js_inc(x: Int) -> Int = _\n\nfn quad(x: Int) -> Int = js_twice(js_twice(x))\n\nfn probe() -> Int = 40\n";
const HOST_ENTRY: &str = "import self.host as host\n\nfn main() -> Unit = {\n  println(int.to_string(host.quad(3)))\n  println(int.to_string(host.js_inc(host.probe())))\n  println(int.to_string(host.js_twice(host.probe())))\n}\n";

#[test]
fn an_extern_declared_in_another_module_is_an_import_of_the_structural_module() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir(root.join("src")).unwrap();
    std::fs::write(root.join("almide.toml"), "[package]\nname = \"hostpkg\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO.stdout\"]\nnative = [\".\"]\n").unwrap();
    std::fs::write(root.join("src/host.almd"), HOST_MODULE).unwrap();
    std::fs::write(root.join("src/main.almd"), HOST_ENTRY).unwrap();
    let out = Command::new(almide())
        .current_dir(root)
        .env("ALMIDE_WASM_SKIP_STOCK_AUDIT", "1")
        .args(["build", "src/main.almd", "--target", "wasm", "--host", "js", "-o", "app.wasm"])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success() && stderr.contains("structural leg"), "{stderr}");
    let wasm = std::fs::read(root.join("app.wasm")).unwrap();
    let mut imports: Vec<(String, String)> = Vec::new();
    for payload in wasmparser::Parser::new(0).parse_all(&wasm) {
        if let wasmparser::Payload::ImportSection(r) = payload.unwrap() {
            for i in r.into_imports() {
                let i = i.unwrap();
                imports.push((i.module.to_string(), i.name.to_string()));
            }
        }
    }
    for name in ["js_twice", "js_inc"] {
        assert!(imports.contains(&("js".to_string(), name.to_string())), "{name}: {imports:?}");
    }
    let dts = std::fs::read_to_string(root.join("app.d.ts")).unwrap();
    assert!(dts.contains("js_twice: (x: number) => number;") && dts.contains("js_inc: (x: number) => number;"), "{dts}");
    if Command::new("node").arg("--version").output().is_err() {
        return;
    }
    std::fs::write(
        root.join("run.mjs"),
        "import { pathToFileURL } from \"node:url\";\nconst mod = await import(pathToFileURL(process.argv[2]).href);\nawait mod.init(undefined, { js: { js_twice: (x) => x * 2, js_inc: (x) => x + 1 } });\nmod.run();\n",
    )
    .unwrap();
    let run = Command::new("node").current_dir(root).args(["run.mjs", "app.js"]).output().unwrap();
    assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
    assert_eq!(String::from_utf8_lossy(&run.stdout), "12\n41\n80\n");
}

#[test]
fn an_export_the_host_cannot_wrap_is_refused_by_name() {
    let cases = [
        ("effect fn counts(n: Int) -> Map[String, Int] = map.new()\nfn main() -> Unit = {}\n", "cannot marshal the return type of `counts`"),
        ("fn coded(n: Int) -> Result[Int, Int] = if n > 0 then ok(n) else err(n)\nfn main() -> Unit = {}\n", "cannot marshal the return type of `coded`"),
        ("type Shape = | Dot | Box(Int)\nfn shape(n: Int) -> Shape = if n > 0 then Box(n) else Dot\nfn main() -> Unit = {}\n", "cannot wrap the return of `shape`"),
        ("type Shape = | Dot | Box(Int)\nfn area(s: Shape) -> Int = 0\nfn main() -> Unit = {}\n", "cannot wrap parameter `s` of `area`"),
    ];
    for (src, needle) in cases {
        let dir = tempfile::tempdir().unwrap();
        let (ok, stderr) = build(dir.path(), src, &["--target", "wasm", "--host", "js", "-o", "app.wasm"]);
        assert!(!ok, "must be refused ({needle}):\n{stderr}");
        assert!(stderr.contains(needle), "{stderr}");
        assert!(!dir.path().join("app.js").exists() && !dir.path().join("app.wasm").exists(), "a refused build writes nothing");
    }
}

#[test]
fn a_block_shaped_export_is_wrapped_by_its_recorded_layout() {
    let dir = tempfile::tempdir().unwrap();
    let src = "type P = { x: Int, name: String }\nfn pick(xs: List[P], b: Bytes, o: Int?) -> List[String] = xs |> list.map((p) => p.name)\nfn main() -> Unit = {}\n";
    let (ok, stderr) = build(dir.path(), src, &["--target", "wasm", "--host", "js", "-o", "app.wasm"]);
    assert!(ok, "{stderr}");
    let js = std::fs::read_to_string(dir.path().join("app.js")).unwrap();
    let dts = std::fs::read_to_string(dir.path().join("app.d.ts")).unwrap();
    assert!(js.contains(r#"const S0p0 = {k:"list",stride:4,el:{k:"rec",size:"#), "{js}");
    assert!(js.contains("const h0 = putBlock(S0p0, $0, \"pick\");") && js.contains("takeBlock(instance.exports.pick(h0, h1, h2), S0r, \"pick\")"), "{js}");
    assert!(dts.contains("export function pick(xs: Array<{ x: number; name: string }>, b: Uint8Array, o: number | undefined): Array<string>;"), "{dts}");
}

#[test]
fn an_effect_export_unwraps_its_result_block() {
    let dir = tempfile::tempdir().unwrap();
    let src = "effect fn raw(key: String) -> String = key + \"!\"\nfn plain(key: String) -> String = key + \"?\"\nfn main() -> Unit = {}\n";
    let (ok, stderr) = build(dir.path(), src, &["--target", "wasm", "--host", "js", "-o", "app.wasm"]);
    assert!(ok, "{stderr}");
    let js = std::fs::read_to_string(dir.path().join("app.js")).unwrap();
    let dts = std::fs::read_to_string(dir.path().join("app.d.ts")).unwrap();
    assert!(js.contains("return takeResult(instance.exports.raw(h0), S0r, \"raw\");") && js.contains(r#"const S0r = {k:"res",ok:{k:"str"},err:{k:"str"}};"#), "{js}");
    assert!(js.contains("takeString(instance.exports.plain(h0))"), "{js}");
    assert!(js.contains("export class AlmideError extends Error"), "{js}");
    assert!(dts.contains("export function raw(key: string): string;") && dts.contains("export class AlmideError extends Error {}"), "{dts}");
}

const ASYNC_PROGRAM: &str = "@extern(wasm, \"js\", \"kv_get\", returns: promise)\nfn kv_get(key: String) -> String\n\nfn lookup(key: String) -> String = \"value=\" + kv_get(key)\nfn width(s: String) -> Int = string.len(s)\nfn main() -> Unit = {}\n";

#[test]
fn a_promise_extern_makes_the_exports_that_reach_it_async() {
    let dir = tempfile::tempdir().unwrap();
    let (ok, stderr) = build(dir.path(), ASYNC_PROGRAM, &["--target", "wasm", "--host", "js", "-o", "app.wasm"]);
    assert!(ok, "{stderr}");
    let js = std::fs::read_to_string(dir.path().join("app.js")).unwrap();
    let dts = std::fs::read_to_string(dir.path().join("app.d.ts")).unwrap();
    assert!(js.contains("jsImports.kv_get = new WebAssembly.Suspending(async (a0) =>"), "{js}");
    assert!(js.contains("promised = { lookup: WebAssembly.promising(instance.exports.lookup) };"), "{js}");
    assert!(js.contains("jspiOrRefuse([\"kv_get\"]);"), "{js}");
    assert!(js.contains("idle(\"width\");"), "{js}");
    assert!(!js.contains("sync(\"js\", \"kv_get\""), "{js}");
    assert!(dts.contains("export function lookup(key: string): Promise<string>;"), "{dts}");
    assert!(dts.contains("export function width(s: string): number;"), "{dts}");
    assert!(dts.contains("kv_get: (key: string) => string | Promise<string>;"), "{dts}");
    let unmarked = ASYNC_PROGRAM.replace(", returns: promise", "");
    let (ok, stderr) = build(dir.path(), &unmarked, &["--target", "wasm", "--host", "js", "-o", "sync.wasm"]);
    assert!(ok, "{stderr}");
    let sync = std::fs::read_to_string(dir.path().join("sync.js")).unwrap();
    assert!(!sync.contains("Suspending") && !sync.contains("serial(") && !sync.contains("idle("), "{sync}");
}

#[test]
fn the_async_import_flag_is_removed() {
    let dir = tempfile::tempdir().unwrap();
    let (ok, stderr) = build(dir.path(), ASYNC_PROGRAM, &["--target", "wasm", "--host", "js", "--async-import", "kv_get", "-o", "app.wasm"]);
    assert!(!ok && stderr.contains("--async-import"), "{stderr}");
}

#[test]
fn an_unmarked_hook_that_returns_a_promise_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let (ok, stderr) = build(dir.path(), HOOK_ERRORS, &["--target", "wasm", "--host", "js", "-o", "app.wasm"]);
    assert!(ok, "{stderr}");
    let js = std::fs::read_to_string(dir.path().join("app.js")).unwrap();
    assert!(js.contains("if (typeof r?.then !== \"function\") return r;"), "{js}");
    assert!(js.contains("returned a Promise; mark its @extern with returns: promise"), "{js}");
    assert!(js.contains(r#"sync("js", "peek", hook("js", "peek")(readString(a0)))"#), "{js}");
    assert!(js.contains("catch (e) { if (e instanceof UnmarkedPromise) throw e; return errResult(e); }"), "{js}");
}

const HOOK_ERRORS: &str = "@extern(wasm, \"js\", \"get\")\neffect fn get(key: String) -> String\n\n@extern(wasm, \"js\", \"count\")\nfn count(key: String) -> Result[Int, String]\n\n@extern(wasm, \"js\", \"peek\")\nfn peek(key: String) -> String\n\neffect fn lookup(key: String) -> String = get(key)! + peek(key)\neffect fn total(key: String) -> Int = count(key)! + 1\nfn main() -> Unit = {}\n";

#[test]
fn a_hook_throw_is_an_err_for_a_fallible_extern_and_abandons_otherwise() {
    let dir = tempfile::tempdir().unwrap();
    let (ok, stderr) = build(dir.path(), HOOK_ERRORS, &["--target", "wasm", "--host", "js", "-o", "app.wasm"]);
    assert!(ok, "{stderr}");
    let js = std::fs::read_to_string(dir.path().join("app.js")).unwrap();
    let dts = std::fs::read_to_string(dir.path().join("app.d.ts")).unwrap();
    assert!(js.contains(r#"jsImports.get = (a0) => { try { return okResult({k:"str"}, sync("js", "get", hook("js", "get")(readString(a0)))); } catch (e) { if (e instanceof UnmarkedPromise) throw e; return errResult(e); } };"#), "{js}");
    assert!(js.contains(r#"return okResult({k:"int"}, sync("js", "count", hook("js", "count")"#), "{js}");
    assert!(js.contains(r#"catch (e) { throw abandon("js", "peek", e); }"#), "{js}");
    assert!(js.contains("if (abandoned !== null) throw new Error(abandoned);"), "{js}");
    assert!(dts.contains("count: (key: string) => number;") && dts.contains("get: (key: string) => string;"), "{dts}");
}

const FAN_PROGRAM: &str = "@extern(wasm, \"js\", \"fetch\", returns: promise)\neffect fn fetch(key: String) -> String\n\n@extern(wasm, \"js\", \"peek\", returns: promise)\nfn peek(key: String) -> String\n\n@extern(wasm, \"js\", \"tick\")\nfn tick(key: String) -> String\n\neffect fn all(keys: List[String]) -> List[String] = fan.map(keys, (k) => fetch(k))!\n\neffect fn shout(keys: List[String]) -> List[String] = fan.map(keys, (k) => fetch(k + \"!\"))!\n\neffect fn ticks(keys: List[String]) -> List[String] = fan.map(keys, (k) => ok(tick(k)))!\n\nfn main() -> Unit = println(\"fan\")\n";

fn fan_imports(wasm: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    for payload in wasmparser::Parser::new(0).parse_all(wasm) {
        if let Ok(wasmparser::Payload::ImportSection(r)) = payload {
            for (_, imp) in r.into_iter().flatten().flat_map(|g| g.into_iter().flatten()) {
                if imp.module == "almide:fan" {
                    out.push(imp.name.to_string());
                }
            }
        }
    }
    out
}

#[test]
fn a_fan_over_async_hooks_overlaps_its_waits_on_the_js_host() {
    let dir = tempfile::tempdir().unwrap();
    let (ok, stderr) = build(dir.path(), FAN_PROGRAM, &["--target", "wasm", "--host", "js", "-o", "app.wasm"]);
    assert!(ok, "{stderr}");
    let js = std::fs::read_to_string(dir.path().join("app.js")).unwrap();
    let wasm = std::fs::read(dir.path().join("app.wasm")).unwrap();
    assert_eq!(fan_imports(&wasm), ["start:fetch", "wait", "take:fetch"]);
    assert!(js.contains(r#"fanImports["start:fetch"] = (a0) => fanStart(() => hook("js", "fetch")(readString(a0)));"#), "{js}");
    assert!(js.contains(r#"fanImports["wait"] = new WebAssembly.Suspending(fanWait);"#), "{js}");
    assert!(js.contains(r#"fanImports["take:fetch"] = (s) => { try { return okResult({k:"str"}, fanTake(s)); } catch (e) { return errResult(e); } };"#), "{js}");
    assert!(js.contains("obj[\"almide:fan\"] = fanImports;") && js.contains("function fanTake(k)"), "{js}");
    assert!(js.contains("all: WebAssembly.promising(instance.exports.all)"), "{js}");
    let seq = Command::new(almide()).current_dir(dir.path()).env("ALMIDE_FAN_SEQUENTIAL", "1").args(["build", "main.almd", "--target", "wasm", "--host", "js", "-o", "seq.wasm"]).output().unwrap();
    assert!(seq.status.success(), "{}", String::from_utf8_lossy(&seq.stderr));
    assert!(fan_imports(&std::fs::read(dir.path().join("seq.wasm")).unwrap()).is_empty());
    assert!(!std::fs::read_to_string(dir.path().join("seq.js")).unwrap().contains("fanImports"));
    let (ok, stderr) = build(dir.path(), FAN_PROGRAM, &["--target", "wasm", "-o", "plain.wasm"]);
    assert!(ok, "{stderr}");
    assert!(fan_imports(&std::fs::read(dir.path().join("plain.wasm")).unwrap()).is_empty());
}

#[test]
fn an_extern_on_the_fan_protocol_module_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let src = "@extern(wasm, \"almide:fan\", \"wait\")\nfn wait() -> Unit\n\nfn main() -> Unit = wait()\n";
    let (ok, stderr) = build(dir.path(), src, &["--target", "wasm", "--host", "js", "-o", "app.wasm"]);
    assert!(!ok && stderr.contains("error[E085]") && stderr.contains("imports `almide:fan.wait`"), "{stderr}");
    assert!(!dir.path().join("app.wasm").exists() && !dir.path().join("app.js").exists(), "a refused program left an artifact");
}

#[test]
fn a_source_name_is_never_a_binding_of_the_glue() {
    let dir = tempfile::tempdir().unwrap();
    let src = "fn process(s: String) -> String = s\nfn view(x: Int) -> Int = x\nfn delete(default: Int, new: Int) -> Int = default - new\nfn `let`(class: String) -> String = class\nfn main() -> Unit = {}\n";
    let (ok, stderr) = build(dir.path(), src, &["--target", "wasm", "--host", "js", "-o", "app.wasm"]);
    assert!(ok, "{stderr}");
    let js = std::fs::read_to_string(dir.path().join("app.js")).unwrap();
    let dts = std::fs::read_to_string(dir.path().join("app.d.ts")).unwrap();
    for name in ["process", "view", "delete", "let"] {
        assert!(js.contains(&format!("function ${name}($0")), "{js}");
        assert!(!js.contains(&format!("export function {name}(")), "{js}");
    }
    assert_eq!(js.matches("function view(").count(), 1, "{js}");
    assert!(!js.contains("function process(") && !js.contains("function delete(") && !js.contains("function let("), "{js}");
    assert!(js.contains("export { $process as process, $view as view, $delete as delete, $let as let };"), "{js}");
    assert!(js.contains("process.versions.node") && js.contains("function view() {"), "{js}");
    assert!(dts.contains("export function process(s: string): string;") && dts.contains("export function view(x: number): number;"), "{dts}");
    assert!(dts.contains("declare function $delete(default$: number, new$: number): number;\nexport { $delete as delete };"), "{dts}");
    assert!(dts.contains("declare function $let(class$: string): string;\nexport { $let as let };"), "{dts}");
}

#[test]
fn a_pub_fn_named_like_a_glue_export_is_refused_by_name() {
    let dir = tempfile::tempdir().unwrap();
    let (ok, stderr) = build(dir.path(), "fn init(x: Int) -> Int = x\nfn main() -> Unit = {}\n", &["--target", "wasm", "--host", "js", "-o", "app.wasm"]);
    assert!(!ok, "a pub fn `init` must be refused:\n{stderr}");
    assert!(stderr.contains("--host js cannot export `init`: the generated glue already exports `init`"), "{stderr}");
    assert!(stderr.contains("AlmideExit, init, run") && stderr.contains("local fn init"), "{stderr}");
    assert!(!dir.path().join("app.js").exists(), "a refused build writes no glue");
    let (ok, stderr) = build(dir.path(), "fn run(x: Int) -> Int = x\nfn main() -> Unit = {}\n", &["--target", "wasm", "--host", "js", "-o", "app.wasm"]);
    assert!(!ok && stderr.contains("cannot export `run`"), "with a main, `run` is the glue's:\n{stderr}");
    let (ok, stderr) = build(dir.path(), "fn run(x: Int) -> Int = x\n", &["--target", "wasm", "--host", "js", "-o", "app.wasm"]);
    assert!(ok, "{stderr}");
    let js = std::fs::read_to_string(dir.path().join("app.js")).unwrap();
    assert!(js.contains("export { $run as run };") && !js.contains("export function run("), "{js}");
}

#[test]
fn a_pub_fn_the_module_cannot_export_is_refused_by_name() {
    let dir = tempfile::tempdir().unwrap();
    let (ok, stderr) = build(dir.path(), "fn memory(x: Int) -> Int = x\nfn main() -> Unit = {}\n", &["--target", "wasm", "--host", "js", "-o", "app.wasm"]);
    assert!(!ok, "a pub fn `memory` must be refused:\n{stderr}");
    assert!(stderr.contains("--host js cannot export `memory`: the toolchain writes an export of that name into the module itself"), "{stderr}");
    assert!(stderr.contains("local fn memory") && stderr.contains("@export(wasm,"), "{stderr}");
    assert!(!dir.path().join("app.js").exists(), "a refused build writes no glue");
    let (ok, stderr) = build(dir.path(), "@export(wasm, \"memory_of\")\nfn memory(x: Int) -> Int = x\nfn main() -> Unit = {}\n", &["--target", "wasm", "--host", "js", "-o", "app.wasm"]);
    assert!(ok, "{stderr}");
    let js = std::fs::read_to_string(dir.path().join("app.js")).unwrap();
    assert!(js.contains("export { $memory_of as memory_of };"), "{js}");
    let (ok, stderr) = build(dir.path(), "fn memory(x: Int) -> Int = x\nfn main() -> Unit = {}\n", &["--target", "wasm", "-o", "plain.wasm"]);
    assert!(ok, "{stderr}");
}
