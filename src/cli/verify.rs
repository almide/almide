//! `almide verify` — a subprocess shim over the independent `almide-verify`
//! binary (#2152).
//!
//! The compiler never judges its own certificates. `almide verify <file.almd>`
//! runs only the untrusted PRODUCER here and then execs `almide-verify
//! bundle`, found next to this executable or on PATH, forwarding its standard
//! streams and exit status. Any other arguments are handed to `almide-verify`
//! verbatim. There is NO linked fallback: without the binary the command
//! fails with a named error — a verifier the compiler carried inside itself
//! would be the compiler vouching for itself.
//!
//! THE PRODUCER (#4011) is the structural wasm leg — the one renderer
//! `almide build --target wasm` ships. The program is built by the same
//! route with the witness sinks armed, and the bundle carries what that
//! build recorded (crates/almide-wasm/src/witness_bundle.rs): ownership per
//! frame, call modes, bounds, names over the shipped bytes, capabilities.
//! When the built file is present (`--artifact`, or the file `almide build`
//! writes by default), the producer refuses unless it is byte-for-byte the
//! module this build produced, and pins its SHA-256 in the bundle (version
//! 2): almide-verify recomputes the digest and rejects a mismatch, so the
//! verdict is about THAT file. Before #4011 this command certified the MIR
//! lowering's witnesses, which no shipped wasm byte comes from since #2761;
//! those witnesses stay the input of proofs/gate.sh and corpus-wall.sh (the
//! native leg's MIR), not of this command.

