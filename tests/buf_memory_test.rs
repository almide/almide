use std::process::Command;

use almide_wasm_run::wasmtime::{Caller, Engine, Extern, Linker, Module, ResourceLimiter, Store, Trap};

const PARITY: &str = r#"var FRAMES: Buf = bytes.buf(4)
var SIDE: Buf = bytes.buf(0)

fn show(o: Int?) -> String = match o {
  some(v) => int.to_string(v),
  none => "none",
}

fn cleared(mut b: Buf, lo: Int, hi: Int) -> Unit = bytes.zero(b, lo, hi - lo)

fn u8(at: Int) -> String = show(bytes.try_get_int(FRAMES, at, U8))

fn u16(at: Int) -> String = show(bytes.try_get_int(FRAMES, at, U16Le))

fn i64(at: Int) -> String = show(bytes.try_get_int(FRAMES, at, I64Le))

effect fn main() -> Unit = {
  let g1 = bytes.try_grow(FRAMES, 60)
  let g2 = bytes.try_grow(FRAMES, -1)
  let g3 = bytes.try_grow(FRAMES, 1125899906842624)
  let g4 = bytes.try_grow(SIDE, 16)
  bytes.put_int(FRAMES, 0, 255, U8)
  bytes.put_int(FRAMES, 1, -3, I8)
  bytes.put_int(FRAMES, 2, 4660, U16Le)
  bytes.put_int(FRAMES, 4, 4660, U16Be)
  bytes.put_int(FRAMES, 6, -2, I16Le)
  bytes.put_int(FRAMES, 8, -2, I16Be)
  bytes.put_int(FRAMES, 10, 305419896, U32Le)
  bytes.put_int(FRAMES, 14, 305419896, U32Be)
  bytes.put_int(FRAMES, 18, -5, I32Le)
  bytes.put_int(FRAMES, 22, -5, I32Be)
  bytes.put_int(FRAMES, 26, 81985529216486895, I64Le)
  bytes.put_int(FRAMES, 34, -81985529216486895, I64Be)
  let r = [
    show(bytes.try_get_int(FRAMES, 0, U8)), show(bytes.try_get_int(FRAMES, 1, I8)),
    show(bytes.try_get_int(FRAMES, 2, U16Le)), show(bytes.try_get_int(FRAMES, 4, U16Be)),
    show(bytes.try_get_int(FRAMES, 6, I16Le)), show(bytes.try_get_int(FRAMES, 8, I16Be)),
    show(bytes.try_get_int(FRAMES, 10, U32Le)), show(bytes.try_get_int(FRAMES, 14, U32Be)),
    show(bytes.try_get_int(FRAMES, 18, I32Le)), show(bytes.try_get_int(FRAMES, 22, I32Be)),
    show(bytes.try_get_int(FRAMES, 26, I64Le)), show(bytes.try_get_int(FRAMES, 34, I64Be)),
    show(bytes.try_get_int(FRAMES, 2, U16Be)), show(bytes.try_get_int(FRAMES, 26, U32Be)),
  ]
  println(list.join(r, " "))
  println(u8(63) + " " + u8(64) + " " + u16(62) + " " + u16(63) + " " + u8(-1) + " " + i64(57) + " " + i64(56))
  println(show(bytes.get(FRAMES, 0)) + " " + show(bytes.get(FRAMES, 64)) + " " + int.to_string(bytes.get_int(FRAMES, 2, U16Le)))
  bytes.copy_from(SIDE, FRAMES, 0, 10, 8)
  bytes.copy_from(FRAMES, bytes.from_list([9, 8, 7, 6, 5]), 40, 0, 5)
  bytes.copy_within(FRAMES, 40, 45, 42)
  bytes.copy_within(FRAMES, 0, 4, 60)
  cleared(FRAMES, 2, 6)
  bytes.zero(FRAMES, 60, 2)
  var dst = bytes.buf(6)
  bytes.copy_from(dst, FRAMES, 1, 40, 5)
  var side = bytes.buf(bytes.len(SIDE))
  bytes.copy_from(side, SIDE, 0, 0, bytes.len(SIDE))
  println(bytes.to_list(side) |> list.map((x) => int.to_string(x)) |> list.join(","))
  println(bytes.to_list(dst) |> list.map((x) => int.to_string(x)) |> list.join(","))
  var tail = ""
  for k in 38..<64 {
    tail = tail + show(bytes.get(FRAMES, k)) + "."
  }
  println(tail)
  let peek = (k) => bytes.get_int(FRAMES, k, U8)
  println("${g1} ${g2} ${g3} ${g4} ${bytes.len(FRAMES)} ${bytes.len(SIDE)} ${u16(0)} ${u16(4)} ${peek(41)}")
}
"#;

