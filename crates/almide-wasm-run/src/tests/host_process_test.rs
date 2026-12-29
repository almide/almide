use super::{call, cells, dispatch, link_spawn_import, set_allowlist, ProcTable};

static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

const RET: i32 = 1024;

static TABLE: ProcTable = std::sync::Mutex::new(Vec::new());

#[derive(Default)]
struct P1Run {
    out: Vec<u8>,
    children: super::RunChildren,
}

impl super::SpawnHost for P1Run {
    fn spawn_children(&self) -> &super::RunChildren {
        &self.children
    }
}

fn frame(items: &[&str]) -> String {
    items.iter().map(|s| format!("{}\n{s}", s.chars().count())).collect()
}

#[test]
fn cells_round_trip_char_lengths_and_refuse_a_short_cell() {
    assert_eq!(cells(&frame(&["a", "", "héllo\nx"])).unwrap(), vec!["a", "", "héllo\nx"]);
    assert_eq!(cells("").unwrap(), Vec::<String>::new());
    assert!(cells("5\nabc").is_err());
    assert!(cells("x\nabc").is_err());
}

#[test]
fn exec_status_answers_code_then_the_two_texts() {
    let _g = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    set_allowlist(None);
    let got = call(83, "echo", &frame(&["hi"]), &|| {}, &TABLE).expect("echo runs");
    assert_eq!(got, "0\n3\nhi\n");
    let missing = call(83, "almide-no-such-binary-2589", "", &|| {}, &TABLE).unwrap_err();
    assert!(missing.starts_with("process.exec_status(\"almide-no-such-binary-2589\"): "), "{missing}");
}

#[test]
fn the_allowlist_refuses_a_command_outside_it_by_name() {
    let _g = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    set_allowlist(Some(vec!["echo".to_string()]));
    assert!(call(80, "echo", &frame(&["ok"]), &|| {}, &TABLE).is_ok());
    let refused = call(80, "cargo", &frame(&["--version"]), &|| {}, &TABLE).unwrap_err();
    assert_eq!(refused, "process.exec(\"cargo\"): `cargo` is not in [permissions] proc");
    let refused_in = call(81, "/", &frame(&["cargo"]), &|| {}, &TABLE).unwrap_err();
    assert_eq!(refused_in, "process.exec_in(\"cargo\"): `cargo` is not in [permissions] proc");
    set_allowlist(None);
}

#[test]
fn the_allowlist_bounds_signalling_as_the_kill_command() {
    let _g = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let me = std::process::id().to_string();
    set_allowlist(Some(vec!["echo".to_string()]));
    assert_eq!(
        call(87, &me, "0", &|| {}, &TABLE).unwrap_err(),
        "process.kill(\"kill\"): `kill` is not in [permissions] proc"
    );
    set_allowlist(Some(vec!["echo".to_string(), "kill".to_string()]));
    assert_eq!(call(87, &me, "0", &|| {}, &TABLE).unwrap(), "");
    set_allowlist(None);
    assert_eq!(
        call(87, "-1", "0", &|| {}, &TABLE).unwrap_err(),
        "process.kill(-1, 0): pid must be in 1..=2147483647"
    );
}

#[test]
fn a_refused_command_is_named_escaped() {
    let _g = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    set_allowlist(Some(vec!["echo".to_string()]));
    let refused = call(80, "x\ny\u{1b}", &frame(&[]), &|| {}, &TABLE).unwrap_err();
    assert_eq!(
        refused,
        "process.exec(\"x\\ny\\u{1b}\"): `x\\ny\\u{1b}` is not in [permissions] proc"
    );
    set_allowlist(None);
}

#[test]
fn the_fs_call_form_packs_status_and_length() {
    let _g = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    set_allowlist(None);
    let (ret, buf) = dispatch(89, "", b"", &|| {}, &TABLE);
    assert_eq!(ret >> 32, 0);
    assert_eq!(String::from_utf8(buf).unwrap(), std::process::id().to_string());
    let (ret, buf) = dispatch(87, "x", b"9", &|| {}, &TABLE);
    assert_eq!(ret >> 32, 1);
    assert_eq!(String::from_utf8(buf).unwrap(), "malformed process operand `x`");
}

