fn assert_cross_target_project(files: &[(&str, &str)]) {
    let bin = almide_bin();
    if Command::new(&bin).arg("--version").output().is_err() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    for (rel, content) in files {
        let p = dir.path().join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, content).unwrap();
    }

    let r = Command::new(&bin)
        .current_dir(dir.path())
        .args(["run", "main.almd"])
        .output()
        .expect("native run");
    assert!(
        r.status.success(),
        "native compile/run failed:\n{}",
        String::from_utf8_lossy(&r.stderr)
    );
    let rust_out = String::from_utf8_lossy(&r.stdout).trim().to_string();

    let b = Command::new(&bin)
        .current_dir(dir.path())
        .args(["build", "main.almd", "--target", "wasm", "-o", "out.wasm"])
        .output()
        .expect("wasm build");
    assert!(
        b.status.success(),
        "wasm build failed:\n{}",
        String::from_utf8_lossy(&b.stderr)
    );
    let w = match Command::new("wasmtime")
        .current_dir(dir.path())
        .arg("--dir=/")
        .arg("-S")
        .arg("inherit-env=y")
        .arg("out.wasm")
        .output()
    {
        Ok(o) => o,
        Err(_) => return,
    };
    assert!(
        w.status.success(),
        "wasm execution failed (invalid module?):\n{}",
        String::from_utf8_lossy(&w.stderr)
    );
    let wasm_out = String::from_utf8_lossy(&w.stdout).trim().to_string();

    assert_eq!(
        rust_out, wasm_out,
        "\ncross-module closure mismatch!\nRust: {:?}\nWASM: {:?}",
        rust_out, wasm_out
    );
}

const CROSS_PKG_TOML: &str = "[package]\nname = \"clostest\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO.stdout\"]\n";
const CROSS_PKG_LIB: &str = "pub fn neg() -> (Int) -> Int = (n) => 0 - n\n";

#[test]
fn wasm_cross_module_returned_non_capturing_lambda() {
    assert_cross_target_project(&[
        ("almide.toml", CROSS_PKG_TOML),
        ("src/lib.almd", CROSS_PKG_LIB),
        (
            "main.almd",
            "import self.lib\n\
             fn apply(f: (Int) -> Int, x: Int) -> Int = f(x)\n\
             fn add() -> (Int) -> Int = (n) => n + 1000\n\
             fn main() -> Unit = {\n\
             \x20 println(int.to_string(apply(add(), 5)))\n\
             \x20 println(int.to_string(apply(lib.neg(), 5)))\n\
             }\n",
        ),
    ]);
}

#[test]
fn wasm_cross_module_lambda_without_local_decoy() {
    assert_cross_target_project(&[
        ("almide.toml", CROSS_PKG_TOML),
        ("src/lib.almd", CROSS_PKG_LIB),
        (
            "main.almd",
            "import self.lib\n\
             fn apply(f: (Int) -> Int, x: Int) -> Int = f(x)\n\
             fn main() -> Unit = {\n\
             \x20 println(int.to_string(apply(lib.neg(), 5)))\n\
             }\n",
        ),
    ]);
}

const MOD_PKG_TOML: &str = "[package]\nname = \"modtest\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO.stdout\"]\n";

#[test]
fn wasm_cross_module_producer_side_variant_ctor() {
    assert_cross_target_project(&[
        ("almide.toml", MOD_PKG_TOML),
        (
            "src/shape.almd",
            "type Shape = Circle(Int) | Square(Int)\n\
             fn make_circle(r: Int) -> Shape = Circle(r)\n\
             fn area(s: Shape) -> Int = match s {\n\
             \x20 Circle(r) => r * r * 3,\n\
             \x20 Square(w) => w * w,\n\
             }\n",
        ),
        (
            "main.almd",
            "import self.shape\n\
             fn main() -> Unit = {\n\
             \x20 let c = shape.make_circle(4)\n\
             \x20 println(int.to_string(shape.area(c)))\n\
             }\n",
        ),
    ]);
}

