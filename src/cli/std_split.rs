use std::path::{Path, PathBuf};

pub(super) struct StdSplit {
    pub sysroot: PathBuf,
    pub object: PathBuf,
}

impl StdSplit {
    pub(super) fn rustc_args(&self) -> Vec<String> {
        vec![
            "--sysroot".to_string(),
            self.sysroot.display().to_string(),
            "-C".to_string(),
            format!("link-arg={}", self.object.display()),
        ]
    }
}

const SPLIT_FORMAT: u32 = 1;

const TOOLS: [&str; 6] = ["llvm-ar", "llvm-objcopy", "llvm-dis", "llvm-as", "opt", "llc"];

const SHARED_TLS: &[&str] = &["9panicking11panic_count17LOCAL_PANIC_COUNT", "RUST_STD_INTERNAL_VAL"];

struct Cut {
    what: &'static str,
    segments: &'static [&'static str],
}

const CUTS: [Cut; 2] = [
    Cut {
        what: "<BacktraceLock::print::DisplayBacktrace as Display>::fmt",
        segments: &["3sys9backtrace", "13BacktraceLock5print", "16DisplayBacktrace", "7Display3fmt"],
    },
    Cut {
        what: "<backtrace_rs::symbolize::gimli::Cache>::with_global::<resolve::{closure}>",
        segments: &["12backtrace_rs9symbolize5gimli", "5Cache11with_global", "7resolve"],
    },
];

pub(super) fn release_std_split() -> Option<&'static StdSplit> {
    static SPLIT: std::sync::OnceLock<Option<StdSplit>> = std::sync::OnceLock::new();
    SPLIT
        .get_or_init(|| {
            if !cfg!(target_os = "linux")
                || almide_base::env::flag("ALMIDE_RELEASE_STD_UNSPLIT")
                || super::native_target::cross_target().is_some()
            {
                return None;
            }
            match ensure_split() {
                Ok(split) => split,
                Err(e) => {
                    if almide_base::env::flag("ALMIDE_DEBUG_STD_SPLIT") {
                        crate::err(&format!("almide: release std split unavailable: {e}"));
                    }
                    None
                }
            }
        })
        .as_ref()
}

struct Toolchain {
    sysroot: PathBuf,
    host: String,
}

impl Toolchain {
    fn detect() -> Result<Self, String> {
        let rustc = crate::find_rustc();
        let out = std::process::Command::new(&rustc)
            .args(["--print", "sysroot"])
            .output()
            .map_err(|e| format!("rustc --print sysroot: {e}"))?;
        if !out.status.success() {
            return Err("rustc --print sysroot failed".to_string());
        }
        let sysroot = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
        let host = super::crate_inputs::toolchain_identity()
            .split('|')
            .find_map(|l| l.strip_prefix("host: "))
            .ok_or("rustc -vV names no host")?
            .to_string();
        Ok(Toolchain { sysroot, host })
    }
    fn target_dir(&self) -> PathBuf {
        self.sysroot.join("lib").join("rustlib").join(&self.host)
    }
    fn lib_dir(&self) -> PathBuf {
        self.target_dir().join("lib")
    }
    fn tool(&self, name: &str) -> PathBuf {
        self.target_dir().join("bin").join(name)
    }
}

fn ensure_split() -> Result<Option<StdSplit>, String> {
    let tc = Toolchain::detect()?;
    if let Some(missing) = TOOLS.iter().find(|t| !tc.tool(t).exists()) {
        return Err(format!("{missing} not found (rustup component add llvm-tools)"));
    }
    let std_rlib = single_std_rlib(&tc.lib_dir())?;
    let rlib_len = std::fs::metadata(&std_rlib).map_err(|e| format!("{}: {e}", std_rlib.display()))?.len();
    let key = format!(
        "{:016x}",
        super::hash64(
            format!("{SPLIT_FORMAT}|{}|{}|{rlib_len}", super::crate_inputs::toolchain_identity(), std_rlib.display())
                .as_bytes()
        )
    );
    let dir = super::build_dir::cache_base().join(format!("{}stdsplit-{key}", super::build_dir::RTLIB_DIR_PREFIX));
    let ready = dir.join("READY");
    let failed = dir.join("FAILED");
    let split = || StdSplit { sysroot: dir.join("sysroot"), object: dir.join("backtrace.o") };
    let use_ready = |s: StdSplit| {
        super::build_dir::touch_used(&ready);
        Ok(Some(s))
    };
    if ready.exists() {
        return use_ready(split());
    }
    if failed.exists() {
        return Ok(None);
    }
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let _lock = super::build_dir::BuildDirLock::acquire(&dir)?;
    if ready.exists() {
        return use_ready(split());
    }
    if failed.exists() {
        return Ok(None);
    }
    match build_split(&tc, &std_rlib, &dir) {
        Ok(()) => {
            std::fs::write(&ready, b"").map_err(|e| format!("{}: {e}", ready.display()))?;
            let _ = std::fs::remove_dir_all(dir.join("work"));
            Ok(Some(split()))
        }
        Err(e) => {
            let _ = std::fs::write(&failed, e.as_bytes());
            let _ = std::fs::remove_dir_all(dir.join("work"));
            Err(e)
        }
    }
}