fn guest() -> Vec<u8> {
    guest_calling(0, b"echo", b"2\nhi")
}

fn guest_calling(case: i32, a: &[u8], b: &[u8]) -> Vec<u8> {
    use wasm_encoder::{
        CodeSection, ConstExpr, DataSection, EntityType, ExportKind, ExportSection, Function, FunctionSection,
        GlobalSection, GlobalType, ImportSection, MemorySection, MemoryType, Module, TypeSection, ValType,
    };
    let i32t = ValType::I32;
    let mut types = TypeSection::new();
    types.ty().function([i32t; 6], []);
    types.ty().function([i32t; 4], [i32t]);
    types.ty().function([], []);
    let mut imports = ImportSection::new();
    imports.import("almide:process/spawn", "call", EntityType::Function(0));
    let mut funcs = FunctionSection::new();
    funcs.function(1);
    funcs.function(2);
    let mut mem = MemorySection::new();
    mem.memory(MemoryType { minimum: 1, maximum: None, memory64: false, shared: false, page_size_log2: None });
    let mut globals = GlobalSection::new();
    globals.global(GlobalType { val_type: i32t, mutable: true, shared: false }, &ConstExpr::i32_const(2048));
    let mut exports = ExportSection::new();
    exports.export("memory", ExportKind::Memory, 0);
    exports.export("cabi_realloc", ExportKind::Func, 1);
    exports.export("run", ExportKind::Func, 2);
    let mut code = CodeSection::new();
    let mut realloc = Function::new([]);
    realloc.instructions().global_get(0).global_get(0).local_get(3).i32_add().global_set(0).end();
    code.function(&realloc);
    let mut run = Function::new([]);
    assert!(a.len() <= 256 && b.len() <= RET as usize - 256);
    run.instructions()
        .i32_const(case)
        .i32_const(0)
        .i32_const(a.len() as i32)
        .i32_const(256)
        .i32_const(b.len() as i32)
        .i32_const(RET)
        .call(0)
        .end();
    code.function(&run);
    let mut data = DataSection::new();
    data.active(0, &ConstExpr::i32_const(0), a.iter().copied());
    data.active(0, &ConstExpr::i32_const(256), b.iter().copied());
    let mut m = Module::new();
    m.section(&types).section(&imports).section(&funcs).section(&mem).section(&globals);
    m.section(&exports).section(&code).section(&data);
    m.finish()
}

#[test]
fn the_canonical_import_lands_the_answer_through_cabi_realloc() {
    let _g = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    set_allowlist(None);
    let engine = wasmtime::Engine::default();
    let module = wasmtime::Module::new(&engine, guest()).expect("guest validates");
    let mut linker = wasmtime::Linker::new(&engine);
    link_spawn_import(&mut linker).expect("link");
    let mut store = wasmtime::Store::new(&engine, P1Run::default());
    let inst = linker.instantiate(&mut store, &module).expect("instantiate");
    inst.get_typed_func::<(), ()>(&mut store, "run").expect("run export").call(&mut store, ()).expect("run");
    let mem = inst.get_memory(&mut store, "memory").expect("memory");
    let mut cell = [0u8; 12];
    mem.read(&store, RET as usize, &mut cell).expect("result cell");
    assert_eq!(cell[0], 0, "ok discriminant");
    let word = |at: usize| u32::from_le_bytes([cell[at], cell[at + 1], cell[at + 2], cell[at + 3]]) as usize;
    let (ptr, len) = (word(4), word(8));
    let mut text = vec![0u8; len];
    mem.read(&store, ptr, &mut text).expect("answer bytes");
    assert_eq!(String::from_utf8(text).expect("utf-8"), "hi\n");
}

#[test]
fn a_linker_without_the_import_refuses_the_guest_at_instantiation() {
    let engine = wasmtime::Engine::default();
    let module = wasmtime::Module::new(&engine, guest()).expect("guest validates");
    let linker = wasmtime::Linker::<()>::new(&engine);
    let mut store = wasmtime::Store::new(&engine, ());
    let Err(e) = linker.instantiate(&mut store, &module) else { panic!("a stock linker has no almide:process/spawn") };
    assert!(format!("{e:#}").contains("almide:process/spawn"), "{e:#}");
}