const PARITY_OUT: &str = "255 -3 4660 4660 -2 -2 305419896 305419896 -5 -5 81985529216486895 -81985529216486895 13330 4023233417
0 none 0 none none none 0
255 none 4660
120,86,52,18,18,52,86,120,0,0,0,0,0,0,0,0
0,9,8,9,8,7
118.84.9.8.9.8.7.6.5.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.52.18.
true false false true 64 16 65023 0 8
";

const LARGE: &str = r#"var FRAMES: Buf = bytes.buf(0)

effect fn main() -> Unit = {
  let a = bytes.try_grow(FRAMES, 1073741824)
  bytes.put_int(FRAMES, 1073741816, 77, I64Le)
  bytes.put_int(FRAMES, 0, 5, U8)
  let b = bytes.try_grow(FRAMES, 2147483648)
  bytes.put_int(FRAMES, 3221225464, 88, I64Le)
  let c = bytes.try_grow(FRAMES, 1073676288)
  let d = bytes.try_grow(FRAMES, 1)
  let n = bytes.len(FRAMES)
  let tail = bytes.try_get_int(FRAMES, n - 1, U8) ?? 9
  let past = bytes.try_get_int(FRAMES, n, U8) ?? 9
  println("${a} ${b} ${c} ${d} ${n} ${bytes.get_int(FRAMES, 1073741816, I64Le)} ${bytes.get_int(FRAMES, 3221225464, I64Le)} ${bytes.get_int(FRAMES, 0, U8)} ${tail} ${past}")
}
"#;

const REFUSED_GROWTH: &str = r#"var FRAMES: Buf = bytes.buf(3)

effect fn main() -> Unit = {
  bytes.put_int(FRAMES, 2, 7, U8)
  let big = bytes.try_grow(FRAMES, 100000000)
  let small = bytes.try_grow(FRAMES, 1000000)
  println("${big} ${small} ${bytes.len(FRAMES)} ${bytes.get_int(FRAMES, 2, U8)} ${bytes.get_int(FRAMES, 1000002, U8)}")
}
"#;

const BRANCHES: &str = r#"var RUNS: Buf = bytes.buf(16)

fn put(a: Bool, p: Int, v: Int) -> Unit = if a then bytes.put_int(RUNS, p, v, I64Le) else bytes.put_int(RUNS, p + 8, v, I64Le)

fn put2(a: Bool, p: Int, v: Int) -> Unit = if a then bytes.put_int(RUNS, p, v, I64Le) else ()

fn put3(k: Int, v: Int) -> Unit = match k {
  0 => bytes.put_int(RUNS, 0, v, U8),
  1 => bytes.put_int(RUNS, 1, v, U8),
  _ => (),
}

effect fn main() -> Unit = {
  put(true, 0, 5)
  put(false, 0, 6)
  put2(true, 4, 7)
  put2(false, 4, 9)
  put3(1, 3)
  put3(2, 4)
  println("${bytes.get_int(RUNS, 0, I64Le)} ${bytes.get_int(RUNS, 8, I64Le)}")
}
"#;

