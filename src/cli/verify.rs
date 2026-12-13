use crate::err;
use std::path::{Path, PathBuf};
use std::process::Command;

const EXIT_NO_VERIFIER: i32 = 127;

fn verifier_name() -> String {
    format!("almide-verify{}", std::env::consts::EXE_SUFFIX)
}

fn locate_verifier() -> Option<PathBuf> {
    let name = verifier_name();
    let exe = std::env::current_exe().ok();
    let beside = |p: &Path| p.parent().map(|d| d.join(&name));
    let siblings = [exe.as_deref().and_then(beside), exe.and_then(|e| e.canonicalize().ok()).as_deref().and_then(beside)];
    siblings.into_iter().flatten().find(|p| p.is_file()).or_else(|| {
        let path = std::env::var_os("PATH")?;
        std::env::split_paths(&path).map(|d| d.join(&name)).find(|p| p.is_file())
    })
}

fn no_verifier() -> i32 {
    let here = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|d| d.display().to_string()))
        .unwrap_or_else(|| "the almide executable's directory".into());
    err(&format!(
        "error[verifier-missing]: `almide verify` delegates to the independent `{}` binary, which was not found\n  \
         looked in: {here}, then every PATH entry\n  \
         `almide verify` carries no built-in checker by design: the verifier is a separate, independently\n  \
         versioned binary, so the compiler never vouches for its own certificates\n  \
         hint: install both binaries from the same release archive, or run `make install` from a source checkout",
        verifier_name()
    ));
    EXIT_NO_VERIFIER
}

fn delegate(verifier: &Path, args: &[String]) -> i32 {
    match Command::new(verifier).args(args).status() {
        Ok(status) => status.code().unwrap_or(1),
        Err(e) => {
            err(&format!("error[verifier-missing]: could not start {}: {e}", verifier.display()));
            EXIT_NO_VERIFIER
        }
    }
}

fn manifest_allow(file: &str) -> Option<Vec<String>> {
    let proj = crate::project::permissions_project_for(file)?;
    if !super::permissions_enforced(&proj) {
        return None;
    }
    let mut allow = proj.permissions;
    if super::run_kind_of_entry(file) == super::RunKind::Tests {
        allow.extend(proj.test_allow.unwrap_or_default());
    }
    for grant in super::place_guard::wasm_judge_grants() {
        if !allow.contains(&grant) {
            allow.push(grant);
        }
    }
    Some(allow)
}

enum Pin<'a> {
    Named(&'a str),
    Default,
}

fn produce(file: &str, pin: Pin<'_>, out: &Path) -> Result<(), i32> {
    super::mark_stock_artifact();
    almide_wasm::witness::start_collecting();
    let built = super::wasm_compile::compile_to_wasm_bytes_surfaced(file, false, false, true, false);
    let Ok((emitted, host_ops, _surface, _outside)) = built else {
        let _ = almide_wasm::witness::take();
        err(&format!("error: {file} cannot be certified — it does not build for --target wasm (above)"));
        return Err(1);
    };
    let (shipped, fmap) = match super::build_wasm::shipped_core_module(file, &emitted, &host_ops) {
        Ok(b) => b,
        Err(leg) => {
            let _ = almide_wasm::witness::take();
            err(&format!(
                "error: {file} builds as a component ({leg}); `almide verify` certifies the core module a plain `almide build --target wasm` writes"
            ));
            return Err(1);
        }
    };
    let allow = manifest_allow(file);
    let ((records, uncertified), coverage) = almide_wasm::witness::bundle::records(&emitted, &shipped, allow.as_deref(), fmap.as_deref()).map_err(|e| {
        err(&format!("error: {file}: the structural build recorded no complete certificate: {e}"));
        1
    })?;
    let default_out = super::build_wasm::default_wasm_output(file);
    let (path, required) = match pin {
        Pin::Named(p) => (p.to_string(), true),
        Pin::Default => (default_out, false),
    };
    let artifact = match std::fs::read(&path) {
        Ok(bytes) if bytes == shipped => {
            use sha2::Digest;
            let hex: String = sha2::Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
            let abs = std::path::absolute(&path).map(|p| p.display().to_string()).unwrap_or(path.clone());
            Some((hex, abs))
        }
        Ok(bytes) => {
            err(&format!(
                "error: {path} ({} bytes) is not the module `almide build {file} --target wasm` produces now ({} bytes) — the certificate would describe other bytes\n  \
                 hint: rebuild it, or name the right file with --artifact",
                bytes.len(),
                shipped.len()
            ));
            return Err(1);
        }
        Err(e) if required => {
            err(&format!("error: cannot read the artifact {path}: {e}"));
            return Err(1);
        }
        Err(_) => {
            err(&format!(
                "note: no {path} to pin — the bundle certifies the module this build produces, not a file; \
                 run `almide build {file} --target wasm` first to pin the file you ship"
            ));
            None
        }
    };
    let text = almide_wasm::witness::bundle::render(
        &format!("almide {}", env!("ALMIDE_VERSION_LINE")),
        file,
        artifact.as_ref().map(|(h, p)| (h.as_str(), p.as_str())),
        &records,
        &uncertified,
        Some(&coverage),
    );
    std::fs::write(out, text).map_err(|e| {
        err(&format!("error: cannot write the certificate bundle {}: {e}", out.display()));
        1
    })
}

