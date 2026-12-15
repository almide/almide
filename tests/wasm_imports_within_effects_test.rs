use std::collections::BTreeSet;

use almide::wasm_route::{route_wasm, ModuleSource, RouteOptions};
use almide_wasm::cert_project::{cap, fs_call_ops, op_caps};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn almide_bin() -> String {
    std::env::var("ALMIDE_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_almide").to_string())
}

const BASE: &[&str] = &["fd_write", "proc_exit", "clock_time_get"];

const BY_EFFECT: &[(&str, &[&str])] = &[
    ("FS.read", FILE_AND_STDIN),
    ("FS.write", FILE_AND_STDIN_WITH_TEMP_NAMES),
    ("IO.stdin", FILE_AND_STDIN),
    ("IO.stdout", &[]),
    ("IO.stderr", &[]),
    ("Abort", &[]),
    ("Env.read", &["environ_get", "environ_sizes_get", "args_get", "args_sizes_get"]),
    ("Env.write", &["environ_get", "environ_sizes_get", "args_get", "args_sizes_get"]),
    ("Rand", &["random_get"]),
    ("Time", &[]),
    ("Fan", &[]),
];

const FILE_AND_STDIN_WITH_TEMP_NAMES: &[&str] = &[
    "fd_read",
    "fd_close",
    "fd_filestat_get",
    "fd_prestat_get",
    "fd_prestat_dir_name",
    "fd_readdir",
    "path_open",
    "path_filestat_get",
    "path_create_directory",
    "path_remove_directory",
    "path_unlink_file",
    "path_rename",
    "environ_get",
    "environ_sizes_get",
    "random_get",
];

const FILE_AND_STDIN: &[&str] = &[
    "fd_read",
    "fd_close",
    "fd_filestat_get",
    "fd_prestat_get",
    "fd_prestat_dir_name",
    "fd_readdir",
    "path_open",
    "path_filestat_get",
    "path_create_directory",
    "path_remove_directory",
    "path_unlink_file",
    "path_rename",
    "environ_get",
    "environ_sizes_get",
];

const BASE_CAPS: &[u32] = &[cap::STDOUT, cap::CLOCK];

const CAPS_BY_EFFECT: &[(&str, &[u32])] = &[
    ("FS.read", &[cap::FS_READ, cap::FS_WRITE, cap::STDIN, cap::ENV]),
    ("FS.write", &[cap::FS_READ, cap::FS_WRITE, cap::STDIN, cap::ENV, cap::ENTROPY]),
    ("IO.stdin", &[cap::FS_READ, cap::FS_WRITE, cap::STDIN]),
    ("IO.stdout", &[]),
    ("IO.stderr", &[]),
    ("Abort", &[]),
    ("Env.read", &[cap::ENV]),
    ("Env.write", &[cap::ENV]),
    ("Rand", &[cap::ENTROPY]),
    ("Time", &[cap::CLOCK]),
    ("Net.fetch", &[cap::NET]),
    ("Net.listen", &[cap::NET]),
    ("Proc", &[cap::PROC]),
    ("Fan", &[]),
];

const CONSOLE_ONLY: &[&str] = &["IO.stdout", "IO.stderr", "Abort"];

const FILE_LEAVES: &[&str] = &["FS.read", "FS.write", "IO.stdin"];

const FILE_SYSTEM: &[&str] = &["path_open", "fd_prestat_get", "fd_readdir", "fd_filestat_get", "path_filestat_get"];

fn effects(bin: &str, src: &Path) -> Result<BTreeSet<String>, String> {
    let o = Command::new(bin)
        .args(["check", "--effects", src.to_str().expect("utf8")])
        .stdin(Stdio::null())
        .output()
        .expect("almide runs");
    let text = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    if !o.status.success() || !text.contains("functions:") {
        return Err(format!("no effect report (exit {:?}):\n{text}", o.status.code()));
    }
    let mut out = BTreeSet::new();
    for line in text.lines() {
        let Some((_, rest)) = line.split_once("→ {") else { continue };
        let Some((set, _)) = rest.split_once('}') else { continue };
        out.extend(set.split(',').map(str::trim).filter(|e| !e.is_empty()).map(String::from));
    }
    Ok(out)
}

fn imports(bytes: &[u8]) -> Result<BTreeSet<String>, String> {
    let mut out = BTreeSet::new();
    for payload in wasmparser::Parser::new(0).parse_all(bytes) {
        if let wasmparser::Payload::ImportSection(reader) = payload.map_err(|e| e.to_string())? {
            for imp in reader.into_imports() {
                let imp = imp.map_err(|e| e.to_string())?;
                out.insert(imp.name.to_string());
            }
        }
    }
    Ok(out)
}

fn allowed(effects: &BTreeSet<String>) -> BTreeSet<&'static str> {
    let mut out: BTreeSet<&'static str> = BASE.iter().copied().collect();
    for (eff, calls) in BY_EFFECT {
        if effects.contains(*eff) {
            out.extend(calls.iter().copied());
        }
    }
    out
}

fn allowed_caps(effects: &BTreeSet<String>) -> BTreeSet<u32> {
    let mut out: BTreeSet<u32> = BASE_CAPS.iter().copied().collect();
    for (eff, caps) in CAPS_BY_EFFECT {
        if effects.contains(*eff) {
            out.extend(caps.iter().copied());
        }
    }
    out
}