fn single_std_rlib(lib: &Path) -> Result<PathBuf, String> {
    let found: Vec<PathBuf> = std::fs::read_dir(lib)
        .map_err(|e| format!("{}: {e}", lib.display()))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let n = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            n.starts_with("libstd-") && n.ends_with(".rlib")
        })
        .collect();
    match found.as_slice() {
        [one] => Ok(one.clone()),
        _ => Err(format!("expected one libstd rlib in {}, found {}", lib.display(), found.len())),
    }
}

fn run(cmd: &mut std::process::Command) -> Result<std::process::Output, String> {
    let out = cmd.output().map_err(|e| format!("{cmd:?}: {e}"))?;
    if out.status.success() {
        Ok(out)
    } else {
        Err(format!("{cmd:?} failed: {}", String::from_utf8_lossy(&out.stderr).chars().take(2000).collect::<String>()))
    }
}

fn build_split(tc: &Toolchain, std_rlib: &Path, dir: &Path) -> Result<(), String> {
    let work = dir.join("work");
    let _ = std::fs::remove_dir_all(&work);
    let _ = std::fs::remove_dir_all(dir.join("sysroot"));
    std::fs::create_dir_all(&work).map_err(|e| format!("{}: {e}", work.display()))?;
    let (names, shared) = build_sysroot(tc, std_rlib, dir, &work)?;
    build_object(tc, &work, &names, &shared, &dir.join("backtrace.o"))?;
    probe(tc, dir, &work)
}

fn build_sysroot(tc: &Toolchain, std_rlib: &Path, dir: &Path, work: &Path) -> Result<(Vec<String>, String), String> {
    let target = dir.join("sysroot").join("lib").join("rustlib").join(&tc.host);
    let lib = target.join("lib");
    std::fs::create_dir_all(&lib).map_err(|e| format!("{}: {e}", lib.display()))?;
    for entry in std::fs::read_dir(tc.target_dir()).map_err(|e| format!("{}: {e}", tc.target_dir().display()))?.flatten() {
        if entry.file_name() != "lib" {
            symlink(&entry.path(), &target.join(entry.file_name()))?;
        }
    }
    for entry in std::fs::read_dir(tc.lib_dir()).map_err(|e| format!("{}: {e}", tc.lib_dir().display()))?.flatten() {
        if entry.path() != std_rlib {
            symlink(&entry.path(), &lib.join(entry.file_name()))?;
        }
    }

    let rlib_dir = work.join("rlib");
    std::fs::create_dir_all(&rlib_dir).map_err(|e| format!("{}: {e}", rlib_dir.display()))?;
    let listed = run(std::process::Command::new(tc.tool("llvm-ar")).arg("t").arg(std_rlib))?;
    let members: Vec<String> = String::from_utf8_lossy(&listed.stdout).lines().map(str::to_string).collect();
    run(std::process::Command::new(tc.tool("llvm-ar")).arg("x").arg(std_rlib).current_dir(&rlib_dir))?;
    let mut names: Vec<Option<String>> = vec![None; CUTS.len()];
    let mut shared: Option<String> = None;
    for member in members.iter().filter(|m| m.ends_with(".o")) {
        let obj = rlib_dir.join(member);
        let bc = work.join(format!("{member}.bc"));
        let ll = work.join(format!("{member}.ll"));
        run(std::process::Command::new(tc.tool("llvm-objcopy")).arg(format!("--dump-section=.llvmbc={}", bc.display())).arg(&obj))?;
        run(std::process::Command::new(tc.tool("llvm-dis")).arg(&bc).arg("-o").arg(&ll))?;
        let text = std::fs::read_to_string(&ll).map_err(|e| format!("{}: {e}", ll.display()))?;
        let mut patched = text;
        let mut touched = false;
        if let Some(name) = find_global(&patched, SHARED_TLS)? {
            if shared.is_some() {
                return Err("the panic count is defined in two of libstd's objects".to_string());
            }
            patched = keep_global(&patched, &name)?;
            shared = Some(name);
            touched = true;
        }
        for (i, cut) in CUTS.iter().enumerate() {
            let Some(name) = find_define(&patched, cut)? else { continue };
            if names[i].is_some() {
                return Err(format!("{} is defined in two of libstd's objects", cut.what));
            }
            patched = declare_instead(&patched, &name)?;
            names[i] = Some(name);
            touched = true;
        }
        if touched {
            std::fs::write(&ll, &patched).map_err(|e| format!("{}: {e}", ll.display()))?;
            let bc2 = work.join(format!("{member}.split.bc"));
            run(std::process::Command::new(tc.tool("llvm-as")).arg(&ll).arg("-o").arg(&bc2))?;
            run(std::process::Command::new(tc.tool("llvm-objcopy"))
                .arg(format!("--update-section=.llvmbc={}", bc2.display()))
                .arg(&obj))?;
        }
    }
    let names: Vec<String> = names
        .into_iter()
        .zip(CUTS.iter())
        .map(|(n, cut)| n.ok_or_else(|| format!("{} is not in libstd's bitcode", cut.what)))
        .collect::<Result<_, _>>()?;
    let shared = shared.ok_or("the panic count is not in libstd's bitcode")?;
    let out = lib.join(std_rlib.file_name().ok_or("libstd has no file name")?);
    run(std::process::Command::new(tc.tool("llvm-ar")).arg("rcs").arg(&out).args(&members).current_dir(&rlib_dir))?;
    Ok((names, shared))
}