pub(super) fn certified(file: &str, make: impl FnOnce() -> Result<(Vec<u8>, Vec<i32>), ()>) -> Result<(Vec<u8>, Vec<i32>), ()> {
    certified_with(file, &[], make)
}

pub(super) const TEST_RUNNER_GRANTS: &[&str] = &["Env.read", "Proc", "IO.stdout"];

pub(super) fn certified_test(file: &str, make: impl FnOnce() -> Result<(Vec<u8>, Vec<i32>), ()>) -> Result<(Vec<u8>, Vec<i32>), ()> {
    certified_with(file, TEST_RUNNER_GRANTS, make)
}

fn certified_with(file: &str, runner: &[&str], make: impl FnOnce() -> Result<(Vec<u8>, Vec<i32>), ()>) -> Result<(Vec<u8>, Vec<i32>), ()> {
    static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|p| p.into_inner());
    super::wasm_run_cache::reset_judged();
    almide_wasm::witness::start_collecting();
    let (bytes, rest) = make()?;
    if super::wasm_run_cache::took_judged_hit() {
        let _ = almide_wasm::witness::take();
        return Ok((bytes, rest));
    }
    match gate_build(file, &bytes, &bytes, None, runner) {
        Ok(None) => super::wasm_run_cache::commit_judged(),
        Ok(Some(warning)) => err(&warning),
        Err(e) if incomplete_routes_native() && is_incomplete(&e) => {
            ROUTED_INCOMPLETE.with(|r| *r.borrow_mut() = Some(e));
            return Err(());
        }
        Err(e) => {
            err(&format!("{}\n  the module was not run", refusal(file, &e)));
            std::process::exit(1);
        }
    }
    Ok((bytes, rest))
}

static ALLOW_INCOMPLETE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn set_allow_incomplete(allow: bool) {
    ALLOW_INCOMPLETE.store(allow, std::sync::atomic::Ordering::SeqCst);
}

fn allow_incomplete() -> bool {
    ALLOW_INCOMPLETE.load(std::sync::atomic::Ordering::SeqCst)
}

static INCOMPLETE_ROUTES_NATIVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn set_incomplete_routes_native(on: bool) {
    INCOMPLETE_ROUTES_NATIVE.store(on, std::sync::atomic::Ordering::SeqCst);
}

fn incomplete_routes_native() -> bool {
    INCOMPLETE_ROUTES_NATIVE.load(std::sync::atomic::Ordering::SeqCst)
}

