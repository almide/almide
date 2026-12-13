use std::sync::{Arc, Mutex};

fn run_small_stack(bytes: &[u8]) -> anyhow::Result<String> {
    wasmparser::validate(bytes)?;
    let mut cfg = wasmtime::Config::new();
    cfg.max_wasm_stack(64 * 1024);
    let engine = wasmtime::Engine::new(&cfg)?;
    let module = wasmtime::Module::new(&engine, bytes)?;
    let out = Arc::new(Mutex::new(String::new()));
    let out2 = out.clone();
    let mut store = wasmtime::Store::new(&engine, ());
    let mut linker = wasmtime::Linker::new(&engine);
    let mem_out = out2.clone();
    linker.func_wrap(
        "almide",
        "println",
        move |mut caller: wasmtime::Caller<'_, ()>, ptr: i32, len: i32| {
            let mem = caller
                .get_export("memory")
                .and_then(|e| e.into_memory())
                .expect("exported memory");
            let mut buf = vec![0u8; len as usize];
            mem.read(&caller, ptr as usize, &mut buf).expect("in-bounds read");
            let mut o = mem_out.lock().expect("lock");
            o.push_str(&String::from_utf8_lossy(&buf));
            o.push('\n');
        },
    )?;
    linker.func_wrap("almide", "eprintln", |_: wasmtime::Caller<'_, ()>, _: i32, _: i32| {})?;
    fn exit_host(_: wasmtime::Caller<'_, ()>, code: i32) -> wasmtime::Result<()> {
        Err(wasmtime::Error::msg(format!("almide.exit({code}) in a tail-call fixture")))
    }
    linker.func_wrap("almide", "exit", exit_host)?;
    linker.func_wrap(
        "almide",
        "fs_call",
        |_: wasmtime::Caller<'_, ()>, _: i32, _: i32, _: i32, _: i32, _: i32| -> i64 { 0 },
    )?;
    linker.func_wrap("almide", "host_read", |_: wasmtime::Caller<'_, ()>, _: i32| {})?;
    let instance = linker.instantiate(&mut store, &module)?;
    let main = instance.get_typed_func::<(), ()>(&mut store, "main")?;
    main.call(&mut store, ())?;
    let s = out.lock().expect("lock").clone();
    Ok(s)
}

#[test]
fn deep_tail_recursion_is_constant_stack() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("root");
    let rel = "spec/wasm_cross/ref_gleam_tail_deep.almd";
    let text = std::fs::read_to_string(almide_corpus::resolve(&root, rel)).expect("fixture");
    let ir = almide_spine::s5::lower_to_ir(rel, &text).expect("lowers");
    let bytes = almide_wasm::emit_program(&ir).expect("emits");
    let wasm_out = run_small_stack(&bytes).expect("must run in a tiny stack (return_call)");
    let interp = almide_spine::s5::run_file(rel, &text).expect("interp");
    assert_eq!(interp.exit, 0);
    assert_eq!(wasm_out, interp.stdout);
}

fn assert_constant_stack(name: &str, src: &str, want: &str) {
    let ir = almide_spine::s5::lower_to_ir(name, src).expect("lowers");
    let bytes = almide_wasm::emit_program(&ir).expect("emits");
    let wasm_out = run_small_stack(&bytes).unwrap_or_else(|e| panic!("{name}: must run in a tiny stack: {e:#}"));
    assert_eq!(wasm_out, want, "{name}: wasm");
}

#[test]
fn self_tail_call_forwarding_a_mut_param_is_constant_stack() {
    let src = r#"fn go(mut s: String, i: Int) -> String =
  if i == 0 then s
  else {
    string.push(s, "b")
    go(s, i - 1)
  }

effect fn main() -> Unit = {
  var s = string.repeat("a", 10)
  let r = go(s, 100000)
  println(int.to_string(string.len(r)))
  println(int.to_string(string.len(s)))
}
"#;
    assert_constant_stack("mut_tail_self.almd", src, "100010\n100010\n");
}

#[test]
fn mutual_tail_calls_forwarding_a_mut_param_are_constant_stack() {
    let src = r#"fn ping(mut xs: List[Int], i: Int) -> Int =
  if i == 0 then list.len(xs)
  else {
    list.push(xs, i)
    pong(xs, i - 1)
  }

fn pong(mut xs: List[Int], i: Int) -> Int =
  if i == 0 then list.len(xs) + 1000000
  else ping(xs, i - 1)

effect fn main() -> Unit = {
  var xs: List[Int] = []
  let n = ping(xs, 100000)
  println(int.to_string(n))
  println(int.to_string(list.len(xs)))
}
"#;
    assert_constant_stack("mut_tail_mutual.almd", src, "50000\n50000\n");
}

