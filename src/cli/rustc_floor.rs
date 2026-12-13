pub(crate) const MIN_RUSTC: (u32, u32, u32) = (1, 97, 0);

pub(crate) fn min_rustc_string() -> String {
    let (a, b, c) = MIN_RUSTC;
    format!("{a}.{b}.{c}")
}

pub(crate) fn locate_rustc() -> String {
    if let Some(own) = toolchain_binary("rustc") {
        return own;
    }
    if version_output("rustc").is_some() {
        return "rustc".to_string();
    }
    let fallback = fallback_rustc(
        cfg!(windows),
        std::env::var_os("CARGO_HOME"),
        std::env::var_os("HOME"),
        std::env::var_os("USERPROFILE"),
    );
    match fallback {
        Some(p) if p.exists() => {
            let p = p.to_string_lossy().to_string();
            toolchain_binary(&p).unwrap_or(p)
        }
        _ => "rustc".to_string(),
    }
}

pub(crate) fn toolchain_binary(rustc: &str) -> Option<String> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static OWN: OnceLock<Mutex<HashMap<String, Option<String>>>> = OnceLock::new();
    let mut own = OWN.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    own.entry(rustc.to_owned())
        .or_insert_with(|| {
            let o = std::process::Command::new(rustc).args(["--print", "sysroot"]).output().ok()?;
            let sysroot = String::from_utf8_lossy(&o.stdout).trim().to_string();
            if !o.status.success() || sysroot.is_empty() {
                return None;
            }
            let p = std::path::Path::new(&sysroot).join("bin").join(format!("rustc{}", std::env::consts::EXE_SUFFIX));
            p.is_file().then(|| p.to_string_lossy().into_owned())
        })
        .clone()
}

pub(super) fn version_output(rustc: &str) -> Option<String> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static OUTPUTS: OnceLock<Mutex<HashMap<String, Option<String>>>> = OnceLock::new();
    let mut outputs = OUTPUTS.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    outputs.entry(rustc.to_owned()).or_insert_with(|| {
        std::process::Command::new(rustc).arg("-vV").output().ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
    }).clone()
}

pub(crate) fn fallback_rustc(
    windows: bool,
    cargo_home: Option<std::ffi::OsString>,
    home: Option<std::ffi::OsString>,
    userprofile: Option<std::ffi::OsString>,
) -> Option<std::path::PathBuf> {
    let nonempty = |v: Option<std::ffi::OsString>| v.filter(|v| !v.is_empty());
    let cargo_home = match nonempty(cargo_home) {
        Some(c) => std::path::PathBuf::from(c),
        None => {
            let home = if windows { nonempty(userprofile).or(nonempty(home)) } else { nonempty(home) };
            std::path::PathBuf::from(home?).join(".cargo")
        }
    };
    Some(cargo_home.join("bin").join(if windows { "rustc.exe" } else { "rustc" }))
}

pub(crate) fn parse_rustc_version(out: &str) -> Option<(u32, u32, u32)> {
    let v = out.split_whitespace().nth(1)?;
    let v = v.split(['-', '+']).next()?;
    let mut it = v.split('.').map(|p| p.parse::<u32>().ok());
    let r = (it.next()??, it.next()??, it.next()??);
    it.next().is_none().then_some(r)
}

pub(crate) fn judge(rustc: &str, out: &str) -> Result<(), String> {
    let need = min_rustc_string();
    match parse_rustc_version(out) {
        Some(found) if found >= MIN_RUSTC => Ok(()),
        Some((a, b, c)) => Err(format!(
            "error: rustc {a}.{b}.{c} is too old for a native build; Almide requires rustc {need} or newer\n  \
             --> {rustc}\n  \
             hint: run `rustup update` (or install rustc {need}+). Older toolchains miss std security fixes \
             a native Almide binary relies on (CVE-2024-24576, fixed in 1.77.2), and the generated code is \
             verified on {need}."
        )),
        None => Err(format!(
            "error: could not read the rustc version (`{rustc} -vV` printed {:?}); Almide requires rustc {need} or newer\n  \
             hint: run `rustup update`",
            out.trim()
        )),
    }
}

fn cargo_rustc() -> String {
    ["RUSTC", "CARGO_BUILD_RUSTC"]
        .iter()
        .find_map(|k| std::env::var_os(k).filter(|r| !r.is_empty()))
        .map(|r| r.to_string_lossy().into_owned())
        .map(|r| toolchain_binary(&r).unwrap_or(r))
        .unwrap_or_else(locate_rustc)
}