thread_local! {
    static ROUTED_INCOMPLETE: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

pub(super) fn take_routed_incomplete() -> Option<String> {
    ROUTED_INCOMPLETE.with(|r| r.borrow_mut().take())
}

pub(super) fn routed_incomplete_note(file: &str, verdict: &str) -> String {
    let uncertified: Vec<String> = verdict.lines().filter(|l| l.starts_with("UNCERTIFIED")).map(|l| format!("  {l}")).collect();
    format!(
        "note: {file}: its wasm certificate is INCOMPLETE, so the wasm module was not run; the file runs on the native lane (`--target wasm {}` runs it on wasm)\n{}",
        almide::certificate_gate::ALLOW_INCOMPLETE_FLAG,
        uncertified.join("\n")
    )
}

fn is_incomplete(e: &str) -> bool {
    e.contains("judged this build's certificate INCOMPLETE")
}

pub(super) fn refusal(file: &str, e: &str) -> String {
    if is_incomplete(e) {
        format!("error[certificate-incomplete]: {file}: {e}")
    } else {
        format!("error[certificate-rejected]: {file}: {e}\n  its own certificate does not hold, which is a compiler bug — please report it")
    }
}

fn incomplete_warning(file: &str, uncertified: &[(String, String)]) -> String {
    format!(
        "warning[verification-incomplete]: {file}: passed under {} with {} uncertified function(s):\n{}",
        almide::certificate_gate::ALLOW_INCOMPLETE_FLAG,
        uncertified.len(),
        almide::certificate_gate::uncertified_lines(uncertified).iter().map(|l| format!("  {l}")).collect::<Vec<_>>().join("\n")
    )
}

pub(super) fn verifier_identity() -> String {
    format!("linked almide-verify {} ({}); incomplete refused", almide_verify::VERSION, almide_verify::FORMATS)
}

pub(super) fn gate_build(file: &str, emitted: &[u8], shipped: &[u8], fmap: Option<&[Option<u32>]>, runner: &[&str]) -> Result<Option<String>, String> {
    let allow = manifest_allow(file).map(|mut a| {
        a.extend(runner.iter().map(|g| g.to_string()));
        a
    });
    let ((records, uncertified), coverage) = almide_wasm::witness::bundle::records(emitted, shipped, allow.as_deref(), fmap)
        .map_err(|e| format!("the structural build recorded no complete certificate: {e}"))?;
    use sha2::Digest;
    let hex: String = sha2::Sha256::digest(shipped).iter().map(|b| format!("{b:02x}")).collect();
    let text = almide_wasm::witness::bundle::render(
        &format!("almide {}", env!("ALMIDE_VERSION_LINE")),
        file,
        Some((hex.as_str(), "artifact.wasm")),
        &records,
        &uncertified,
        Some(&coverage),
    );
    match almide::certificate_gate::judge(text.as_bytes(), shipped, allow_incomplete())? {
        almide::certificate_gate::Pass::Certified => Ok(None),
        almide::certificate_gate::Pass::IncompleteAllowed(u) => Ok(Some(incomplete_warning(file, &u))),
    }
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn produce_mir(file: &str, out: &Path) -> Result<(), i32> {
    let opts = crate::codegen::CodegenOptions { repr_c: false, allow_unverified: false, trace: false, meter_in_codegen: false };
    let (mut pending, _metered, _outside) = crate::try_compile_pending(file, false, &opts).map_err(|_| 1)?;
    super::native_extern_gate::check(pending.ir(), file).map_err(|()| 1)?;
    let (_callbacks, _source, rendered) = super::render_v1_native_certified(&mut pending);
    let mut text = format!(
        "almide-certificate-bundle 5\nproducer almide {} (native MIR certificates)\nsource {}\n",
        one_line(env!("ALMIDE_VERSION_LINE")),
        one_line(file)
    );
    let wall = match rendered {
        Ok((_, certs)) => {
            for (property, function, bytes) in certs {
                text.push_str(&format!("witness {property} {} {}\n{bytes}\n", bytes.len(), one_line(&function)));
            }
            None
        }
        Err(e) => {
            let wall = one_line(&e.to_string());
            text.push_str(&format!("uncertified (program) {wall}\n"));
            Some(wall)
        }
    };
    std::fs::write(out, text).map_err(|e| {
        err(&format!("error: cannot write the certificate bundle {}: {e}", out.display()));
        1
    })?;
    match wall {
        Some(wall) => {
            err(&format!("error: {file} is uncertified — the native route walls it: {wall}"));
            Err(1)
        }
        None => Ok(()),
    }
}

struct CertifyArgs<'a> {
    file: &'a str,
    emit: Option<&'a str>,
    artifact: Option<&'a str>,
    mir: bool,
}

fn certify_args(args: &[String]) -> Option<CertifyArgs<'_>> {
    let (mut file, mut emit, mut artifact, mut mir) = (None, None, None, false);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--emit" if emit.is_none() => emit = Some(it.next()?.as_str()),
            "--artifact" if artifact.is_none() => artifact = Some(it.next()?.as_str()),
            "--mir" if !mir => mir = true,
            f if f.ends_with(".almd") && file.is_none() => file = Some(f),
            _ => return None,
        }
    }
    if mir && artifact.is_some() {
        return None;
    }
    Some(CertifyArgs { file: file?, emit, artifact, mir })
}

