
#[test]
fn wasm_reassign_concat_capture_through_closure() {
    assert_cross_target_effect_main(
        "effect fn main() -> Unit = {\n\
         \x20 var xs: List[Int] = [0]\n\
         \x20 let app = () => { xs = xs + [list.len(xs)] }\n\
         \x20 app()\n\
         \x20 app()\n\
         \x20 app()\n\
         \x20 println(int.to_string(list.len(xs)))\n\
         }\n",
    );
}

#[test]
fn wasm_module_global_list_mutated_through_closure() {
    assert_cross_target_effect_main(
        "var g: List[Int] = []\n\
         effect fn main() -> Unit = {\n\
         \x20 let f = () => { list.push(g, 7) }\n\
         \x20 f()\n\
         \x20 f()\n\
         \x20 println(int.to_string(list.len(g)))\n\
         }\n",
    );
}

#[test]
fn wasm_module_global_map_mutated_through_closure() {
    assert_cross_target_effect_main(
        "var g: Map[String, Int] = map.new()\n\
         effect fn main() -> Unit = {\n\
         \x20 let f = () => { g[\"a\"] = 1 }\n\
         \x20 let h = () => { g[\"b\"] = 2 }\n\
         \x20 f()\n\
         \x20 h()\n\
         \x20 println(int.to_string(map.len(g)))\n\
         }\n",
    );
}

#[test]
fn wasm_closure_selected_by_if_branch() {
    assert_cross_target_effect_main(
        "effect fn main() -> Unit = {\n\
         \x20 var acc: List[Int] = []\n\
         \x20 let f = if true then (() => { list.push(acc, 1) }) else (() => { list.push(acc, 2) })\n\
         \x20 f()\n\
         \x20 f()\n\
         \x20 println(int.to_string(list.len(acc)))\n\
         }\n",
    );
}

#[test]
fn wasm_closure_selected_by_match_arm() {
    assert_cross_target_effect_main(
        "effect fn main() -> Unit = {\n\
         \x20 var acc: List[Int] = []\n\
         \x20 let k = 1\n\
         \x20 let f = match k { 1 => (() => { list.push(acc, 10) }), _ => (() => { list.push(acc, 20) }) }\n\
         \x20 f()\n\
         \x20 println(int.to_string(list.len(acc)))\n\
         }\n",
    );
}

#[test]
fn wasm_closure_in_map_from_list() {
    assert_cross_target_effect_main(
        "effect fn main() -> Unit = {\n\
         \x20 var acc: List[Int] = []\n\
         \x20 let m: Map[String, () -> Unit] = map.from_list([(\"a\", () => { list.push(acc, 1) })])\n\
         \x20 let f = map.get(m, \"a\") ?? (() => {})\n\
         \x20 f()\n\
         \x20 println(int.to_string(list.len(acc)))\n\
         }\n",
    );
}

#[test]
fn wasm_closure_pushed_into_list_fn() {
    assert_cross_target_effect_main(
        "effect fn main() -> Unit = {\n\
         \x20 var acc: List[Int] = []\n\
         \x20 var fs: List[() -> Unit] = []\n\
         \x20 list.push(fs, () => { list.push(acc, 1) })\n\
         \x20 let f = fs[0]\n\
         \x20 f()\n\
         \x20 println(int.to_string(list.len(acc)))\n\
         }\n",
    );
}

#[test]
fn wasm_closure_list_in_record_field() {
    assert_cross_target_effect_main(
        "effect fn main() -> Unit = {\n\
         \x20 var acc: List[Int] = []\n\
         \x20 let r = { fs: [() => { list.push(acc, 1) }, () => { list.push(acc, 2) }] }\n\
         \x20 (r.fs[0])()\n\
         \x20 (r.fs[1])()\n\
         \x20 (r.fs[0])()\n\
         \x20 println(int.to_string(list.len(acc)))\n\
         }\n",
    );
}

#[test]
fn wasm_bytes_set_at_shared_through_closure() {
    // Two closures sharing a buffer one of them writes: refused (E132, #5509).
    assert_refused(
        "effect fn main() -> Unit = {\n\
         \x20 var b = bytes.thaw(bytes.from_list([1, 1, 1]))\n\
         \x20 let writer = () => { bytes.put_int(b, 0, 99, U8); bytes.get(b, 0) ?? -1 }\n\
         \x20 let reader = () => { bytes.get(b, 0) ?? -1 }\n\
         \x20 println(int.to_string(reader()))\n\
         \x20 println(int.to_string(writer()))\n\
         \x20 println(int.to_string(reader()))\n\
         }\n",
        "E132",
    );
}