const LENT: &str = r#"var FRAMES: Buf = bytes.buf(0)

@extern(wasm, "host", "placed")
fn host_placed(frames: Bytes, n: Int) -> Int = _

effect fn main() -> Unit = {
  let grown = bytes.try_grow(FRAMES, 70000)
  bytes.put_int(FRAMES, 0, 11, U8)
  bytes.put_int(FRAMES, 69999, 22, U8)
  println("${grown} ${host_placed(FRAMES, bytes.len(FRAMES))} ${bytes.get_int(FRAMES, 1, U8)}")
}
"#;

const KERNEL: [(&str, &str); 4] = [
    ("almide.toml", "[package]\nname = \"kern\"\nversion = \"0.1.0\"\n"),
    (
        "src/pool.almd",
        "@extern(rs, \"host\", \"nk_vacate\")\n@extern(wasm, \"nautra_kernel\", \"vacate\")\nfn host_vacate(m: Bytes, from: Int, to: Int) -> Int = _\n",
    ),
    (
        "src/frames.almd",
        "import pool\n\nvar FRAMES: Buf = bytes.buf(0)\n\nfn widened(n: Int) -> Bool = bytes.try_grow(FRAMES, n)\n\nfn put(at: Int, v: Int) -> Unit = bytes.put_int(FRAMES, at, v, I64Le)\n\nfn get(at: Int) -> Int = bytes.try_get_int(FRAMES, at, I64Le) ?? -1\n\nfn emptied(lo: Int, hi: Int) -> Bool = pool.host_vacate(FRAMES, lo, hi) == 1\n",
    ),
    (
        "src/main.almd",
        "import frames\n\neffect fn main() -> Unit = {\n  let g = frames.widened(4096)\n  frames.put(8, 1234567)\n  frames.put(4088, 7)\n  let e = frames.emptied(0, 16)\n  println(\"${g} ${frames.get(8)} ${frames.get(4088)} ${e}\")\n}\n",
    ),
];

fn build(name: &str, src: &str, placed: bool) -> Result<Vec<u8>, String> {
    build_files(name, &[(&format!("{name}.almd"), src)], &format!("{name}.almd"), placed)
}

fn build_wide(name: &str, src: &str) -> Result<Vec<u8>, String> {
    build_with(name, &[(&format!("{name}.almd"), src)], &format!("{name}.almd"), Some("--buf-memory=64"))
}

fn build_files(name: &str, files: &[(&str, &str)], entry: &str, placed: bool) -> Result<Vec<u8>, String> {
    build_with(name, files, entry, placed.then_some("--buf-memory"))
}

fn build_with(name: &str, files: &[(&str, &str)], entry: &str, flag: Option<&str>) -> Result<Vec<u8>, String> {
    let dir = tempfile::tempdir().expect("tempdir");
    for (path, text) in files {
        let at = dir.path().join(path);
        std::fs::create_dir_all(at.parent().expect("parent")).expect("mkdir");
        std::fs::write(&at, text).expect("write probe");
    }
    let file = dir.path().join(entry);
    let out = dir.path().join(format!("{name}.wasm"));
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_almide"));
    cmd.args(["build", "--target", "wasm"]).arg(&file).arg("-o").arg(&out);
    if let Some(flag) = flag {
        cmd.arg(flag);
    }
    let done = cmd.output().expect("spawn almide build");
    if !done.status.success() {
        return Err(String::from_utf8_lossy(&done.stderr).into_owned());
    }
    Ok(std::fs::read(&out).expect("read wasm"))
}

struct State {
    out: Vec<u8>,
    cap: usize,
}

impl ResourceLimiter for State {
    fn memory_growing(&mut self, _current: usize, desired: usize, _maximum: Option<usize>) -> almide_wasm_run::wasmtime::Result<bool> {
        Ok(desired <= self.cap)
    }

