//! `almide build --target wasm --host js` (#2265) writes the JS host next to
//! the module: `<mod>.js` + `<mod>.d.ts`, the two extra exports the host
//! calls, and a build-time refusal for a boundary type it cannot marshal.
//! Running the glue under node is `scripts/check-js-host.sh`'s job; this file
//! pins what the compiler writes and refuses.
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
    // The glue loads the module by its own file name, exposes main as run(),
    // one wrapper per pub fn, and wires the extern through hooks.js.
    assert!(js.contains("new URL(\"./app.wasm\", import.meta.url)"), "{js}");
    assert!(js.contains("export async function init("), "{js}");
    assert!(js.contains("export function run()"), "{js}");
    // Each wrapper is the glue's `$` binding exported under the source name
    // (#4943), with the glue's `$<i>` parameters.
    assert!(js.contains("function $greet($0)") && js.contains("function $shout($0)"), "{js}");
    assert!(js.contains("export { $greet as greet, $shout as shout };"), "{js}");
    assert!(js.contains("jsImports.js_log = (a0) =>") && js.contains("readString(a0)"), "{js}");
    assert!(js.contains("wasiImports.fd_write = wasi.fd_write"), "{js}");
    // A String parameter goes in through the module's allocator. On the
    // structural leg (#2275: the extern import no longer routes the program
    // to the incumbent) ownership is per fn: `shout` hands `s` to
    // `string.to_upper`, so the callee owns the block and the host does not
    // release it after the call.
    assert!(line.contains("structural leg"), "{line}");
    assert!(js.contains("const h0 = allocString($0);"), "{js}");
    assert!(js.contains("takeString(instance.exports.shout(h0))") && !js.contains("__release(h0)"), "{js}");
    assert!(dts.contains("export function greet(n: number): number;"), "{dts}");
    assert!(dts.contains("export function shout(s: string): string;"), "{dts}");
    assert!(dts.contains("js_log: (msg: string) => void;"), "{dts}");
    assert!(dts.contains("export function run(): void;"), "{dts}");
    // The two host-called exports exist only under the switch, and only for a
    // surface that marshals a String (#2276): `shout` and `js_log` do.
    let has = |needle: &[u8]| wasm.windows(needle.len()).any(|w| w == needle);
    assert!(has(b"__alloc") && has(b"__release"), "the host's allocator/release exports are missing");
    let (ok, stderr) = build(dir.path(), PROGRAM, &["--target", "wasm", "-o", "dist/plain.wasm"]);
    assert!(ok, "{stderr}");
    let plain = std::fs::read(dir.path().join("dist/plain.wasm")).unwrap();
    let has_plain = |needle: &[u8]| plain.windows(needle.len()).any(|w| w == needle);
    assert!(!has_plain(b"__alloc") && !has_plain(b"__release"), "a build without --host js must not carry the host exports");
}

const SCALAR_ONLY: &str = "pub fn fib(n: Int) -> Int = if n <= 1 then n else fib(n - 1) + fib(n - 2)\nfn main() -> Unit = println(int.to_string(fib(10)))\n";

/// A scalar-only surface ships nothing for a String (#2276): the module is
/// byte-identical to the build without `--host js`, the glue carries no
/// string helpers, and the `wasi` object holds exactly the shims the shipped
/// module imports.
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
    // The shipped module imports only what its reached code calls (#3136):
    // `fib` prints and can neither trap nor exit, so `fd_write` alone.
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
    // The type is spelled as in source, and the hint names `local fn`: an
    // unmarked fn is public, so "drop `pub`" would not apply (#3360).
    assert!(!stderr.contains("Applied("), "{stderr}");
    assert!(stderr.contains("local fn total"), "{stderr}");
    assert!(!dir.path().join("app.js").exists() && !dir.path().join("app.wasm").exists(), "a refused build writes nothing");
    // The same program builds without the switch: the refusal is the host's, not the module's.
    let (ok, stderr) = build(dir.path(), UNMARSHALLABLE, &["--target", "wasm", "-o", "app.wasm"]);
    assert!(ok, "{stderr}");
}