#[test]
fn wasm_closure_as_variant_payload() {
    assert_cross_target_effect_main(
        "type Action = Run(() -> Unit) | Noop\n\
         effect fn main() -> Unit = {\n\
         \x20 var acc: List[Int] = []\n\
         \x20 let a = Run(() => { list.push(acc, 1) })\n\
         \x20 match a { Run(f) => f(), Noop => {} }\n\
         \x20 let b: Action = Noop\n\
         \x20 match b { Run(f) => f(), Noop => { list.push(acc, 9) } }\n\
         \x20 println(int.to_string(list.len(acc)))\n\
         }\n",
    );
}

#[test]
fn wasm_closure_with_fn_typed_param() {
    assert_cross_target_effect_main(
        "effect fn main() -> Unit = {\n\
         \x20 let run3 = (g: () -> Unit) => { g(); g(); g() }\n\
         \x20 var p = 0\n\
         \x20 run3(() => { p = p + 10 })\n\
         \x20 println(\"p=\" + int.to_string(p))\n\
         }\n",
    );
}

#[test]
fn wasm_global_named_rust_keyword() {
    assert_cross_target_effect_main(
        "var box: List[Int] = []\n\
         effect fn main() -> Unit = {\n\
         \x20 let r = { run: () => { list.push(box, 42) } }\n\
         \x20 r.run()\n\
         \x20 r.run()\n\
         \x20 r.run()\n\
         \x20 println(int.to_string(list.len(box)))\n\
         }\n",
    );
}

#[test]
fn wasm_global_name_collides_with_stdlib_param() {
    assert_cross_target_effect_main(
        "var n: Int = 0\n\
         var xs: List[Int] = []\n\
         var s: String = \"\"\n\
         effect fn main() -> Unit = {\n\
         \x20 let step = () => { n = n + 1; list.push(xs, n); s = s + \"x\" }\n\
         \x20 step(); step(); step()\n\
         \x20 println(int.to_string(n))\n\
         \x20 println(int.to_string(list.len(xs)))\n\
         \x20 println(int.to_string(string.len(s)))\n\
         }\n",
    );
}

#[test]
fn wasm_closure_called_as_hof_lambda_param() {
    assert_cross_target_effect_main(
        "effect fn main() -> Unit = {\n\
         \x20 let fns: List[(Int) -> Int] = [(x) => x + 1, (x) => x * 2, (x) => x - 3]\n\
         \x20 println(int.to_string(fns[0](10)))\n\
         \x20 let total = list.fold(fns, 0, (acc, f) => acc + f(100))\n\
         \x20 println(int.to_string(total))\n\
         }\n",
    );
}

#[test]
fn wasm_variant_payload_parametered_closure() {
    assert_cross_target_effect_main(
        "type Node = Leaf(Int) | Thunk((Int) -> Int)\n\
         effect fn main() -> Unit = {\n\
         \x20 let n = Thunk((x) => x * x)\n\
         \x20 let r = match n { Leaf(v) => v, Thunk(f) => f(9) }\n\
         \x20 println(int.to_string(r))\n\
         }\n",
    );
}

#[test]
fn wasm_record_field_list_of_closures() {
    assert_cross_target_effect_main(
        "effect fn main() -> Unit = {\n\
         \x20 let r = { stages: [(x) => x + 2, (x) => x * 3], extra: 0 }\n\
         \x20 println(int.to_string((r.stages[1])(10)))\n\
         \x20 println(int.to_string(list.len(r.stages)))\n\
         }\n",
    );
}

#[test]
fn wasm_closure_returning_closure_in_list() {
    assert_cross_target_effect_main(
        "effect fn main() -> Unit = {\n\
         \x20 let factories: List[(Int) -> (Int) -> Int] = [(n) => (x) => x + n, (n) => (x) => x * n]\n\
         \x20 let make_add = factories[0]\n\
         \x20 let make_mul = factories[1]\n\
         \x20 println(int.to_string((make_add(10))(5)))\n\
         \x20 println(int.to_string((make_mul(3))(4)))\n\
         }\n",
    );
}

#[test]
fn wasm_closure_map_from_hof_then_coalesce() {
    assert_cross_target_effect_main(
        "effect fn main() -> Unit = {\n\
         \x20 let names = [\"x\", \"z\"]\n\
         \x20 let greeters: Map[String, () -> String] = map.from_list(list.map(names, (nm) => (nm, () => \"hi-\" + nm)))\n\
         \x20 let gx = greeters[\"x\"] ?? (() => \"?\")\n\
         \x20 println(gx())\n\
         }\n",
    );
}