#[test]
fn the_wit_names_the_ops_in_host_op_order_and_the_call_shape() {
    let mut resolve = wit_parser::Resolve::default();
    let pkg = resolve
        .push_str("spawn.wit", include_str!("../../wit/process/spawn.wit"))
        .expect("spawn.wit parses");
    assert_eq!(resolve.packages[pkg].name.to_string(), "almide:process");
    let iface = resolve.packages[pkg].interfaces["spawn"];
    let op = resolve.interfaces[iface].types["op"];
    let wit_parser::TypeDefKind::Enum(e) = &resolve.types[op].kind else { panic!("op is an enum") };
    let cases: Vec<&str> = e.cases.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(
        cases,
        [
            "exec", "exec-in", "exec-with-stdin", "exec-status", "output", "run", "spawn", "kill", "is-alive", "pid",
            "run-with", "start", "poll", "wait", "stop", "read-new", "child-pid", "limit",
        ]
    );
    let first_block = super::OP_LAST - super::OP_FIRST + 1;
    assert_eq!(first_block + super::CHILD_LAST - super::CHILD_FIRST + 1, crate::wasi::LIMIT_CASE);
    assert_eq!(crate::wasi::LIMIT_CASE, cases.len() as i32 - 1);
    for (case, _) in cases[..cases.len() - 1].iter().enumerate() {
        let op = crate::wasi::proc_op_of_case(case as i32);
        let want = if (case as i32) < first_block { super::OP_FIRST + case as i32 } else { super::CHILD_FIRST + case as i32 - first_block };
        assert_eq!(op, want, "case {case}");
        assert!(super::is_op(op), "op {op}");
        assert_eq!(crate::wasi::proc_case(op), case as i32);
    }
    let call = &resolve.interfaces[iface].functions["call"];
    let params: Vec<&str> = call.params.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(params, ["op", "a", "b"]);
}

fn raw_module(main: &wasm_encoder::Function, frame: &str) -> Vec<u8> {
    use wasm_encoder::{
        CodeSection, ConstExpr, DataSection, EntityType, ExportKind, ExportSection, FunctionSection,
        GlobalSection, GlobalType, ImportSection, MemorySection, MemoryType, Module, TypeSection, ValType,
    };
    let i32t = ValType::I32;
    let mut types = TypeSection::new();
    types.ty().function([i32t, i32t], []);
    types.ty().function([i32t], []);
    types.ty().function([i32t; 5], [ValType::I64]);
    types.ty().function([], []);
    let mut imports = ImportSection::new();
    for (name, ty) in [("println", 0), ("eprintln", 0), ("exit", 1), ("fs_call", 2), ("host_read", 1)] {
        imports.import("almide", name, EntityType::Function(ty));
    }
    let mut funcs = FunctionSection::new();
    funcs.function(3);
    let mut mem = MemorySection::new();
    mem.memory(MemoryType { minimum: 1, maximum: None, memory64: false, shared: false, page_size_log2: None });
    let mut globals = GlobalSection::new();
    globals.global(GlobalType { val_type: i32t, mutable: true, shared: false }, &ConstExpr::i32_const(4096));
    let mut exports = ExportSection::new();
    exports.export("memory", ExportKind::Memory, 0);
    exports.export("main", ExportKind::Func, 5);
    exports.export("__heap", ExportKind::Global, 0);
    let mut code = CodeSection::new();
    code.function(main);
    let mut data = DataSection::new();
    data.active(0, &ConstExpr::i32_const(0), b"sh".iter().copied());
    data.active(0, &ConstExpr::i32_const(16), frame.bytes());
    let mut m = Module::new();
    m.section(&types).section(&imports).section(&funcs).section(&mem).section(&globals);
    m.section(&exports).section(&code).section(&data);
    m.finish()
}