const RUSTC_WRAPPERS: &[&str] = &["RUSTC_WRAPPER", "CARGO_BUILD_RUSTC_WRAPPER", "RUSTC_WORKSPACE_WRAPPER", "CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER"];

pub(crate) fn require() -> Result<(), String> {
    static VERDICT: std::sync::OnceLock<Result<(), String>> = std::sync::OnceLock::new();
    VERDICT
        .get_or_init(|| {
            let mut candidates = vec![locate_rustc(), cargo_rustc()];
            candidates.dedup();
            for rustc in candidates {
                judge(&rustc, &version_output(&rustc).unwrap_or_default())?;
                if toolchain_binary(&rustc).as_deref() != Some(rustc.as_str()) {
                    return Err(format!(
                        "error: could not locate the toolchain behind `{rustc}` (`{rustc} --print sysroot` names no sysroot holding a rustc), so the rustc a native build runs cannot be judged against the floor rustc {}\n  \
                         hint: run `rustup update`, or set RUSTC to the toolchain's own rustc",
                        min_rustc_string()
                    ));
                }
            }
            Ok(())
        })
        .clone()
}

pub(crate) fn cargo_command() -> Result<std::process::Command, String> {
    require()?;
    let mut cmd = std::process::Command::new("cargo");
    cmd.env("RUSTC", cargo_rustc()).env_remove("CARGO_BUILD_RUSTC");
    for w in RUSTC_WRAPPERS {
        cmd.env(w, "");
    }
    Ok(cmd)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_stable_nightly_and_rejects_garbage() {
        assert_eq!(parse_rustc_version("rustc 1.96.0 (ac68faa20 2026-05-25)\n"), Some((1, 96, 0)));
        assert_eq!(parse_rustc_version("rustc 1.99.0-nightly (ad3d0bc14 2026-07-31)"), Some((1, 99, 0)));
        assert_eq!(parse_rustc_version("rustc 1.77.1"), Some((1, 77, 1)));
        assert_eq!(parse_rustc_version("rustc 1.77"), None);
        assert_eq!(parse_rustc_version("hello"), None);
        assert_eq!(parse_rustc_version(""), None);
    }

    #[test]
    fn the_windows_fallback_and_version_line_are_judged() {
        use std::ffi::OsString;
        use std::path::Path;
        let os = |s: &str| Some(OsString::from(s));
        let exe = Path::new(".cargo").join("bin").join("rustc.exe");
        let p = fallback_rustc(true, None, None, os("C:\\Users\\u")).unwrap();
        assert!(p.starts_with("C:\\Users\\u") && p.ends_with(&exe), "{}", p.display());
        let p = fallback_rustc(true, None, os("/home/msys"), os("C:\\Users\\u")).unwrap();
        assert!(p.starts_with("C:\\Users\\u") && p.ends_with(&exe), "{}", p.display());
        let p = fallback_rustc(true, os("D:\\cargo"), None, os("C:\\Users\\u")).unwrap();
        assert!(p.starts_with("D:\\cargo") && p.ends_with(Path::new("bin").join("rustc.exe")), "{}", p.display());
        assert_eq!(fallback_rustc(true, None, None, None), None);
        let p = fallback_rustc(false, None, os("/home/u"), os("C:\\Users\\u")).unwrap();
        assert_eq!(p, Path::new("/home/u").join(".cargo").join("bin").join("rustc"));
        assert_eq!(fallback_rustc(false, None, None, os("C:\\Users\\u")), None);
        let rustc = "C:\\Users\\u\\.cargo\\bin\\rustc.exe";
        let e = judge(rustc, "rustc 1.77.1 (7cf61ebde 2024-03-27)\r\n").unwrap_err();
        assert!(e.contains("rustc 1.77.1 is too old") && e.contains(rustc), "{e}");
        assert!(judge(rustc, &format!("rustc {} (x 2026-05-25)\r\n", min_rustc_string())).is_ok());
    }

    #[test]
    fn the_floor_holds_the_cve_fix_and_refuses_below_itself() {
        assert!(MIN_RUSTC >= (1, 77, 2), "the floor must include the CVE-2024-24576 fix");
        assert!(judge("rustc", "rustc 1.77.1 (x 2024-03-28)").is_err());
        assert!(judge("rustc", &format!("rustc {} (x)", min_rustc_string())).is_ok());
        let (a, b, c) = MIN_RUSTC;
        let below = if c > 0 { format!("{a}.{b}.{}", c - 1) } else { format!("{a}.{}.99", b - 1) };
        let e = judge("rustc", &format!("rustc {below} (x)")).unwrap_err();
        assert!(e.contains(&below) && e.contains(&min_rustc_string()) && e.contains("rustup update"), "{e}");
    }
}