#[test]
fn wasm_closure_map_set_then_coalesce() {
    assert_cross_target_effect_main(
        "effect fn main() -> Unit = {\n\
         \x20 var m: Map[String, (Int) -> Int] = map.new()\n\
         \x20 m = map.set(m, \"add\", (x) => x + 1)\n\
         \x20 m = map.set(m, \"neg\", (x) => 0 - x)\n\
         \x20 let fa = map.get(m, \"add\") ?? ((x) => x)\n\
         \x20 let fn_ = map.get(m, \"neg\") ?? ((x) => x)\n\
         \x20 println(int.to_string(fa(10)))\n\
         \x20 println(int.to_string(fn_(7)))\n\
         }\n",
    );
}

#[test]
fn unhandled_main_error_terminates_consistently() {
    if Command::new(almide_bin()).arg("--version").output().is_err() { return; }
    let src = "effect fn boom() -> Result[Int, String] = err(\"kaboom\")\n\
               effect fn main() -> Unit = {\n\
               \x20 let v = boom()!\n\
               \x20 println(int.to_string(v))\n\
               }\n";
    let (rc, _, rerr) = run_native_capture(src);
    assert_ne!(rc, 0, "native must exit non-zero on an unhandled error");
    assert_eq!(rerr, "Error: kaboom", "native stderr (Display, no Debug quotes)");
    if let Some((wc, _, werr)) = run_wasm_capture(src) {
        assert_ne!(wc, 0, "wasm must exit non-zero on an unhandled error");
        assert_eq!(rc, wc, "exit codes must match cross-target");
        assert_eq!(rerr, werr, "stderr must match cross-target byte-for-byte");
    }
}

#[test]
fn successful_main_exits_zero_both_targets() {
    if Command::new(almide_bin()).arg("--version").output().is_err() { return; }
    let src = "effect fn good() -> Result[Int, String] = ok(7)\n\
               effect fn main() -> Unit = {\n\
               \x20 let v = good()!\n\
               \x20 println(int.to_string(v))\n\
               }\n";
    let (rc, rout, _) = run_native_capture(src);
    assert_eq!(rc, 0);
    assert_eq!(rout, "7");
    if let Some((wc, wout, _)) = run_wasm_capture(src) {
        assert_eq!(wc, 0, "an Ok main must exit 0 on wasm");
        assert_eq!(wout, "7");
    }
}