fn raw_exec_status_module() -> Vec<u8> {
    let frame = frame(&["-c", "printf hi"]);
    let mut main = wasm_encoder::Function::new([(1, wasm_encoder::ValType::I32)]);
    main.instructions()
        .i32_const(83)
        .i32_const(0)
        .i32_const(2)
        .i32_const(16)
        .i32_const(frame.len() as i32)
        .call(3)
        .i32_wrap_i64()
        .local_set(0)
        .i32_const(512)
        .call(4)
        .i32_const(512)
        .local_get(0)
        .call(0)
        .end();
    raw_module(&main, &frame)
}

#[test]
fn the_p1_artifact_forwards_process_ops_to_the_private_import() {
    let _g = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    set_allowlist(None);
    let raw = raw_exec_status_module();
    let p1 = crate::wasi::to_wasi(&raw, &[83]).expect("to_wasi");
    let imports: Vec<(String, String)> = wasmparser::Parser::new(0)
        .parse_all(&p1)
        .filter_map(|p| match p {
            Ok(wasmparser::Payload::ImportSection(r)) => Some(r),
            _ => None,
        })
        .flat_map(|r| r.into_imports().flatten().map(|i| (i.module.to_string(), i.name.to_string())).collect::<Vec<_>>())
        .collect();
    assert!(imports.contains(&("almide:process/spawn".into(), "call".into())), "{imports:?}");
    let quiet = crate::wasi::to_wasi(&raw, &[30]).expect("to_wasi");
    assert!(!String::from_utf8_lossy(&quiet).contains("almide:process/spawn"));

    let engine = wasmtime::Engine::default();
    let module = wasmtime::Module::new(&engine, &p1).expect("artifact validates");
    let mut linker = wasmtime::Linker::<P1Run>::new(&engine);
    link_spawn_import(&mut linker).expect("link");
    linker
        .func_wrap(
            "wasi_snapshot_preview1",
            "fd_write",
            |mut caller: wasmtime::Caller<'_, P1Run>, _fd: i32, iovs: i32, n: i32, nwritten: i32| -> i32 {
                let mem = caller.get_export("memory").and_then(|e| e.into_memory()).expect("memory");
                let mut total = 0u32;
                for k in 0..n as u32 {
                    let mut iov = [0u8; 8];
                    mem.read(&caller, iovs as usize + 8 * k as usize, &mut iov).expect("iov");
                    let (ptr, len) = (u32::from_le_bytes([iov[0], iov[1], iov[2], iov[3]]), u32::from_le_bytes([iov[4], iov[5], iov[6], iov[7]]));
                    let mut buf = vec![0u8; len as usize];
                    mem.read(&caller, ptr as usize, &mut buf).expect("bytes");
                    caller.data_mut().out.extend_from_slice(&buf);
                    total += len;
                }
                mem.write(&mut caller, nwritten as usize, &total.to_le_bytes()).expect("nwritten");
                0
            },
        )
        .expect("fd_write");
    linker
        .func_wrap("wasi_snapshot_preview1", "proc_exit", |code: i32| -> wasmtime::Result<()> {
            Err(wasmtime::Error::msg(format!("proc_exit({code})")))
        })
        .expect("proc_exit");
    let mut store = wasmtime::Store::new(&engine, P1Run::default());
    let inst = linker.instantiate(&mut store, &module).expect("a host with the import instantiates it");
    inst.get_typed_func::<(), ()>(&mut store, "_start").expect("_start").call(&mut store, ()).expect("runs");
    assert_eq!(String::from_utf8(store.data().out.clone()).expect("utf-8"), "0\n2\nhi\n");

    let mut stock = wasmtime::Linker::<()>::new(&engine);
    stock.func_wrap("wasi_snapshot_preview1", "fd_write", |_: i32, _: i32, _: i32, _: i32| -> i32 { 0 }).expect("fd_write");
    stock.func_wrap("wasi_snapshot_preview1", "proc_exit", |_: i32| {}).expect("proc_exit");
    let Err(e) = stock.instantiate(&mut wasmtime::Store::new(&engine, ()), &module) else { panic!("refused") };
    assert!(format!("{e:#}").contains("almide:process/spawn"), "{e:#}");
}