/// `@extern(wasm, module, name)` on the structural leg (#2275): the fn is a
/// declared import of the module (no body, no stub), calls reach it by
/// index, and the JS host serves it from `init({ js: { name } })`.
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
    // The WASI imports come first; the program's own import follows them.
    let pos = imports.iter().position(|(m, _)| m == "js").unwrap();
    assert!(imports[..pos].iter().all(|(m, _)| m == "wasi_snapshot_preview1"), "{imports:?}");
    assert!(defined > 0);
    // `almide run --target wasm` has no host for it and says so, instead of
    // wasmtime's "unknown import" at instantiation.
    let out = Command::new(almide()).current_dir(dir.path()).args(["run", "main.almd", "--target", "wasm"]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success() && stderr.contains("imports `js.js_log`") && stderr.contains("--host js"), "{stderr}");
}

const NATIVE_EXTERN: &str = "@extern(rs, \"fast_lib\", \"reverse_it\")\nfn reverse_it(s: String) -> String\n\nfn main() -> Unit = println(reverse_it(\"abc\"))\n";

/// A native (`rs`) extern has no wasm host: the wasm build refuses on both
/// legs instead of emitting a hollow import.
#[test]
fn a_native_extern_is_refused_on_the_wasm_target() {
    let dir = tempfile::tempdir().unwrap();
    let (ok, stderr) = build(dir.path(), NATIVE_EXTERN, &["--target", "wasm", "-o", "app.wasm"]);
    assert!(!ok, "a native extern must not build for wasm:\n{stderr}");
    assert!(!dir.path().join("app.wasm").exists(), "a refused build writes nothing");
    let (ok, stderr) = build(dir.path(), NATIVE_EXTERN, &["--target", "wasm", "-o", "app.wasm"]);
    let _ = (ok, stderr);
    // The structural leg names the wall: ALMIDE_WASM_SKIP_STOCK_AUDIT turns the reroute into the reason.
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

/// The host bindings of a package in a module of their own (#2876, #2878):
/// `host.almd` declares one extern BODYLESS and one `= _`, a sibling fn that
/// calls the extern, and a plain fn. Every call from the entry — to either
/// extern, to the sibling, to the plain fn — lowers on the structural leg
/// (a bodyless decl used to hide the whole module; a module's extern used to
/// be no fn at all), both externs are declared imports of the module, and
/// the JS host serves them from `init({ js })`.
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
    // The route-flip probe: a structural decline is the build's error, not a reroute.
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
    // Run the glue when node is on PATH (scripts/check-js-host.sh's CI job
    // installs it; locally its absence only skips the run).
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

/// #3352, #3354: an export whose boundary the host cannot carry is refused
/// at build time by name — a Map, a declared Result whose err is not a
/// String, a variant (the module's record says so) — never a wrapper that
/// reads garbage.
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

/// #3354: a block-shaped export is wrapped by its recorded layout, and the
/// typings name the JS shape.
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

/// #3352: an effect fn's wrapper unwraps its Result block (`takeResult`) and
/// the typings name the ok type; a plain fn of the same type keeps the plain
/// wrapper. Running both exits under node is `effect_exports` in
/// `spec/wasm_host_js`.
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

/// #3353/#3371: an `@extern(wasm, "js", ..., returns: promise)` import is
/// wrapped in `WebAssembly.Suspending`, and exactly the exports that reach it
/// become async; the rest stay synchronous behind the busy guard. Running it
/// is `async_imports` in `spec/wasm_host_js` (needs a node with JSPI).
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
    // A marked hook awaits; it carries no thenable refusal.
    assert!(!js.contains("sync(\"js\", \"kv_get\""), "{js}");
    assert!(dts.contains("export function lookup(key: string): Promise<string>;"), "{dts}");
    assert!(dts.contains("export function width(s: string): number;"), "{dts}");
    assert!(dts.contains("kv_get: (key: string) => string | Promise<string>;"), "{dts}");
    // Unmarked, the glue is the synchronous one.
    let unmarked = ASYNC_PROGRAM.replace(", returns: promise", "");
    let (ok, stderr) = build(dir.path(), &unmarked, &["--target", "wasm", "--host", "js", "-o", "sync.wasm"]);
    assert!(ok, "{stderr}");
    let sync = std::fs::read_to_string(dir.path().join("sync.js")).unwrap();
    assert!(!sync.contains("Suspending") && !sync.contains("serial(") && !sync.contains("idle("), "{sync}");
}