#[test]
fn dead_local_native_only_intrinsic_does_not_break_wasm_build() {
    let bin = almide_bin();
    if Command::new(&bin).arg("--version").output().is_err() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("dead.almd");
    std::fs::write(
        &src,
        "import net\n\nlocal effect fn dead(h: String) -> Int = list.len(net.lookup_host(h)!)\n\
         fn main() -> Unit = println(\"ok\")\n",
    )
    .unwrap();
    let out_wasm = dir.path().join("dead.wasm");
    let r = Command::new(&bin)
        .args([
            "build",
            src.to_str().unwrap(),
            "--target",
            "wasm",
            "-o",
            out_wasm.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        r.status.success() && out_wasm.exists(),
        "WASM build of a program with a dead native-only intrinsic should succeed (#644).\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&r.stdout),
        String::from_utf8_lossy(&r.stderr)
    );
}

const PREOPEN_PROBE_SRC: &str = "import fs\n\
     import env\n\
     \n\
     effect fn main() -> Unit = {\n\
     \x20 let p = env.args()[0]\n\
     \x20 match fs.write_text(p, \"PREOPEN-MULTI\") {\n\
     \x20   ok(_) => println(\"write=OK\"),\n\
     \x20   err(e) => println(\"write=ERR[\" + e + \"]\"),\n\
     \x20 }\n\
     \x20 println(if fs.exists(p) then \"exists=yes\" else \"exists=no\")\n\
     \x20 match fs.read_text(p) {\n\
     \x20   ok(s) => println(\"read=\" + s),\n\
     \x20   err(e) => println(\"read=ERR[\" + e + \"]\"),\n\
     \x20 }\n\
     }\n";

fn build_preopen_probe(dir: &Path) -> Option<std::path::PathBuf> {
    if Command::new(almide_bin()).arg("--version").output().is_err() {
        return None;
    }
    if Command::new("wasmtime").arg("--version").output().is_err() {
        return None;
    }
    let src_path = dir.join("preopen_probe.almd");
    let wasm_path = dir.join("preopen_probe.wasm");
    std::fs::write(&src_path, PREOPEN_PROBE_SRC).unwrap();
    let build = Command::new(almide_bin())
        .args([
            "build",
            src_path.to_str().unwrap(),
            "--target",
            "wasm",
            "-o",
            wasm_path.to_str().unwrap(),
        ])
        .output()
        .expect("failed to build the preopen probe");
    assert!(
        build.status.success(),
        "preopen probe wasm build failed:\n{}",
        String::from_utf8_lossy(&build.stderr)
    );
    Some(wasm_path)
}

fn run_with_preopens(wasm: &Path, dirs: &[String], guest_path: &str) -> String {
    let mut cmd = Command::new("wasmtime");
    for d in dirs {
        cmd.arg(format!("--dir={d}"));
    }
    let out = cmd
        .arg(wasm.to_str().unwrap())
        .arg(guest_path)
        .output()
        .expect("failed to run wasmtime");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[test]
fn wasm_multi_preopen_resolves_to_the_right_root() {
    let dir = tempfile::tempdir().unwrap();
    let Some(wasm) = build_preopen_probe(dir.path()) else { return };
    let sandbox = std::fs::canonicalize(dir.path()).unwrap();
    let first = sandbox.join("first");
    let second = sandbox.join("second");
    std::fs::create_dir_all(&first).unwrap();
    std::fs::create_dir_all(&second).unwrap();

    let target_b = second.join("b.txt");
    let out = run_with_preopens(
        &wasm,
        &[first.to_str().unwrap().to_string(), "/".to_string()],
        target_b.to_str().unwrap(),
    );
    assert_eq!(
        out, "write=OK\nexists=yes\nread=PREOPEN-MULTI",
        "with two preopens the guest must resolve an absolute path against the \
         `/` preopen (fd 4 here), not against whichever directory happens to be fd 3"
    );
    assert!(
        target_b.exists(),
        "the bytes must land at the host path the guest asked for ({})",
        target_b.display()
    );

    let target_c = second.join("c.txt");
    let stripped = target_c.to_str().unwrap().trim_start_matches('/');
    let decoy = first.join(stripped);
    std::fs::create_dir_all(decoy.parent().unwrap()).unwrap();
    let out = run_with_preopens(
        &wasm,
        &[first.to_str().unwrap().to_string(), "/".to_string()],
        target_c.to_str().unwrap(),
    );
    assert_eq!(out, "write=OK\nexists=yes\nread=PREOPEN-MULTI");
    assert!(
        target_c.exists(),
        "the bytes must land at {} — the path the guest actually named",
        target_c.display()
    );
    assert!(
        !decoy.exists(),
        "SILENT WRONG FILE: the write landed at {} instead of the requested {}",
        decoy.display(),
        target_c.display()
    );

    let target_a = second.join("a.txt");
    let out = run_with_preopens(&wasm, &["/".to_string()], target_a.to_str().unwrap());
    assert_eq!(out, "write=OK\nexists=yes\nread=PREOPEN-MULTI");
    assert!(target_a.exists());
}

#[test]
fn wasm_mapped_preopen_matches_the_guest_prefix() {
    let dir = tempfile::tempdir().unwrap();
    let Some(wasm) = build_preopen_probe(dir.path()) else { return };
    let sandbox = std::fs::canonicalize(dir.path()).unwrap();
    let cwd = sandbox.join("cwd");
    let tmpmap = sandbox.join("tmpmap");
    std::fs::create_dir_all(&cwd).unwrap();
    std::fs::create_dir_all(&tmpmap).unwrap();

    let out = run_with_preopens(
        &wasm,
        &[
            cwd.to_str().unwrap().to_string(),
            format!("{}::/tmp", tmpmap.to_str().unwrap()),
        ],
        "/tmp/mapped.txt",
    );
    assert_eq!(
        out, "write=OK\nexists=yes\nread=PREOPEN-MULTI",
        "`/tmp/...` must resolve against the preopen NAMED `/tmp`, whatever fd it got"
    );
    assert!(
        tmpmap.join("mapped.txt").exists(),
        "the bytes must land inside the directory mapped at /tmp"
    );
    assert!(
        !cwd.join("tmp").exists(),
        "nothing may be created under the fd-3 preopen: the path named /tmp, not ./tmp"
    );
}

#[test]
fn wasm_preopen_prefix_match_stops_at_a_component_boundary() {
    let dir = tempfile::tempdir().unwrap();
    let Some(wasm) = build_preopen_probe(dir.path()) else { return };
    let sandbox = std::fs::canonicalize(dir.path()).unwrap();
    let pre = sandbox.join("pre");
    let prefix = sandbox.join("prefix");
    std::fs::create_dir_all(&pre).unwrap();
    std::fs::create_dir_all(&prefix).unwrap();

    let target = prefix.join("f.txt");
    let out = run_with_preopens(
        &wasm,
        &[pre.to_str().unwrap().to_string(), "/".to_string()],
        target.to_str().unwrap(),
    );
    assert_eq!(out, "write=OK\nexists=yes\nread=PREOPEN-MULTI");
    assert!(target.exists(), "the bytes must land at {}", target.display());
    assert!(
        std::fs::read_dir(&pre).unwrap().next().is_none(),
        "the `<sandbox>/pre` preopen must not claim `<sandbox>/prefix/...`"
    );
}