use crate::err;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Exit status when the verifier binary cannot be found or started (the
/// shell's "command not found").
const EXIT_NO_VERIFIER: i32 = 127;

/// The verifier's file name on this platform.
fn verifier_name() -> String {
    format!("almide-verify{}", std::env::consts::EXE_SUFFIX)
}

/// `almide-verify` next to this executable (as invoked, then with symlinks
/// resolved — `~/.local/bin/almide` may link into `~/.local/almide/`), else
/// the first one on PATH.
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

/// The named failure for an absent verifier.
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

/// Run the verifier with inherited standard streams; its exit status is ours.
fn delegate(verifier: &Path, args: &[String]) -> i32 {
    match Command::new(verifier).args(args).status() {
        Ok(status) => status.code().unwrap_or(1),
        Err(e) => {
            err(&format!("error[verifier-missing]: could not start {}: {e}", verifier.display()));
            EXIT_NO_VERIFIER
        }
    }
}

/// `[permissions].allow` of `file`'s own project (the one lookup,
/// `project::manifest_for_entry`; #4830: it read `./almide.toml`), when the
/// key is written — the same manifest `almide check` enforces; it makes the
/// caps witness able to reject. An explicit `allow = []` grants nothing (#4101).
/// A module that judges file places itself (a stock module's own lists, a
/// dependency's lists) asks whether a name on the path is a link, and that
/// read joins the list ([`super::place_guard::wasm_judge_grants`]): it is the
/// compiler's code, as the test runner is, and the program's own calls were
/// already held to the manifest by the front gate. Read after the build, on
/// the thread that lowered the program. A manifest whose table is not
/// enforced (no `[permissions]` table, #5099) gives no allow, as no manifest
/// does: the front gate only warned, so the caps witness may not refuse
/// what it let through (#5119).
fn manifest_allow(file: &str) -> Option<Vec<String>> {
    // #4829: a manifest that does not parse is refused, never "no allow".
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

/// What the bundle is pinned to: the shipped file, if one is named or
/// present at the default build output.
enum Pin<'a> {
    /// `--artifact <path>`: must exist and match.
    Named(&'a str),
    /// The file `almide build <file> --target wasm` writes, if present.
    Default,
}

/// Produce the bundle for `file` and write it to `out`.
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

/// The build gate on a route that RUNS the module it makes instead of
/// writing it (#4836): `run`, `bench` and `test` on wasm judged nothing, so a
/// module `almide build` refuses ran. The witness sinks are armed for `make`,
/// and the module is run only when [`gate_build`] accepts it; a rejection
/// exits 1. The sinks are process-wide, so a parallel test lane makes and
/// judges one module at a time.
pub(super) fn certified(file: &str, make: impl FnOnce() -> Result<(Vec<u8>, Vec<i32>), ()>) -> Result<(Vec<u8>, Vec<i32>), ()> {
    certified_with(file, &[], make)
}

/// The grants the test runner's own calls need (#4836): its abort-site
/// selector reads how the run was launched (`Env.read`), a site's child
/// run starts a fresh instance (`Proc`) — the `testing` host ops the
/// compiler's runner `main` makes, not the program's — and the runner
/// prints each test's name (`IO.stdout`). The program's own calls were
/// already held to `[permissions]` by the front gate, which judges the
/// program before the runner is added to it.
/// `the_test_runner_grants_cover_what_the_runner_does` ties this to the
/// host-op table and to what `println` reaches.
pub(super) const TEST_RUNNER_GRANTS: &[&str] = &["Env.read", "Proc", "IO.stdout"];

/// [`certified`] for a test lane's module: the runner's grants
/// ([`TEST_RUNNER_GRANTS`]) join the manifest's allow when it has one.
pub(super) fn certified_test(file: &str, make: impl FnOnce() -> Result<(Vec<u8>, Vec<i32>), ()>) -> Result<(Vec<u8>, Vec<i32>), ()> {
    certified_with(file, TEST_RUNNER_GRANTS, make)
}

fn certified_with(file: &str, runner: &[&str], make: impl FnOnce() -> Result<(Vec<u8>, Vec<i32>), ()>) -> Result<(Vec<u8>, Vec<i32>), ()> {
    static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|p| p.into_inner());
    super::wasm_run_cache::reset_judged();
    almide_wasm::witness::start_collecting();
    let (bytes, rest) = make()?;
    // A run-cache hit on this route is a module this verifier CERTIFIED
    // before (entries are written only after a certification, keyed by it).
    if super::wasm_run_cache::took_judged_hit() {
        let _ = almide_wasm::witness::take();
        return Ok((bytes, rest));
    }
    match gate_build(file, &bytes, &bytes, None, runner) {
        Ok(None) => super::wasm_run_cache::commit_judged(),
        // C-462: an INCOMPLETE module let through by the flag is never
        // cached as judged, so every run that reuses it warns again and a
        // run without the flag refuses it.
        Ok(Some(warning)) => err(&warning),
        // #4959: on the default test lane an INCOMPLETE module is not run
        // either (C-462), but the file goes to the native lane like any
        // program the wasm leg cannot serve; the caller prints the note.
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

/// `--allow-incomplete-verification` (C-462): set once by the command line
/// of `build`, `run`, `test` and `bench`, read by every [`gate_build`] the
/// command makes (a test lane judges on its own thread, so not a
/// thread-local).
static ALLOW_INCOMPLETE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Record the command line's `--allow-incomplete-verification`.
pub(crate) fn set_allow_incomplete(allow: bool) {
    ALLOW_INCOMPLETE.store(allow, std::sync::atomic::Ordering::SeqCst);
}

fn allow_incomplete() -> bool {
    ALLOW_INCOMPLETE.load(std::sync::atomic::Ordering::SeqCst)
}

/// The default `almide test` lane (wasm first, native for what wasm cannot
/// serve; #4959): an INCOMPLETE certificate without the flag sends the file
/// to the native lane instead of stopping the run. An explicit `--target
/// wasm` leaves this off and refuses, as `build`, `run` and `bench` do.
static INCOMPLETE_ROUTES_NATIVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Set by the default test lane before its wasm phase.
pub(crate) fn set_incomplete_routes_native(on: bool) {
    INCOMPLETE_ROUTES_NATIVE.store(on, std::sync::atomic::Ordering::SeqCst);
}

fn incomplete_routes_native() -> bool {
    INCOMPLETE_ROUTES_NATIVE.load(std::sync::atomic::Ordering::SeqCst)
}

thread_local! {
    /// The verdict of the INCOMPLETE module [`certified_with`] just sent to
    /// the native lane on this thread (the module is made and judged on the
    /// caller's thread).
    static ROUTED_INCOMPLETE: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// Take the verdict a module sent to the native lane left on this thread
/// (`None` when the last refusal was not an INCOMPLETE one).
pub(super) fn take_routed_incomplete() -> Option<String> {
    ROUTED_INCOMPLETE.with(|r| r.borrow_mut().take())
}

/// The note the default test lane prints for a file whose wasm certificate
/// is INCOMPLETE (#4959): the module was not run and the file runs on the
/// native lane. The verdict's UNCERTIFIED lines follow it.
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

/// The error a refused certificate prints: an INCOMPLETE one is the
/// compiler declining to certify (not a bug report), a REJECTED one is a
/// certificate that does not hold.
pub(super) fn refusal(file: &str, e: &str) -> String {
    if is_incomplete(e) {
        format!("error[certificate-incomplete]: {file}: {e}")
    } else {
        format!("error[certificate-rejected]: {file}: {e}\n  its own certificate does not hold, which is a compiler bug — please report it")
    }
}

/// The warning an INCOMPLETE certificate let through by the flag prints,
/// one line per uncertified function.
fn incomplete_warning(file: &str, uncertified: &[(String, String)]) -> String {
    format!(
        "warning[verification-incomplete]: {file}: passed under {} with {} uncertified function(s):\n{}",
        almide::certificate_gate::ALLOW_INCOMPLETE_FLAG,
        uncertified.len(),
        almide::certificate_gate::uncertified_lines(uncertified).iter().map(|l| format!("  {l}")).collect::<Vec<_>>().join("\n")
    )
}

/// The judging verifier's identity for the run cache's judged entries: the
/// linked `almide-verify` library's version and formats, and the policy the
/// entries were judged under (since C-462 only CERTIFIED modules are stored;
/// before it an INCOMPLETE one was too, so the older entries stay apart).
pub(super) fn verifier_identity() -> String {
    format!("linked almide-verify {} ({}); incomplete refused", almide_verify::VERSION, almide_verify::FORMATS)
}

/// The build gate (#4011, row 3 of the security table): the certificate of
/// the build that just ran — the witness sinks were armed before it — pinned
/// to the exact bytes about to be written, judged by the `almide-verify`
/// library linked into this binary (#4836, owner ruling 2026-11-24: a
/// verifier that may be absent left the build unjudged — "not installed"
/// cannot happen now). `Ok(None)` when it CERTIFIES the bundle; `Ok(Some(
/// warning))` when it is INCOMPLETE (every witness accepted, some function
/// declared uncertified) and `--allow-incomplete-verification` was given
/// (C-462) — the warning names every uncertified function; `Err` with the
/// verdict lines when it is INCOMPLETE without the flag, REJECTS a witness
/// or the artifact's hash, or cannot read the bundle: the build then refuses
/// to write the artifact. The verifier crate links no compiler crate
/// (crates/almide-verify/Cargo.toml), so the judge stays independent code;
/// `almide verify` still hands a bundle to the standalone binary.
/// `fmap`: where each defined body of `emitted` ships in `shipped`
/// (`None`: they are the same module).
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

/// One framing-safe line: a name or reason may not break the bundle's lines.
fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `--mir`: the certificates of the MIR the native route ships (#4909), in
/// that route's own family. The program goes through the same frontend and
/// the same v1 render `almide build` takes (`try_compile_pending`,
/// `render_v1_native_certified`), and the bundle holds what that render
/// returns for the functions it renders from (native-calls with its runtime
/// blocks, the bounds witnesses) in a version-5 bundle, the first that
/// carries `native-calls`. No wasm byte comes from MIR since #2761;
/// the wasm route's structural leg is certified by plain `almide verify`. A
/// program the native render walls is uncertified: the bundle names the wall
/// and holds no witness, and nothing falls back to another producer.
fn produce_mir(file: &str, out: &Path) -> Result<(), i32> {
    let opts = crate::codegen::CodegenOptions { repr_c: false, allow_unverified: false, trace: false, meter_in_codegen: false };
    let (mut pending, _metered, _outside) = crate::try_compile_pending(file, false, &opts).map_err(|_| 1)?;
    // C-461: the native route refuses the program before any render.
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

/// The `<file.almd>` form's options; `None` when the arguments are not that
/// shape (they are then forwarded verbatim).
struct CertifyArgs<'a> {
    file: &'a str,
    emit: Option<&'a str>,
    artifact: Option<&'a str>,
    mir: bool,
}

/// `<file.almd> [--emit <bundle>] [--artifact <file.wasm>] [--mir]`, in
/// any order (`--mir` takes no `--artifact`: nothing ships from MIR).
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
    // #4853: a private, freshly created directory, as in `gate_build`.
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
    /// The runner's grants cover every capability a `testing` host op
    /// reaches and the one its `println` of a test's name reaches, and
    /// nothing beyond them.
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