#[test]
fn wasm_cross_module_self_named_record_case_ctor() {
    assert_cross_target_project(&[
        ("almide.toml", MOD_PKG_TOML),
        (
            "src/shape.almd",
            "type Opt = | Opt { n: Int, s: String } | Empty\n\
             type Cfg = { k: Int }\n\
             fn mk(n: Int) -> Opt = Opt { n: n, s: \"m\" }\n\
             fn empty() -> Opt = Empty\n\
             fn cfg(k: Int) -> Cfg = Cfg { k: k }\n",
        ),
        (
            "main.almd",
            "import self.shape\n\
             fn main() -> Unit = {\n\
             \x20 let o = shape.mk(4)\n\
             \x20 println(\"${o} ${shape.empty()} ${o == shape.mk(4)} ${o == shape.empty()}\")\n\
             \x20 println(\"${shape.cfg(2)}\")\n\
             }\n",
        ),
    ]);
}

#[test]
fn wasm_cross_module_global_init_order_direct() {
    assert_cross_target_project(&[
        ("almide.toml", MOD_PKG_TOML),
        ("src/cfg.almd", "let APP_NAME = \"modg\"\n"),
        (
            "main.almd",
            "import self.cfg\n\
             let GREETING = cfg.APP_NAME\n\
             fn main() -> Unit = {\n\
             \x20 println(GREETING)\n\
             }\n",
        ),
    ]);
}

#[test]
fn wasm_cross_module_global_init_order_through_call() {
    assert_cross_target_project(&[
        ("almide.toml", MOD_PKG_TOML),
        (
            "src/cfg.almd",
            "let APP_NAME = \"modg\"\n\
             let ITEMS = [10, 20, 30]\n\
             fn banner() -> String = \"${APP_NAME} ok\"\n",
        ),
        (
            "main.almd",
            "import self.cfg\n\
             let BANNER = cfg.banner()\n\
             let FIRST = list.len(cfg.ITEMS)\n\
             fn main() -> Unit = {\n\
             \x20 println(BANNER)\n\
             \x20 println(int.to_string(FIRST))\n\
             }\n",
        ),
    ]);
}

#[test]
fn wasm_cross_module_same_name_type_top_let() {
    assert_cross_target_project(&[
        ("almide.toml", MOD_PKG_TOML),
        (
            "src/a.almd",
            "let FIRST: Step = Step { n: 5 }\n\
             fn one() -> Step = Step { n: 1 }\n\
             type Step = { n: Int }\n",
        ),
        (
            "src/b.almd",
            "type Step = { name: String }\n\
             let STEPS: List[Step] = [Step { name: \"x\" }, Step { name: \"yy\" }]\n\
             let PAIR: (Step, Int) = (Step { name: \"p\" }, 9)\n\
             fn names() -> String = STEPS |> list.map((s) => s.name) |> list.join(\",\")\n",
        ),
        (
            "main.almd",
            "import self.a\n\
             import self.b\n\
             fn main() -> Unit = {\n\
             \x20 println(int.to_string(a.one().n))\n\
             \x20 println(int.to_string(a.FIRST.n))\n\
             \x20 println(int.to_string(list.len(b.STEPS)))\n\
             \x20 println(b.names())\n\
             \x20 println(b.PAIR.0.name)\n\
             }\n",
        ),
    ]);
}

fn assert_cross_target_effect_main(source: &str) {
    let bin = almide_bin();
    if Command::new(&bin).arg("--version").output().is_err() { return; }
    if Command::new("node").arg("--version").output().is_err() { return; }

    let rust_out = run_rust(source);
    let wasm_out = run_wasm(source);
    let rust_lines: Vec<&str> = rust_out.lines().collect();
    let wasm_lines: Vec<&str> = wasm_out.lines().collect();
    assert!(
        wasm_lines.len() >= rust_lines.len(),
        "\nWASM produced fewer lines than Rust (output dropped)!\nRust: {:?}\nWASM: {:?}\nSource:\n{}",
        rust_out, wasm_out, source
    );
    assert_eq!(
        rust_lines.as_slice(),
        &wasm_lines[..rust_lines.len()],
        "\nCross-target mismatch (effect main)!\nRust: {:?}\nWASM: {:?}\nSource:\n{}",
        rust_out, wasm_out, source
    );
}

#[test]
fn wasm_effect_fn_returns_closure_auto_try_binding() {
    assert_cross_target_effect_main(
        "effect fn make_adder_e(n: Int) -> (Int) -> Int = (x) => x + n\n\
         effect fn main() -> Unit = {\n\
         \x20 let add5 = make_adder_e(5)!\n\
         \x20 println(int.to_string(add5(10)))\n\
         }\n",
    );
}