#[test]
fn effect_self_tail_call_forwarding_a_mut_param_is_constant_stack() {
    let src = r#"effect fn go(mut s: String, i: Int) -> String = {
  if i == 0 then s
  else {
    string.push(s, "b")
    go(s, i - 1)!
  }
}

effect fn main() -> Unit = {
  var s = string.repeat("a", 10)
  let r = go(s, 100000)!
  println(int.to_string(string.len(r)))
  println(int.to_string(string.len(s)))
}
"#;
    assert_constant_stack("mut_tail_effect.almd", src, "100010\n100010\n");
}

#[test]
fn effect_unit_self_tail_call_forwarding_a_mut_param_is_constant_stack() {
    let src = r#"effect fn go(mut xs: List[Int], i: Int) -> Unit = {
  if i == 0 then ()
  else {
    list.push(xs, i)
    go(xs, i - 1)!
  }
}

effect fn main() -> Unit = {
  var xs: List[Int] = []
  go(xs, 100000)!
  println(int.to_string(list.len(xs)))
}
"#;
    assert_constant_stack("mut_tail_effect_unit.almd", src, "100000\n");
}

#[test]
fn can_err_effect_tail_call_forwarding_a_mut_param_keeps_the_err_path() {
    let src = r#"effect fn go(mut xs: List[Int], i: Int, stop: Int) -> Int = {
  if i == stop then err("stopped at ${int.to_string(i)}")!
  else if i == 0 then list.len(xs)
  else {
    list.push(xs, i)
    go(xs, i - 1, stop)!
  }
}

effect fn main() -> Unit = {
  var xs: List[Int] = []
  match go(xs, 100000, 40000) {
    ok(n) => println("ok ${int.to_string(n)}"),
    err(e) => println(e),
  }
  println(int.to_string(list.len(xs)))
  var ys: List[Int] = []
  let n = go(ys, 100000, -1)!
  println(int.to_string(n))
  println(int.to_string(list.len(ys)))
}
"#;
    assert_constant_stack("mut_tail_can_err.almd", src, "stopped at 40000\n60000\n100000\n100000\n");
}

#[test]
fn tail_call_forwarding_several_mut_params_is_constant_stack() {
    let src = r#"fn go(mut a: List[Int], mut b: String, i: Int) -> Int =
  if i == 0 then list.len(a) + string.len(b)
  else {
    list.push(a, i)
    string.push(b, "x")
    go(a, b, i - 1)
  }

fn go_unit(mut a: List[Int], mut b: String, i: Int) -> Unit =
  if i == 0 then ()
  else {
    list.push(a, i)
    string.push(b, "x")
    go_unit(a, b, i - 1)
  }

effect fn main() -> Unit = {
  var a: List[Int] = []
  var b = ""
  let n = go(a, b, 100000)
  println(int.to_string(n))
  println(int.to_string(list.len(a)))
  println(int.to_string(string.len(b)))
  var c: List[Int] = []
  var d = ""
  go_unit(c, d, 100000)
  println(int.to_string(list.len(c)))
  println(int.to_string(string.len(d)))
}
"#;
    assert_constant_stack("mut_tail_multi.almd", src, "200000\n100000\n100000\n100000\n100000\n");
}

#[test]
fn mut_param_read_after_a_non_tail_call_keeps_its_value() {
    let src = r#"fn go(mut s: String, i: Int) -> Int =
  if i == 0 then string.len(s)
  else if i % 1000 == 0 then {
    let n = go(s, i - 1)
    n + string.len(s)
  }
  else {
    string.push(s, "x")
    go(s, i - 1)
  }

fn go2(mut a: List[Int], mut b: String, i: Int) -> Int =
  if i == 0 then list.len(a)
  else if i % 1000 == 0 then {
    let n = go2(a, b, i - 1)
    n + list.len(a) + string.len(b)
  }
  else {
    list.push(a, i)
    string.push(b, "y")
    go2(a, b, i - 1)
  }

effect fn main() -> Unit = {
  var s = ""
  println(int.to_string(go(s, 100000)))
  println(int.to_string(string.len(s)))
  var a: List[Int] = []
  var b = ""
  println(int.to_string(go2(a, b, 100000)))
  println(int.to_string(list.len(a)))
  println(int.to_string(string.len(b)))
}
"#;
    assert_constant_stack("mut_tail_read_after.almd", src, "10089900\n99900\n20079900\n99900\n99900\n");
}