    fn table_growing(&mut self, _current: usize, _desired: usize, _maximum: Option<usize>) -> almide_wasm_run::wasmtime::Result<bool> {
        Ok(true)
    }
}

struct Ran {
    out: String,
    sizes: Vec<(String, usize)>,
}

fn run(wasm: &[u8], cap: usize, host: impl FnOnce(&mut Linker<State>)) -> Ran {
    let engine = Engine::default();
    let module = Module::new(&engine, wasm).expect("module");
    let mut linker: Linker<State> = Linker::new(&engine);
    linker
        .func_wrap("wasi_snapshot_preview1", "fd_write", |mut c: Caller<'_, State>, _fd: i32, iovs: i32, n: i32, wrote: i32| -> i32 {
            let Some(Extern::Memory(mem)) = c.get_export("memory") else { return 8 };
            let data = mem.data(&c).to_vec();
            let word = |at: usize| u32::from_le_bytes(data[at..at + 4].try_into().unwrap()) as usize;
            let mut total = 0;
            for k in 0..n as usize {
                let (p, l) = (word(iovs as usize + 8 * k), word(iovs as usize + 8 * k + 4));
                c.data_mut().out.extend_from_slice(&data[p..p + l]);
                total += l;
            }
            mem.data_mut(&mut c)[wrote as usize..wrote as usize + 4].copy_from_slice(&(total as u32).to_le_bytes());
            0
        })
        .expect("fd_write");
    linker
        .func_wrap("wasi_snapshot_preview1", "proc_exit", |_c: Caller<'_, State>, code: i32| -> almide_wasm_run::wasmtime::Result<()> {
            Err(almide_wasm_run::wasmtime::Error::msg(format!("exit {code}")))
        })
        .expect("proc_exit");
    host(&mut linker);
    for imp in module.imports() {
        if imp.module() == "wasi_snapshot_preview1" && !["fd_write", "proc_exit"].contains(&imp.name()) {
            let ty = imp.ty().unwrap_func().clone();
            linker
                .func_new(imp.module(), imp.name(), ty, |_c, _a, _r| Err(Trap::UnreachableCodeReached.into()))
                .expect("stub");
        }
    }
    let mut store = Store::new(&engine, State { out: Vec::new(), cap });
    store.limiter(|s| s as &mut dyn ResourceLimiter);
    let inst = linker.instantiate(&mut store, &module).expect("instantiate");
    let start = inst.get_typed_func::<(), ()>(&mut store, "_start").expect("_start");
    if let Err(e) = start.call(&mut store, ()) {
        assert!(format!("{e:?}").contains("exit 0"), "the module stopped: {e:?}\n{}", String::from_utf8_lossy(&store.data().out));
    }
    let names: Vec<String> = module.exports().filter(|e| e.ty().memory().is_some()).map(|e| e.name().to_string()).collect();
    let sizes = names.iter().map(|n| (n.clone(), inst.get_memory(&mut store, n).expect("memory").data_size(&store))).collect();
    Ran { out: String::from_utf8_lossy(&store.data().out).into_owned(), sizes }
}

fn size_of(r: &Ran, name: &str) -> usize {
    r.sizes.iter().find(|(n, _)| n == name).map(|(_, s)| *s).unwrap_or_else(|| panic!("no memory {name}: {:?}", r.sizes))
}

#[test]
fn a_placed_buf_reads_writes_and_copies_as_it_does_in_the_first_memory() {
    let plain = run(&build("parity", PARITY, false).expect("plain build"), usize::MAX, |_| {});
    let placed_wasm = build("parity", PARITY, true).expect("placed build");
    let placed = run(&placed_wasm, usize::MAX, |_| {});
    assert_eq!(plain.out, PARITY_OUT);
    assert_eq!(placed.out, PARITY_OUT);
    assert_eq!(plain.sizes.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["memory"]);
    let names: Vec<&str> = placed.sizes.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["memory", "buf:FRAMES", "buf:SIDE"]);
    assert!(size_of(&placed, "buf:FRAMES") > 0 && size_of(&placed, "buf:SIDE") > 0);
}