#[cfg(unix)]
fn symlink(from: &Path, to: &Path) -> Result<(), String> {
    std::os::unix::fs::symlink(from, to).map_err(|e| format!("symlink {}: {e}", to.display()))
}

#[cfg(not(unix))]
fn symlink(_from: &Path, to: &Path) -> Result<(), String> {
    Err(format!("no symlinks on this host ({})", to.display()))
}

fn build_object(tc: &Toolchain, work: &Path, names: &[String], shared: &str, out: &Path) -> Result<(), String> {
    let src = work.join("seed.rs");
    std::fs::write(&src, "fn main() { println!(\"{}\", std::env::args().count()); }\n").map_err(|e| format!("{e}"))?;
    let seed_dir = work.join("seed");
    std::fs::create_dir_all(&seed_dir).map_err(|e| format!("{}: {e}", seed_dir.display()))?;
    run(std::process::Command::new(crate::find_rustc())
        .arg(&src)
        .args(["--edition", "2021", "-C", "opt-level=3", "-C", "lto=fat", "-C", "codegen-units=1", "-C", "save-temps"])
        .arg("-o")
        .arg(seed_dir.join("seed"))
        .current_dir(&seed_dir))?;
    let input = std::fs::read_dir(&seed_dir)
        .map_err(|e| format!("{e}"))?
        .flatten()
        .map(|e| e.path())
        .find(|p| p.to_string_lossy().ends_with(".lto.input.bc"))
        .ok_or("the seed build left no .lto.input.bc")?;
    let ll = work.join("merged.ll");
    run(std::process::Command::new(tc.tool("llvm-dis")).arg(&input).arg("-o").arg(&ll))?;
    let text = std::fs::read_to_string(&ll).map_err(|e| format!("{}: {e}", ll.display()))?;
    let mut kept = String::with_capacity(text.len());
    let mut exported = vec![false; names.len()];
    let mut referenced = false;
    for line in text.lines() {
        if global_name(line) == Some(shared) {
            kept.push_str(&external_global(line)?);
            kept.push('\n');
            referenced = true;
            continue;
        }
        if ["@llvm.used = ", "@llvm.compiler.used = ", "@llvm.global_ctors = ", "@llvm.global_dtors = "]
            .iter()
            .any(|p| line.starts_with(p))
        {
            continue;
        }
        if let Some(i) = names.iter().position(|n| defines(line, n)) {
            kept.push_str(&format!("define weak hidden {}", strip_linkage(line)));
            exported[i] = true;
        } else if line.starts_with("attributes #") && line.contains("\"target-cpu\"") {
            kept.push_str(&line.replacen("= { ", "= { optsize ", 1));
        } else {
            kept.push_str(line);
        }
        kept.push('\n');
    }
    if exported.iter().any(|e| !e) || !referenced {
        return Err("a cut function or the panic count is missing from the seed's LTO input".to_string());
    }
    std::fs::write(&ll, kept).map_err(|e| format!("{}: {e}", ll.display()))?;
    let bc = work.join("merged.bc");
    run(std::process::Command::new(tc.tool("llvm-as")).arg(&ll).arg("-o").arg(&bc))?;
    let opt_bc = work.join("backtrace.bc");
    run(std::process::Command::new(tc.tool("opt"))
        .arg("-passes=internalize,globaldce,default<O2>")
        .arg(format!("-internalize-public-api-list={}", names.join(",")))
        .arg(&bc)
        .arg("-o")
        .arg(&opt_bc))?;
    run(std::process::Command::new(tc.tool("llc"))
        .args(["-O2", "-filetype=obj", "-relocation-model=pic", "-function-sections", "-data-sections"])
        .arg(&opt_bc)
        .arg("-o")
        .arg(out))?;
    Ok(())
}