/// #3371: the build flag `--async-import` is gone — the marker lives on the
/// extern declaration.
#[test]
fn the_async_import_flag_is_removed() {
    let dir = tempfile::tempdir().unwrap();
    let (ok, stderr) = build(dir.path(), ASYNC_PROGRAM, &["--target", "wasm", "--host", "js", "--async-import", "kv_get", "-o", "app.wasm"]);
    assert!(!ok && stderr.contains("--async-import"), "{stderr}");
}

/// #3371: a sync hook's answer goes through `sync()`, which refuses a
/// thenable with the named fix and abandons the instance; a fallible hook's
/// catch passes that refusal through instead of turning it into an err.
/// Running it is `unmarked_promise` in `spec/wasm_host_js`.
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

/// #3356: a fallible extern (`effect fn`, `Result[T, String]`) imports as a
/// Result block the hook answers — a throw becomes the err; an infallible
/// one abandons the instance on a throw. Running both is `hook_errors` in
/// `spec/wasm_host_js`.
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

/// The `almide:fan` imports a module names, read from its bytes.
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

/// #3383: on `--host js`, a fan whose element is one async-hook call on
/// values it already has imports the start / wait / take protocol, and only
/// `wait` suspends. An element that computes its argument, or calls a sync
/// hook, stays sequential; `ALMIDE_FAN_SEQUENTIAL=1` and a build without
/// `--host js` name no protocol import. Running both lowerings and comparing
/// them is `fan_async_overlap` in `spec/wasm_host_js` (needs JSPI).
#[test]
fn a_fan_over_async_hooks_overlaps_its_waits_on_the_js_host() {
    let dir = tempfile::tempdir().unwrap();
    let (ok, stderr) = build(dir.path(), FAN_PROGRAM, &["--target", "wasm", "--host", "js", "-o", "app.wasm"]);
    assert!(ok, "{stderr}");
    let js = std::fs::read_to_string(dir.path().join("app.js")).unwrap();
    let wasm = std::fs::read(dir.path().join("app.wasm")).unwrap();
    // `all` overlaps; `shout` computes its argument and `ticks` calls a sync
    // hook, so neither reaches the protocol.
    assert_eq!(fan_imports(&wasm), ["start:fetch", "wait", "take:fetch"]);
    assert!(js.contains(r#"fanImports["start:fetch"] = (a0) => fanStart(() => hook("js", "fetch")(readString(a0)));"#), "{js}");
    assert!(js.contains(r#"fanImports["wait"] = new WebAssembly.Suspending(fanWait);"#), "{js}");
    assert!(js.contains(r#"fanImports["take:fetch"] = (s) => { try { return okResult({k:"str"}, fanTake(s)); } catch (e) { return errResult(e); } };"#), "{js}");
    assert!(js.contains("obj[\"almide:fan\"] = fanImports;") && js.contains("function fanTake(k)"), "{js}");
    // The export reaching `wait` is entered through promising.
    assert!(js.contains("all: WebAssembly.promising(instance.exports.all)"), "{js}");
    // The ablation switch and a build without the host leave no protocol.
    let seq = Command::new(almide()).current_dir(dir.path()).env("ALMIDE_FAN_SEQUENTIAL", "1").args(["build", "main.almd", "--target", "wasm", "--host", "js", "-o", "seq.wasm"]).output().unwrap();
    assert!(seq.status.success(), "{}", String::from_utf8_lossy(&seq.stderr));
    assert!(fan_imports(&std::fs::read(dir.path().join("seq.wasm")).unwrap()).is_empty());
    assert!(!std::fs::read_to_string(dir.path().join("seq.js")).unwrap().contains("fanImports"));
    let (ok, stderr) = build(dir.path(), FAN_PROGRAM, &["--target", "wasm", "-o", "plain.wasm"]);
    assert!(ok, "{stderr}");
    assert!(fan_imports(&std::fs::read(dir.path().join("plain.wasm")).unwrap()).is_empty());
}

/// #3383: the protocol's import module belongs to the glue. It is in the
/// namespace the hosts keep for the compiler's own calls (`almide:…`), so an
/// extern that names it is refused when the program is checked (E085,
/// `tests/host_import_authority_test.rs`) and no module is written. The
/// glue's own refusal (`js_host_fan::object_js`) stays behind the checker's.
#[test]
fn an_extern_on_the_fan_protocol_module_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let src = "@extern(wasm, \"almide:fan\", \"wait\")\nfn wait() -> Unit\n\nfn main() -> Unit = wait()\n";
    let (ok, stderr) = build(dir.path(), src, &["--target", "wasm", "--host", "js", "-o", "app.wasm"]);
    assert!(!ok && stderr.contains("error[E085]") && stderr.contains("imports `almide:fan.wait`"), "{stderr}");
    assert!(!dir.path().join("app.wasm").exists() && !dir.path().join("app.js").exists(), "a refused program left an artifact");
}

/// #4943: a pub fn named like a binding of the glue (`process`, `view`,
/// `memory`, ...) or a word JS reserves (`delete`, a `default` parameter, a
/// backticked `let`) is the glue's `$<name>` binding, exported under its own
/// name — no source name is ever a binding of the glue's scope. The typings
/// spell a reserved name through the same `$` binding and a reserved
/// parameter with a trailing `$`. Running it under node is `glue_names` in
/// `spec/wasm_host_js`.
#[test]
fn a_source_name_is_never_a_binding_of_the_glue() {
    let dir = tempfile::tempdir().unwrap();
    let src = "fn process(s: String) -> String = s\nfn view(x: Int) -> Int = x\nfn delete(default: Int, new: Int) -> Int = default - new\nfn `let`(class: String) -> String = class\nfn main() -> Unit = {}\n";
    let (ok, stderr) = build(dir.path(), src, &["--target", "wasm", "--host", "js", "-o", "app.wasm"]);
    assert!(ok, "{stderr}");
    let js = std::fs::read_to_string(dir.path().join("app.js")).unwrap();
    let dts = std::fs::read_to_string(dir.path().join("app.d.ts")).unwrap();
    // Each wrapper is `$<name>`; the only `function view(` is the glue's own
    // helper, declared once, and no source name gets a declaration.
    for name in ["process", "view", "delete", "let"] {
        assert!(js.contains(&format!("function ${name}($0")), "{js}");
        assert!(!js.contains(&format!("export function {name}(")), "{js}");
    }
    assert_eq!(js.matches("function view(").count(), 1, "{js}");
    assert!(!js.contains("function process(") && !js.contains("function delete(") && !js.contains("function let("), "{js}");
    assert!(js.contains("export { $process as process, $view as view, $delete as delete, $let as let };"), "{js}");
    // The glue's own reads stay its own: the node check names the global.
    assert!(js.contains("process.versions.node") && js.contains("function view() {"), "{js}");
    assert!(dts.contains("export function process(s: string): string;") && dts.contains("export function view(x: number): number;"), "{dts}");
    assert!(dts.contains("declare function $delete(default$: number, new$: number): number;\nexport { $delete as delete };"), "{dts}");
    assert!(dts.contains("declare function $let(class$: string): string;\nexport { $let as let };"), "{dts}");
}

/// #4943: a pub fn cannot take a name the glue itself exports — a module has
/// one export per name — so the build refuses it by name, listing the glue's
/// exports for THIS build: `run` is the glue's only with a `main`.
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
    // Without a main the glue has no `run`, so the pub fn takes the name.
    let (ok, stderr) = build(dir.path(), "fn run(x: Int) -> Int = x\n", &["--target", "wasm", "--host", "js", "-o", "app.wasm"]);
    assert!(ok, "{stderr}");
    let js = std::fs::read_to_string(dir.path().join("app.js")).unwrap();
    assert!(js.contains("export { $run as run };") && !js.contains("export function run("), "{js}");
}

/// #4943: `memory` is the module's own export (its linear memory, #3490),
/// so a pub fn of that name is not exported by the module and no wrapper can
/// reach it: refused by name, never a glue that silently lacks it.
#[test]
fn a_pub_fn_the_module_cannot_export_is_refused_by_name() {
    let dir = tempfile::tempdir().unwrap();
    let (ok, stderr) = build(dir.path(), "fn memory(x: Int) -> Int = x\nfn main() -> Unit = {}\n", &["--target", "wasm", "--host", "js", "-o", "app.wasm"]);
    assert!(!ok, "a pub fn `memory` must be refused:\n{stderr}");
    assert!(stderr.contains("--host js cannot export `memory`: the toolchain writes an export of that name into the module itself"), "{stderr}");
    assert!(stderr.contains("local fn memory") && stderr.contains("@export(wasm,"), "{stderr}");
    assert!(!dir.path().join("app.js").exists(), "a refused build writes no glue");
    // Declared under a name of its own, it is wrapped under that name.
    let (ok, stderr) = build(dir.path(), "@export(wasm, \"memory_of\")\nfn memory(x: Int) -> Int = x\nfn main() -> Unit = {}\n", &["--target", "wasm", "--host", "js", "-o", "app.wasm"]);
    assert!(ok, "{stderr}");
    let js = std::fs::read_to_string(dir.path().join("app.js")).unwrap();
    assert!(js.contains("export { $memory_of as memory_of };"), "{js}");
    // Without --host js the build is unchanged: the fn simply stays internal.
    let (ok, stderr) = build(dir.path(), "fn memory(x: Int) -> Int = x\nfn main() -> Unit = {}\n", &["--target", "wasm", "-o", "plain.wasm"]);
    assert!(ok, "{stderr}");
}

const TOP_LETS: &str = "let SIZE = 2048\nlet TABLE = [1, 2, 3]\n\npub fn size() -> Int = SIZE\n\npub fn third() -> Int = list.get(TABLE, 2) ?? -1\n\npub fn room() -> Int = bytes.len(bytes.zeros(SIZE))\n";

#[test]
fn an_export_reads_the_module_level_lets_before_run_and_in_a_module_with_no_main() {
    for (what, src) in [("with main", format!("{TOP_LETS}\nfn main() -> Unit = println(\"${{size()}} ${{third()}} ${{room()}}\")\n")), ("with no main", TOP_LETS.to_string())] {
        let dir = tempfile::tempdir().unwrap();
        let (ok, stderr) = build(dir.path(), &src, &["--target", "wasm", "--host", "js", "-o", "lib.wasm"]);
        assert!(ok, "{what}: {stderr}");
        let wasm = std::fs::read(dir.path().join("lib.wasm")).unwrap();
        let mut exports: Vec<String> = Vec::new();
        for payload in wasmparser::Parser::new(0).parse_all(&wasm) {
            if let wasmparser::Payload::ExportSection(r) = payload.unwrap() {
                exports.extend(r.into_iter().map(|e| e.unwrap().name.to_string()));
            }
        }
        assert!(exports.iter().any(|e| e == "__almide_init"), "{what}: no initializer export: {exports:?}");
        if Command::new("node").arg("--version").output().is_err() {
            continue;
        }
        std::fs::write(
            dir.path().join("run.mjs"),
            "import { pathToFileURL } from \"node:url\";\nconst m = await import(pathToFileURL(process.argv[2]).href);\nawait m.init();\nconsole.log(m.size(), m.third(), m.room());\nconsole.log(m.size(), m.third(), m.room());\n",
        )
        .unwrap();
        let run = Command::new("node").current_dir(dir.path()).args(["run.mjs", "lib.js"]).output().unwrap();
        assert!(run.status.success(), "{what}: {}", String::from_utf8_lossy(&run.stderr));
        assert_eq!(String::from_utf8_lossy(&run.stdout), "2048 3 2048\n2048 3 2048\n", "{what}");
    }
}