#[test]
fn a_placed_buf_grows_past_two_gibibytes_without_the_first_memory() {
    let placed = run(&build("large", LARGE, true).expect("placed build"), usize::MAX, |_| {});
    let words: Vec<&str> = placed.out.split_whitespace().collect();
    let n: usize = words[4].parse().expect("length");
    assert!((3_221_225_473..=0xFFFF_0000).contains(&n), "{}", placed.out);
    assert_eq!(words[..2], ["true", "true"], "{}", placed.out);
    assert_eq!(words[3], "true", "{}", placed.out);
    assert_eq!(words[5..], ["77", "88", "5", "0", "9"], "{}", placed.out);
    assert!(size_of(&placed, "buf:FRAMES") >= n);
    assert!(size_of(&placed, "memory") < 64 << 20, "the first memory grew to {}", size_of(&placed, "memory"));
}

#[test]
fn a_placed_buf_stays_as_it_was_when_the_host_refuses_its_growth() {
    let placed = run(&build("refused", REFUSED_GROWTH, true).expect("placed build"), 64 << 20, |_| {});
    assert_eq!(placed.out, "false true 1000003 7 0\n");
}

#[test]
fn a_placed_buf_is_lent_to_the_host_at_the_address_it_has_in_its_memory() {
    let wasm = build("lent", LENT, true).expect("placed build");
    let placed = run(&wasm, usize::MAX, |l| {
        l.func_wrap("host", "placed", |mut c: Caller<'_, State>, p: i32, n: i64| -> i64 {
            let Some(Extern::Memory(mem)) = c.get_export("buf:FRAMES") else { return -1 };
            let data = mem.data(&mut c);
            let at = p as usize + 12;
            let bytes = &data[at..at + n as usize];
            i64::from(bytes[0]) * 1000 + i64::from(bytes[n as usize - 1])
        })
        .expect("host fn");
    });
    assert_eq!(placed.out, "true 11022 0\n");
}

#[test]
fn a_placed_buf_refuses_every_use_its_memory_does_not_serve() {
    let uses = [
        ("to_list", "  println(int.to_string(list.len(bytes.to_list(FRAMES))))"),
        ("assign", "  FRAMES = bytes.buf(3)"),
        ("swap", "  var other = bytes.buf(2)\n  bytes.swap(FRAMES, other)"),
        ("push", "  bytes.push(FRAMES, 1)"),
        ("float", "  bytes.put_float(FRAMES, 0, 1.5, F64Le)"),
    ];
    for (name, body) in uses {
        let src = format!("var FRAMES: Buf = bytes.buf(8)\n\neffect fn main() -> Unit = {{\n{body}\n}}\n");
        if let Err(e) = build(name, &src, false) {
            panic!("{name}: the plain build refused it: {e}");
        }
        let err = build(name, &src, true).expect_err(name);
        assert!(err.contains("buf-memory"), "{name}: {err}");
    }
}

#[test]
fn a_placed_buf_in_a_module_is_lent_to_another_modules_extern() {
    let wasm = build_files("kernel", &KERNEL, "src/main.almd", true).expect("placed build");
    let placed = run(&wasm, usize::MAX, |l| {
        l.func_wrap("nautra_kernel", "vacate", |mut c: Caller<'_, State>, p: i32, from: i64, to: i64| -> i64 {
            let Some(Extern::Memory(mem)) = c.get_export("buf:FRAMES") else { return -1 };
            let at = p as usize + 12;
            mem.data_mut(&mut c)[at + from as usize..at + to as usize].fill(0);
            1
        })
        .expect("host fn");
    });
    assert_eq!(placed.out, "true 0 7 true\n");
    assert!(size_of(&placed, "buf:FRAMES") >= 4096);
}