#[test]
fn wasm_effect_fn_returns_closure_used_twice() {
    assert_cross_target_effect_main(
        "effect fn make_adder_e(n: Int) -> (Int) -> Int = (x) => x + n\n\
         effect fn main() -> Unit = {\n\
         \x20 let add = make_adder_e(100)!\n\
         \x20 println(int.to_string(add(1) + add(2)))\n\
         }\n",
    );
}

#[test]
fn rust_process_exec_forwards_bound_list() {
    if std::process::Command::new(almide_bin()).arg("--version").output().is_err() { return; }
    let out = run_rust(
        "import process\n\
         effect fn run(cmd: String, a: List[String]) -> String =\n\
         \x20 match process.exec(cmd, a) {\n\
         \x20   ok(o) => o,\n\
         \x20   err(_) => \"\",\n\
         \x20 }\n\
         effect fn main() -> Unit = {\n\
         \x20 let out = run(\"echo\", [\"hello\"])!\n\
         \x20 println(out)\n\
         }\n",
    );
    assert_eq!(out, "hello");
}

#[test]
fn wasm_non_copy_mutable_capture_through_closure() {
    assert_cross_target_effect_main(
        "effect fn main() -> Unit = {\n\
         \x20 var acc: List[Int] = []\n\
         \x20 let inner = () => { list.push(acc, 1) }\n\
         \x20 inner()\n\
         \x20 inner()\n\
         \x20 println(int.to_string(list.len(acc)))\n\
         }\n",
    );
}

#[test]
fn wasm_nested_non_copy_mutable_capture() {
    assert_cross_target_effect_main(
        "effect fn main() -> Unit = {\n\
         \x20 let outer = () => {\n\
         \x20   var acc: List[Int] = []\n\
         \x20   let inner = () => { list.push(acc, 1) }\n\
         \x20   inner()\n\
         \x20   inner()\n\
         \x20   inner()\n\
         \x20   list.len(acc)\n\
         \x20 }\n\
         \x20 println(int.to_string(outer()))\n\
         }\n",
    );
}

#[test]
fn wasm_sibling_closures_share_mutable_capture() {
    assert_cross_target_effect_main(
        "effect fn main() -> Unit = {\n\
         \x20 var xs: List[Int] = [7, 8, 9]\n\
         \x20 let wipe = () => { list.clear(xs) }\n\
         \x20 let size = () => { list.len(xs) }\n\
         \x20 wipe()\n\
         \x20 println(int.to_string(size()))\n\
         }\n",
    );
}

#[test]
fn wasm_reader_closure_observes_writer_closure() {
    assert_cross_target_effect_main(
        "effect fn main() -> Unit = {\n\
         \x20 var xs: List[Int] = [5, 6, 7, 8]\n\
         \x20 let drain = () => { list.pop(xs) }\n\
         \x20 let report = () => { list.len(xs) }\n\
         \x20 drain()\n\
         \x20 drain()\n\
         \x20 drain()\n\
         \x20 println(int.to_string(report()))\n\
         }\n",
    );
}

#[test]
fn wasm_bytes_mutable_capture_through_closure() {
    // A closure that writes the bytes it captures would keep a second name for
    // a block written in place: Bytes 2.0 (#5509) refuses the capture (E132).
    assert_refused(
        "effect fn main() -> Unit = {\n\
         \x20 var buf = bytes.buf(0)\n\
         \x20 let f = () => { bytes.push(buf, 65) }\n\
         \x20 f()\n\
         \x20 f()\n\
         \x20 println(int.to_string(bytes.len(buf)))\n\
         }\n",
        "E132",
    );
}

#[test]
fn wasm_string_push_clear_in_place() {
    assert_cross_target_effect_main(
        "effect fn main() -> Unit = {\n\
         \x20 var s: String = \"\"\n\
         \x20 let f = () => { string.push(s, \"ab\") }\n\
         \x20 f()\n\
         \x20 f()\n\
         \x20 println(int.to_string(string.len(s)))\n\
         }\n",
    );
}