#[test]
fn the_start_child_answers_through_its_handle() {
    let _g = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    set_allowlist(None);
    let t: ProcTable = std::sync::Mutex::new(Vec::new());
    let script = "printf a; printf x >&2; exit 3";
    let h = call(146, "sh", &frame(&["0", "", "", "-c", script]), &|| {}, &t).expect("start");
    let st = call(148, &h, "", &|| {}, &t).expect("wait");
    assert_eq!(st, "3\n1\nax");
    assert_eq!(call(147, &h, "", &|| {}, &t).as_deref(), Ok("1"));
    assert_eq!(call(150, &h, "1", &|| {}, &t).as_deref(), Ok("a"));
    assert_eq!(call(150, &h, "1", &|| {}, &t).as_deref(), Ok(""));
    assert_eq!(call(150, &h, "2", &|| {}, &t).as_deref(), Ok("x"));
    assert!(call(151, &h, "", &|| {}, &t).expect("pid").parse::<i64>().expect("decimal") > 0);

    let s = call(146, "sleep", &frame(&["0", "", "", "30"]), &|| {}, &t).expect("start sleep");
    assert_eq!(call(147, &s, "", &|| {}, &t).as_deref(), Ok("0"));
    let stopped = call(149, &s, "200", &|| {}, &t).expect("stop");
    assert!(stopped.starts_with("-1\n"), "{stopped}");
    assert_eq!(call(149, &s, "200", &|| {}, &t).as_deref(), Ok(stopped.as_str()));

    let late = call(146, "sleep", &frame(&["100", "", "", "30"]), &|| {}, &t).expect("start");
    assert_eq!(call(148, &late, "", &|| {}, &t).unwrap_err(), "exec timed out after 100ms");

    assert_eq!(call(148, "99", "", &|| {}, &t).unwrap_err(), "invalid ProcessChild handle: 99");
    let missing = call(146, "almide-no-such-binary-4308", &frame(&["0", "", ""]), &|| {}, &t).unwrap_err();
    assert!(missing.starts_with("process.start(\"almide-no-such-binary-4308\"): "), "{missing}");
}

#[test]
fn the_run_end_stops_an_unwaited_child() {
    let _g = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    set_allowlist(None);
    let t: ProcTable = std::sync::Mutex::new(Vec::new());
    let h = call(146, "sleep", &frame(&["0", "", "", "30"]), &|| {}, &t).expect("start");
    let pid: i32 = call(151, &h, "", &|| {}, &t).expect("pid").parse().expect("decimal");
    super::stop_unwaited(&t);
    assert_eq!(call(147, &h, "", &|| {}, &t).as_deref(), Ok("1"));
    let gone = std::process::Command::new("sh").arg("-c").arg(format!("kill -0 {pid} 2>/dev/null")).status().expect("sh");
    assert!(!gone.success(), "the child outlived the run");
}

fn alive(pid: i64) -> bool {
    std::process::Command::new("sh").arg("-c").arg(format!("kill -0 {pid} 2>/dev/null")).status().is_ok_and(|s| s.success())
}