#[test]
fn a_placed_buf_named_from_another_module_is_held_to_the_same_uses() {
    let mut files = KERNEL;
    files[3] = (
        "src/main.almd",
        "import frames\n\neffect fn main() -> Unit = {\n  let g = frames.widened(16)\n  println(\"${g} ${bytes.len(frames.FRAMES)} ${list.len(bytes.to_list(frames.FRAMES))}\")\n}\n",
    );
    if let Err(e) = build_files("reach", &files, "src/main.almd", false) {
        panic!("the plain build refused it: {e}");
    }
    let err = build_files("reach", &files, "src/main.almd", true).expect_err("placed build");
    assert!(err.contains("buf-memory") && err.contains("to_list"), "{err}");
}

#[test]
fn a_placed_buf_is_written_from_the_branches_of_an_if_or_a_match() {
    let plain = run(&build("branches", BRANCHES, false).expect("plain build"), usize::MAX, |_| {});
    let placed = run(&build("branches", BRANCHES, true).expect("placed build"), usize::MAX, |_| {});
    assert_eq!(plain.out, "30064771845 0\n");
    assert_eq!(placed.out, plain.out);
}

const HUGE: &str = r#"var FRAMES: Buf = bytes.buf(2)

effect fn main() -> Unit = {
  bytes.put_int(FRAMES, 1, 9, U8)
  let a = bytes.try_grow(FRAMES, 6442450944)
  bytes.put_int(FRAMES, 6442450940, 1234567, I32Le)
  bytes.put_int(FRAMES, 4294967300, -2, I64Be)
  var out = bytes.buf(8)
  bytes.copy_from(out, FRAMES, 0, 4294967300, 8)
  bytes.copy_from(FRAMES, out, 5000000000, 0, 8)
  bytes.copy_within(FRAMES, 5000000000, 5000000008, 16)
  let n = bytes.len(FRAMES)
  let back = bytes.try_get_int(FRAMES, n - 6, I32Le) ?? 0
  let past = bytes.try_get_int(FRAMES, n - 1, U16Le) ?? 7
  println("${a} ${n} ${bytes.get_int(FRAMES, 1, U8)} ${back} ${bytes.get_int(out, 0, I64Be)} ${bytes.get_int(FRAMES, 16, I64Be)} ${bytes.get_int(FRAMES, 5000000000, I64Be)} ${past}")
}
"#;

#[test]
fn a_placed_buf_in_a_wide_memory_reads_writes_and_copies_as_in_the_first() {
    let plain = run(&build("parity", PARITY, false).expect("plain build"), usize::MAX, |_| {});
    let wide = run(&build_wide("parity", PARITY).expect("wide build"), usize::MAX, |_| {});
    assert_eq!(wide.out, plain.out);
    let names: Vec<&str> = wide.sizes.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["memory", "buf:FRAMES", "buf:SIDE"]);
    let branches = run(&build_wide("branches", BRANCHES).expect("wide build"), usize::MAX, |_| {});
    assert_eq!(branches.out, "30064771845 0\n");
}

#[test]
fn a_placed_buf_in_a_wide_memory_grows_past_four_gibibytes() {
    let wide = run(&build_wide("huge", HUGE).expect("wide build"), usize::MAX, |_| {});
    assert_eq!(wide.out, "true 6442450946 9 1234567 -2 -2 -2 7\n");
    assert!(size_of(&wide, "buf:FRAMES") >= 6_442_450_946);
    assert!(size_of(&wide, "memory") < 64 << 20, "the first memory grew to {}", size_of(&wide, "memory"));
}

#[test]
fn a_placed_buf_in_a_wide_memory_stays_as_it_was_when_the_host_refuses_its_growth() {
    let wide = run(&build_wide("refused", REFUSED_GROWTH).expect("wide build"), 64 << 20, |_| {});
    assert_eq!(wide.out, "false true 1000003 7 0\n");
}
