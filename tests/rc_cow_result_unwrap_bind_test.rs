use std::path::Path;
use std::process::Command;

fn almide_bin() -> String {
    if let Ok(bin) = std::env::var("ALMIDE_BIN") {
        return bin;
    }
    let release = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/release/almide");
    if release.exists() {
        return release.to_str().unwrap().to_string();
    }
    let debug = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/debug/almide");
    if debug.exists() {
        return debug.to_str().unwrap().to_string();
    }
    "almide".to_string()
}

struct Row {
    tag: &'static str,
    imports: &'static [&'static str],
    call: &'static str,
}

const ROWS: &[Row] = &[
    Row { tag: "base64.decode", imports: &["base64"], call: "base64.decode(\"AQI=\")" },
    Row { tag: "base64.decode_url", imports: &["base64"], call: "base64.decode_url(\"AQI=\")" },
    Row { tag: "hex.decode", imports: &["hex"], call: "hex.decode(\"0102\")" },
    Row { tag: "fs.read_bytes", imports: &["fs"], call: "fs.read_bytes(\"/nonexistent/2497\")" },
    Row { tag: "io.read", imports: &["io", "net"], call: "io.read(net.tcp_connect(\"127.0.0.1\", 9)!, 1)" },
    Row { tag: "io.read_exact", imports: &["io"], call: "io.read_exact(io.stdin()!, 1)" },
    Row { tag: "io.read_to_end", imports: &["io"], call: "io.read_to_end(io.stdin()!)" },
    Row {
        tag: "net.tcp_read_timeout",
        imports: &["net"],
        call: "net.tcp_read_timeout(net.tcp_connect(\"127.0.0.1\", 9)!, 1, 1)",
    },
    Row { tag: "unix.shm_read", imports: &["unix"], call: "unix.shm_read(unix.shm_create(1)!, 0, 1)" },
    Row { tag: "zlib.compress", imports: &["zlib"], call: "zlib.compress(bytes.from_list([1, 2]))" },
    Row { tag: "zlib.compress_level", imports: &["zlib"], call: "zlib.compress_level(bytes.from_list([1, 2]), 9)" },
    Row { tag: "zlib.decompress", imports: &["zlib"], call: "zlib.decompress(bytes.from_list([1, 2]))" },
    Row { tag: "zlib.deflate", imports: &["zlib"], call: "zlib.deflate(bytes.from_list([1, 2]))" },
    Row { tag: "zlib.deflate_level", imports: &["zlib"], call: "zlib.deflate_level(bytes.from_list([1, 2]), 9)" },
    Row { tag: "zlib.inflate", imports: &["zlib"], call: "zlib.inflate(bytes.from_list([1, 2]))" },
    Row { tag: "zlib.gzip", imports: &["zlib"], call: "zlib.gzip(bytes.from_list([1, 2]))" },
    Row { tag: "zlib.gunzip", imports: &["zlib"], call: "zlib.gunzip(bytes.from_list([1, 2]))" },
];

const OPTION_ROW: Row = Row {
    tag: "fs.read_bytes_if_exists",
    imports: &["fs"],
    call: "fs.read_bytes_if_exists(\"/nonexistent/2497\")",
};

fn program(rows: &[&Row]) -> String {
    let mut imports: Vec<&str> = rows.iter().flat_map(|r| r.imports.iter().copied()).collect();
    imports.sort();
    imports.dedup();
    let mut src = String::new();
    for m in imports {
        src.push_str(&format!("import {m}\n"));
    }
    src.push_str("\neffect fn main() -> Unit = {\n");
    for (i, r) in rows.iter().enumerate() {
        if r.tag == OPTION_ROW.tag {
            src.push_str(&format!("  let b{i} = {}!\n  println(\"${{option.is_some(b{i})}}\")\n", r.call));
        } else {
            src.push_str(&format!("  let b{i} = {}!\n  println(int.to_string(bytes.len(b{i})))\n", r.call));
        }
    }
    src.push_str("}\n");
    src
}

fn native_build(tag: &str, src: &str) -> Result<(), String> {
    let dir = std::env::temp_dir().join(format!("almide-2497-{}-{}", tag.replace('.', "_"), std::process::id()));
    std::fs::create_dir_all(&dir).expect("mk temp dir");
    let path = dir.join("p.almd");
    let bin = dir.join("p");
    std::fs::write(&path, src).expect("write source");
    let out = Command::new(almide_bin())
        .arg("build")
        .arg(&path)
        .arg("-o")
        .arg(&bin)
        .output()
        .expect("spawn almide build");
    let _ = std::fs::remove_dir_all(&dir);
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "stdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ))
    }
}

#[test]
fn every_result_bytes_fn_binds_through_bang_and_builds_natively() {
    let all: Vec<&Row> = ROWS.iter().chain(std::iter::once(&OPTION_ROW)).collect();
    if native_build("family", &program(&all)).is_ok() {
        return;
    }
    let mut failed = Vec::new();
    for r in &all {
        if let Err(out) = native_build(r.tag, &program(&[r])) {
            failed.push(format!("--- {}\n{out}", r.tag));
        }
    }
    assert!(
        !failed.is_empty(),
        "the combined program failed to build but every row builds alone — a cross-row interaction"
    );
    panic!(
        "`let b = f(...)!` over a Result[Bytes, _] stdlib fn must build natively (#2497); {} row(s) failed:\n{}",
        failed.len(),
        failed.join("\n")
    );
}