#[test]
fn the_p1_import_route_stops_its_children_when_the_run_ends() {
    let _g = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    set_allowlist(None);
    let engine = wasmtime::Engine::default();
    let module = wasmtime::Module::new(&engine, guest_calling(11, b"sleep", frame(&["0", "", "", "30"]).as_bytes())).expect("guest validates");
    let mut linker = wasmtime::Linker::new(&engine);
    link_spawn_import(&mut linker).expect("link");
    let mut store = wasmtime::Store::new(&engine, P1Run::default());
    let inst = linker.instantiate(&mut store, &module).expect("instantiate");
    inst.get_typed_func::<(), ()>(&mut store, "run").expect("run export").call(&mut store, ()).expect("run");
    let mem = inst.get_memory(&mut store, "memory").expect("memory");
    let mut cell = [0u8; 12];
    mem.read(&store, RET as usize, &mut cell).expect("result cell");
    assert_eq!(cell[0], 0, "start answered ok");
    let pid = {
        let t = store.data().children.lock().unwrap_or_else(|p| p.into_inner());
        t.first().and_then(|c| c.as_ref()).expect("the run's table holds the child").pid()
    };
    assert!(alive(pid), "the child {pid} runs while the run does");
    drop(store);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while alive(pid) {
        if std::time::Instant::now() >= until {
            let _ = std::process::Command::new("sh").arg("-c").arg(format!("kill -9 {pid} 2>/dev/null")).status();
            panic!("the p1 route's unwaited child {pid} outlived the run (#4347)");
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

#[test]
fn a_deadline_told_to_the_host_ends_the_child_of_the_next_call() {
    let _g = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    set_allowlist(None);
    let engine = wasmtime::Engine::default();
    let mut linker = wasmtime::Linker::new(&engine);
    link_spawn_import(&mut linker).expect("link");
    let mut asks = |case: i32, a: &[u8], b: &[u8]| {
        let module = wasmtime::Module::new(&engine, guest_calling(case, a, b)).expect("guest validates");
        let mut store = wasmtime::Store::new(&engine, P1Run::default());
        let inst = linker.instantiate(&mut store, &module).expect("instantiate");
        let started = std::time::Instant::now();
        inst.get_typed_func::<(), ()>(&mut store, "run").expect("run export").call(&mut store, ()).expect("run");
        let mut disc = [0u8; 1];
        inst.get_memory(&mut store, "memory").expect("memory").read(&store, RET as usize, &mut disc).expect("result cell");
        (disc[0], started.elapsed().as_secs())
    };
    assert_eq!(asks(crate::wasi::LIMIT_CASE, b"200000000", b""), (0, 0));
    let (disc, took) = asks(0, b"sleep", b"2\n30");
    assert!(disc == 1 && took < 10, "{disc} after {took} s");
    assert_eq!(asks(crate::wasi::LIMIT_CASE, b"", b""), (0, 0));
    assert_eq!(asks(0, b"echo", b"2\nhi"), (0, 0));
}

#[test]
fn the_p1_artifact_tells_the_host_what_is_left_of_a_deadline() {
    let _g = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    set_allowlist(None);
    let frame = frame(&["-c", "sleep 30"]);
    let mut main = wasm_encoder::Function::new([]);
    let limit = |i: &mut wasm_encoder::InstructionSink<'_>, on: i32| {
        i.i32_const(171).i32_const(1_200_000_000).i32_const(0).i32_const(on).i32_const(0).call(3);
    };
    let mut i = main.instructions();
    limit(&mut i, 1);
    i.drop().i32_const(80).i32_const(0).i32_const(2).i32_const(16).i32_const(frame.len() as i32).call(3).drop();
    limit(&mut i, 0);
    i.i32_wrap_i64().i32_const(40).i32_add().call(2).end();
    let p1 = crate::wasi::to_wasi(&raw_module(&main, &frame), &[80, 171]).expect("to_wasi");
    let engine = wasmtime::Engine::default();
    let module = wasmtime::Module::new(&engine, &p1).expect("artifact validates");
    let mut linker = wasmtime::Linker::<P1Run>::new(&engine);
    link_spawn_import(&mut linker).expect("link");
    let started = std::time::Instant::now();
    linker.func_wrap("wasi_snapshot_preview1", "clock_time_get", move |mut caller: wasmtime::Caller<'_, P1Run>, _id: i32, _precision: i64, at: i32| -> i32 {
        let now = 1_000_000_000 + started.elapsed().as_nanos() as u64;
        caller.get_export("memory").and_then(|e| e.into_memory()).expect("memory").write(&mut caller, at as usize, &now.to_le_bytes()).expect("clock");
        0
    }).expect("clock");
    linker.func_wrap("wasi_snapshot_preview1", "proc_exit", |code: i32| -> wasmtime::Result<()> { Err(wasmtime::Error::msg(format!("exit {code}"))) }).expect("exit");
    linker.define_unknown_imports_as_traps(&module).expect("the rest");
    let mut store = wasmtime::Store::new(&engine, P1Run::default());
    let inst = linker.instantiate(&mut store, &module).expect("instantiate");
    let ended = inst.get_typed_func::<(), ()>(&mut store, "_start").expect("_start").call(&mut store, ()).expect_err("it exits");
    assert!(format!("{ended:#}").contains("exit 41"), "{ended:#}");
    assert!(started.elapsed().as_secs() < 10, "the child was not ended");
}