fn probe(_tc: &Toolchain, dir: &Path, work: &Path) -> Result<(), String> {
    let src = work.join("probe.rs");
    std::fs::write(
        &src,
        "#[inline(never)] fn inner(v: &[i64], i: usize) -> i64 { v[i] }\n\
         #[inline(never)] fn outer(n: usize) -> i64 { let v = vec![1, 2, 3]; inner(&v, n + 7) }\n\
         fn main() { println!(\"start\"); let n = std::env::args().count(); println!(\"{}\", outer(n)); }\n",
    )
    .map_err(|e| format!("{e}"))?;
    let split = StdSplit { sysroot: dir.join("sysroot"), object: dir.join("backtrace.o") };
    let build = |out: &Path, extra: &[String]| {
        run(std::process::Command::new(crate::find_rustc())
            .arg(&src)
            .args(["--edition", "2021", "-C", "opt-level=3", "-C", "lto=fat", "-C", "codegen-units=1", "-C", "strip=debuginfo"])
            .args(extra)
            .arg("-o")
            .arg(out))
    };
    let plain = work.join("probe-plain");
    let cut = work.join("probe-split");
    build(&plain, &[])?;
    build(&cut, &split.rustc_args())?;
    for setting in [None, Some("0"), Some("1"), Some("full")] {
        let (a, b) = (panic_output(&plain, setting)?, panic_output(&cut, setting)?);
        if a != b {
            return Err(format!("the probe's panic output differs under RUST_BACKTRACE={setting:?}:\n--- plain\n{a}\n--- split\n{b}"));
        }
    }
    Ok(())
}

fn panic_output(bin: &Path, setting: Option<&str>) -> Result<String, String> {
    let mut cmd = std::process::Command::new(bin);
    cmd.env_remove("RUST_BACKTRACE").env_remove("RUST_LIB_BACKTRACE");
    if let Some(s) = setting {
        cmd.env("RUST_BACKTRACE", s);
    }
    let out = cmd.output().map_err(|e| format!("{}: {e}", bin.display()))?;
    Ok(format!(
        "status={:?}\n{}\n{}",
        out.status.code(),
        String::from_utf8_lossy(&out.stdout),
        normalize_panic_text(&String::from_utf8_lossy(&out.stderr))
    ))
}