struct Row {
    name: String,
    effects: BTreeSet<String>,
    imports: BTreeSet<String>,
    raw_ops: Option<BTreeSet<i32>>,
}

fn measure(bin: &str, src: &Path, dir: &Path) -> Result<Row, String> {
    let name = src.file_stem().expect("stem").to_string_lossy().into_owned();
    let effects = effects(bin, src).map_err(|e| format!("{name}: {e}"))?;
    let wasm = dir.join(format!("{name}.wasm"));
    let o = Command::new(bin)
        .args(["build", src.to_str().expect("utf8"), "--target", "wasm", "-o", wasm.to_str().expect("utf8")])
        .stdin(Stdio::null())
        .output()
        .expect("almide runs");
    if !o.status.success() {
        return Err(format!("{name}: the wasm build failed:\n{}", String::from_utf8_lossy(&o.stderr)));
    }
    let bytes = std::fs::read(&wasm).map_err(|e| format!("{name}: {e}"))?;
    let imports = imports(&bytes).map_err(|e| format!("{name}: {e}"))?;
    let path = src.to_str().expect("utf8");
    let text = std::fs::read_to_string(src).map_err(|e| format!("{name}: {e}"))?;
    let opts = RouteOptions { library: true, ..RouteOptions::default() };
    let raw = route_wasm(path, &text, ModuleSource::Disk { dep_paths: &[] }, None, opts, &mut |_| {})
        .map_err(|e| format!("{name}: the in-process route failed: {e:?}"))?;
    let raw_ops = fs_call_ops(&raw.bytes).map_err(|e| format!("{name}: {e}"))?;
    Ok(Row { name, effects, imports, raw_ops })
}

#[cfg_attr(debug_assertions, ignore = "full corpus build — release-only (CI: commissioned wasm gates)")]
#[test]
fn every_shipped_module_imports_only_what_its_effects_allow() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("spec/wasm_cross");
    let mut fixtures: Vec<PathBuf> = std::fs::read_dir(&dir)
        .expect("spec/wasm_cross exists")
        .map(|e| e.expect("dir entry").path())
        .filter(|p| p.extension().is_some_and(|x| x == "almd"))
        .collect();
    fixtures.sort();
    let fixtures = almide_corpus::select(fixtures, "wasm_imports_within_effects", |p| {
        format!("spec/wasm_cross/{}", p.file_name().unwrap_or_default().to_string_lossy())
    });
    let full = almide_corpus::full_run();
    let tmp = tempfile::tempdir().expect("tempdir");
    let bin = almide_bin();
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get());
    let chunk = fixtures.len().div_ceil(workers).max(1);
    let rows: Vec<Result<Row, String>> = std::thread::scope(|s| {
        let handles: Vec<_> = fixtures
            .chunks(chunk)
            .map(|part| {
                let (bin, tmp) = (&bin, tmp.path());
                std::thread::Builder::new()
                    .stack_size(256 * 1024 * 1024)
                    .spawn_scoped(s, move || part.iter().map(|src| measure(bin, src, tmp)).collect::<Vec<_>>())
                    .expect("worker thread")
            })
            .collect();
        handles.into_iter().flat_map(|h| h.join().expect("worker")).collect()
    });

    let mut wrong: Vec<String> = Vec::new();
    let (mut pure, mut io_with_fs, mut io) = (0usize, 0usize, 0usize);
    for row in &rows {
        let row = match row {
            Ok(r) => r,
            Err(e) => {
                wrong.push(e.clone());
                continue;
            }
        };
        let ok = allowed(&row.effects);
        let extra: Vec<&String> = row.imports.iter().filter(|i| !ok.contains(i.as_str())).collect();
        if !extra.is_empty() {
            wrong.push(format!("{}: effects {:?} do not allow the import(s) {:?}", row.name, row.effects, extra));
        }
        match &row.raw_ops {
            None => wrong.push(format!("{}: an `fs_call` site's op is not a visible constant, so the embedded host cannot bound it", row.name)),
            Some(ops) => {
                let ok = allowed_caps(&row.effects);
                let over: Vec<(i32, u32)> = ops
                    .iter()
                    .flat_map(|&op| op_caps(op).iter().map(move |&c| (op, c)))
                    .filter(|(_, c)| !ok.contains(c))
                    .collect();
                if !over.is_empty() {
                    wrong.push(format!("{}: effects {:?} do not allow the in-process (op, capability) pair(s) {:?}", row.name, row.effects, over));
                }
            }
        }
        if row.effects.iter().all(|e| CONSOLE_ONLY.contains(&e.as_str())) {
            pure += 1;
        }
        if FILE_LEAVES.iter().any(|l| row.effects.contains(*l)) {
            io += 1;
            if FILE_SYSTEM.iter().any(|c| row.imports.contains(*c)) {
                io_with_fs += 1;
            }
        }
    }
    eprintln!(
        "wasm imports within effects: {} fixtures, {pure} with no effect, {io} with IO ({io_with_fs} importing the file system), {} wrong",
        rows.len(),
        wrong.len()
    );
    assert!(pure > if full { 600 } else { 0 }, "only {pure} effect-free fixtures were judged — the effect reader went blind");
    assert!(!full || io_with_fs >= 15, "only {io_with_fs} IO fixtures import the file system — the import reader went blind");
    assert!(wrong.is_empty(), "{} fixture(s):\n{}", wrong.len(), wrong.join("\n"));
}