#[test]
fn wasm_closure_stored_in_tuple() {
    assert_cross_target_effect_main(
        "effect fn main() -> Unit = {\n\
         \x20 var acc: List[Int] = []\n\
         \x20 let pair = (() => { list.push(acc, 1) }, 0)\n\
         \x20 let (g, _) = pair\n\
         \x20 g()\n\
         \x20 g()\n\
         \x20 println(int.to_string(list.len(acc)))\n\
         }\n",
    );
}

#[test]
fn wasm_call_closure_through_list_index() {
    assert_cross_target_effect_main(
        "effect fn main() -> Unit = {\n\
         \x20 var acc: List[Int] = []\n\
         \x20 let fs = [() => { list.push(acc, 1) }]\n\
         \x20 fs[0]()\n\
         \x20 fs[0]()\n\
         \x20 println(int.to_string(list.len(acc)))\n\
         }\n",
    );
}

#[test]
fn wasm_closure_in_anonymous_record() {
    assert_cross_target_effect_main(
        "effect fn main() -> Unit = {\n\
         \x20 var acc: List[Int] = []\n\
         \x20 let r = { run: () => { list.push(acc, 1) } }\n\
         \x20 r.run()\n\
         \x20 r.run()\n\
         \x20 println(int.to_string(list.len(acc)))\n\
         }\n",
    );
}

#[test]
fn wasm_indexassign_noncopy_element_through_closure() {
    assert_cross_target_effect_main(
        "effect fn main() -> Unit = {\n\
         \x20 var xs: List[String] = [\"a\", \"b\"]\n\
         \x20 let f = () => { xs[0] = xs[0] + \"!\" }\n\
         \x20 f()\n\
         \x20 f()\n\
         \x20 println(xs[0])\n\
         }\n",
    );
}

#[test]
fn wasm_write_only_captures_through_closure() {
    assert_cross_target_effect_main(
        "type P = { name: String, n: Int }\n\
         effect fn main() -> Unit = {\n\
         \x20 var n = 0\n\
         \x20 let f = () => { n = 5 }\n\
         \x20 f()\n\
         \x20 println(int.to_string(n))\n\
         \x20 var ps: List[P] = [{ name: \"x\", n: 1 }, { name: \"y\", n: 2 }]\n\
         \x20 let keep = ps\n\
         \x20 let set = (i: Int, s: String) => { ps[i] = { name: s, n: i } }\n\
         \x20 for i in 0..<10 { set(i % 2, \"z${i}\") }\n\
         \x20 println(ps[0].name + ps[1].name + keep[0].name)\n\
         \x20 var grid: List[List[Int]] = [[1, 2], [3, 4]]\n\
         \x20 let outer = () => {\n\
         \x20   let inner = () => { grid[1] = [9, 9, 9] }\n\
         \x20   inner()\n\
         \x20 }\n\
         \x20 outer()\n\
         \x20 println(int.to_string(list.len(grid[1])))\n\
         }\n",
    );
}

#[test]
fn wasm_closures_stored_in_map() {
    assert_cross_target_effect_main(
        "effect fn main() -> Unit = {\n\
         \x20 var acc: List[Int] = []\n\
         \x20 var m: Map[String, () -> Unit] = map.new()\n\
         \x20 m[\"a\"] = () => { list.push(acc, 1) }\n\
         \x20 m[\"b\"] = () => { list.push(acc, 1) }\n\
         \x20 let f = map.get(m, \"a\") ?? (() => {})\n\
         \x20 let h = map.get(m, \"b\") ?? (() => {})\n\
         \x20 f()\n\
         \x20 h()\n\
         \x20 println(int.to_string(list.len(acc)))\n\
         }\n",
    );
}

#[test]
fn wasm_typed_param_closure_capturing_mutable() {
    assert_cross_target_effect_main(
        "effect fn main() -> Unit = {\n\
         \x20 var m: Map[String, Int] = map.new()\n\
         \x20 let bump = (k: String) => {\n\
         \x20   let cur: Int = map.get(m, k) ?? 0\n\
         \x20   m[k] = cur + 1\n\
         \x20 }\n\
         \x20 for w in [\"a\", \"b\", \"a\", \"a\", \"b\"] { bump(w) }\n\
         \x20 println(int.to_string(map.get(m, \"a\") ?? -1))\n\
         \x20 println(int.to_string(map.get(m, \"b\") ?? -1))\n\
         \x20 println(int.to_string(map.len(m)))\n\
         }\n",
    );
}