fn normalize_panic_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find("0x") {
        out.push_str(&rest[..i]);
        let tail = &rest[i + 2..];
        let n = tail.bytes().take_while(u8::is_ascii_hexdigit).count();
        out.push_str(if n > 0 { "0xADDR" } else { "0x" });
        rest = &tail[n..];
    }
    out.push_str(rest);
    out.lines()
        .map(|l| match (l.find("' ("), l.find(") panicked")) {
            (Some(a), Some(b)) if a < b && l.starts_with("thread '") => format!("{}' (TID{}", &l[..a], &l[b..]),
            _ => l.to_string(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn global_name(line: &str) -> Option<&str> {
    let rest = line.strip_prefix('@')?;
    let end = rest.find(" = ")?;
    let name = &rest[..end];
    let tail = &rest[end + 3..];
    (tail.contains(" global ") || tail.starts_with("global ")).then_some(name.trim_matches('"'))
}

fn find_global(text: &str, segments: &[&str]) -> Result<Option<String>, String> {
    let mut hits = text
        .lines()
        .filter(|l| l.contains("thread_local") && !l.contains("= external "))
        .filter_map(global_name)
        .filter(|n| segments.iter().all(|s| n.contains(s)));
    let first = hits.next().map(str::to_string);
    if hits.next().is_some() {
        return Err("the panic count matches more than one thread-local".to_string());
    }
    Ok(first)
}

fn keep_global(text: &str, name: &str) -> Result<String, String> {
    let mut out = String::with_capacity(text.len() + 128);
    let (mut defined, mut listed) = (false, false);
    for line in text.lines() {
        if global_name(line) == Some(name) {
            let (head, tail) = line.split_once(" = ").ok_or("malformed global")?;
            let mut tail = tail;
            loop {
                let w = tail.split(' ').next().unwrap_or("");
                if matches!(w, "internal" | "private" | "hidden" | "dso_local") {
                    tail = tail[w.len()..].trim_start();
                } else {
                    break;
                }
            }
            out.push_str(&format!("{head} = hidden {tail}"));
            defined = true;
        } else if let Some(rest) = line.strip_prefix("@llvm.used = appending global [") {
            let (n, rest) = rest.split_once(" x ptr] [").ok_or("malformed @llvm.used")?;
            let n: usize = n.parse().map_err(|_| "malformed @llvm.used count")?;
            out.push_str(&format!("@llvm.used = appending global [{} x ptr] [ptr @{name}, {rest}", n + 1));
            listed = true;
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    if !defined {
        return Err(format!("{name} has no definition"));
    }
    if !listed {
        out.push_str(&format!("@llvm.used = appending global [1 x ptr] [ptr @{name}], section \"llvm.metadata\"\n"));
    }
    Ok(out)
}

fn external_global(line: &str) -> Result<String, String> {
    let (head, tail) = line.split_once(" = ").ok_or("malformed global")?;
    let tls = tail.split(' ').find(|w| w.starts_with("thread_local")).ok_or("not a thread-local")?;
    let after = tail.split_once(" global ").ok_or("malformed global")?.1;
    let ty = leading_type(after).ok_or("cannot read the global's type")?;
    let align = tail
        .split(", ")
        .find_map(|p| p.strip_prefix("align "))
        .map(|a| format!(", align {}", a.split_whitespace().next().unwrap_or("8")))
        .unwrap_or_default();
    Ok(format!("{head} = external hidden {tls} global {ty}{align}"))
}

fn leading_type(s: &str) -> Option<&str> {
    let mut depth = 0i32;
    for (i, c) in s.char_indices() {
        match c {
            '<' | '{' | '[' => depth += 1,
            '>' | '}' | ']' => {
                depth -= 1;
                if depth == 0 && !(c == '}' && s[i + 1..].starts_with('>')) {
                    return Some(&s[..=i]);
                }
            }
            ' ' if depth == 0 => return Some(&s[..i]),
            _ => {}
        }
    }
    None
}

fn define_name(line: &str) -> Option<&str> {
    if !line.starts_with("define ") {
        return None;
    }
    let at = line.find(" @")? + 2;
    let rest = &line[at..];
    let rest = rest.strip_prefix('"').unwrap_or(rest);
    let end = rest.find(['(', '"'])?;
    Some(&rest[..end])
}

fn defines(line: &str, name: &str) -> bool {
    define_name(line) == Some(name)
}

fn find_define(text: &str, cut: &Cut) -> Result<Option<String>, String> {
    let mut hits = text
        .lines()
        .filter_map(define_name)
        .filter(|n| n.starts_with("_R") && cut.segments.iter().all(|s| n.contains(s)));
    let first = hits.next().map(str::to_string);
    if hits.next().is_some() {
        return Err(format!("{} matches more than one function", cut.what));
    }
    Ok(first)
}

fn strip_linkage(line: &str) -> &str {
    let mut rest = line.strip_prefix("define ").unwrap_or(line);
    loop {
        let word = rest.split(' ').next().unwrap_or("");
        if matches!(
            word,
            "internal" | "private" | "external" | "weak" | "weak_odr" | "linkonce" | "linkonce_odr" | "available_externally"
                | "hidden" | "protected" | "default" | "dso_local" | "dso_preemptable"
        ) {
            rest = rest[word.len()..].trim_start();
        } else {
            return rest;
        }
    }
}

fn declare_instead(text: &str, name: &str) -> Result<String, String> {
    let mut out = String::with_capacity(text.len());
    let mut lines = text.lines();
    let mut done = false;
    while let Some(line) = lines.next() {
        if !done && defines(line, name) {
            let head = strip_linkage(line).trim_end();
            let head = head.strip_suffix('{').unwrap_or(head).trim_end();
            out.push_str("declare hidden ");
            out.push_str(&declaration_head(head));
            out.push('\n');
            for body in lines.by_ref() {
                if body.starts_with('}') {
                    break;
                }
            }
            done = true;
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    if done { Ok(out) } else { Err(format!("{name} has no definition to declare")) }
}

fn declaration_head(head: &str) -> String {
    let words: Vec<&str> = head.split(' ').collect();
    let mut kept = Vec::with_capacity(words.len());
    let mut i = 0;
    while i < words.len() {
        let w = words[i];
        if w.starts_with('!') && !w.starts_with("!{") && i + 1 < words.len() && words[i + 1].starts_with('!') {
            i += 2;
        } else if w == "personality" && i + 2 < words.len() {
            i += 3;
        } else if w == "comdat" || w.starts_with("comdat(") {
            i += 1;
        } else {
            kept.push(w);
            i += 1;
        }
    }
    kept.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEF: &str = "define internal fastcc void @_RINvMs0_NtNtNtCs8_3std12backtrace_rs9symbolize5gimliNtB6_5Cache11with_globalNCNvB6_7resolves_0EBc_(ptr %0, ptr %1) unnamed_addr #4 personality ptr @rust_eh_personality !dbg !93 !guid !6567 {";

    #[test]
    fn a_definition_becomes_a_hidden_declaration_without_attachments() {
        let text = format!("x\n{DEF}\nstart:\n  ret void\n}}\ny\n");
        let name = define_name(DEF).unwrap();
        let out = declare_instead(&text, name).unwrap();
        assert_eq!(
            out,
            "x\ndeclare hidden fastcc void @_RINvMs0_NtNtNtCs8_3std12backtrace_rs9symbolize5gimliNtB6_5Cache11with_globalNCNvB6_7resolves_0EBc_(ptr %0, ptr %1) unnamed_addr #4\ny\n"
        );
    }

    #[test]
    fn the_cut_is_found_by_its_path_segments_and_must_be_unique() {
        let text = format!("{DEF}\n}}\n");
        assert!(find_define(&text, &CUTS[1]).unwrap().is_some());
        assert!(find_define(&text, &CUTS[0]).unwrap().is_none());
        let twice = format!("{DEF}\n}}\n{}\n}}\n", DEF.replace("s_0EBc_", "s_1EBc_"));
        assert!(find_define(&twice, &CUTS[1]).is_err());
    }

    const TLS: &str = "@_RNvNCNKNvNtNtCs8_3std9panicking11panic_count17LOCAL_PANIC_COUNT0s_023___RUST_STD_INTERNAL_VAL = internal thread_local unnamed_addr global <{ [9 x i8], [7 x i8] }> <{ [9 x i8] zeroinitializer, [7 x i8] undef }>, align 8, !guid !34";

    #[test]
    fn the_panic_count_is_kept_a_symbol_in_std_and_referenced_from_the_object() {
        let text = format!("{TLS}\n@llvm.used = appending global [1 x ptr] [ptr @a], section \"llvm.metadata\", !guid !9\n");
        let name = find_global(&text, SHARED_TLS).unwrap().unwrap();
        let kept = keep_global(&text, &name).unwrap();
        assert!(kept.contains(&format!("{name} = hidden thread_local unnamed_addr global")), "{kept}");
        assert!(kept.contains(&format!("@llvm.used = appending global [2 x ptr] [ptr @{name}, ptr @a]")), "{kept}");
        assert_eq!(
            external_global(TLS).unwrap(),
            format!("@{name} = external hidden thread_local global <{{ [9 x i8], [7 x i8] }}>, align 8")
        );
    }

    #[test]
    fn linkage_words_are_stripped_from_the_head() {
        assert_eq!(strip_linkage("define internal hidden fastcc void @f() {"), "fastcc void @f() {");
        assert_eq!(strip_linkage("define noundef zeroext i1 @g(ptr %0) {"), "noundef zeroext i1 @g(ptr %0) {");
    }

    #[test]
    fn panic_text_normalizes_thread_ids_and_addresses() {
        let s = "thread 'main' (9417) panicked at pan.rs:1:57:\n   0:     0x5958bbc92459 - main";
        assert_eq!(normalize_panic_text(s), "thread 'main' (TID) panicked at pan.rs:1:57:\n   0:     0xADDR - main");
    }
}