pub fn cmd_verify(args: &[String]) -> i32 {
    let verifier = locate_verifier();
    let Some(CertifyArgs { file, emit, artifact, mir }) = certify_args(args) else {
        return verifier.map_or_else(no_verifier, |v| delegate(&v, args));
    };
    if verifier.is_none() && emit.is_none() {
        return no_verifier();
    }
    let scratch_dir = if emit.is_none() {
        match almide_base::private_dir::private_scratch_dir("almide-verify") {
            Ok(d) => Some(d),
            Err(e) => {
                err(&format!("cannot make a private directory for the bundle: {e}"));
                return 1;
            }
        }
    } else {
        None
    };
    let scratch = scratch_dir.as_ref().map_or_else(PathBuf::new, |d| d.join("certificate.bundle"));
    let bundle = emit.map_or(scratch.clone(), PathBuf::from);
    let pin = artifact.map_or(Pin::Default, Pin::Named);
    let produced = if mir { produce_mir(file, &bundle) } else { produce(file, pin, &bundle) };
    if let Err(code) = produced {
        return code;
    }
    let code = match &verifier {
        Some(v) => delegate(v, &["bundle".to_string(), bundle.display().to_string()]),
        None => {
            err(&format!("wrote {}", bundle.display()));
            no_verifier()
        }
    };
    if let Some(d) = scratch_dir {
        let _ = std::fs::remove_dir_all(d);
    }
    code
}

#[cfg(test)]
mod runner_grant_tests {
    #[test]
    fn the_test_runner_grants_cover_what_the_runner_does() {
        let granted = almide_mir::certificate::manifest_caps(&super::TEST_RUNNER_GRANTS.iter().map(|g| g.to_string()).collect::<Vec<_>>());
        let testing: Vec<_> = almide_mir::host_ops::HOST_OPS.iter().filter(|o| o.module == "testing").collect();
        assert!(!testing.is_empty(), "no testing host op in the table");
        let report: Vec<String> = almide::ir::effect::builtin_call_effects("println").expect("println is a builtin").iter().map(|e| e.name().to_string()).collect();
        let mut needed = almide_mir::certificate::manifest_caps(&report);
        assert!(!needed.is_empty() && needed.iter().all(|c| granted.contains(c)), "the runner's report reaches {needed:?}, which its grants {granted:?} do not cover");
        for o in testing {
            for c in o.caps {
                assert!(granted.contains(c), "testing.{} reaches {c:?}, which the runner grants do not cover", o.func);
                if !needed.contains(c) {
                    needed.push(*c);
                }
            }
        }
        assert_eq!(granted.len(), needed.len(), "the runner grants {granted:?} exceed what the testing host ops reach {needed:?}");
    }
}
