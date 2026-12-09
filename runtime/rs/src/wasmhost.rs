// wasmhost — a WebAssembly guest run from an Almide program (ADR-0043,
// #5135), on the wasmtime the toolchain already carries.
//
// The engine is almide-rt-core's wasmhost_core.rs, which the embedded wasm
// host includes too, so a guest run from a program compiled to wasm ends
// exactly as one run from a native program. This file adds what is native's
// alone: the operands as the generated code passes them, and the flush of
// this program's stdout before a guest that shares it writes.
//
// NOTE: no top-level `use` — every runtime module is spliced flat into the
// generated crate.

include!("../../../crates/almide-rt-core/src/wasmhost_core.rs");

/// The program's `[permissions] fs` scope, as the `@fs_dirs` guard hands it
/// over (crates/almide-codegen fs_scope.rs) when the build has a scope: the
/// path, and whether the guest may write there. Unset, every directory is
/// admitted, as every fs call is.
static ALMIDE_WASMHOST_DIR_GATE: std::sync::OnceLock<fn(&str, bool) -> Result<(), String>> = std::sync::OnceLock::new();

/// Called by the `@fs_dirs` guard before each run.
pub fn almide_wasmhost_dir_gate(gate: fn(&str, bool) -> Result<(), String>) {
    let _ = ALMIDE_WASMHOST_DIR_GATE.set(gate);
}

/// `wasmhost.__os_run`: the run's operands spread out, its end as (kind,
/// exit code, trap text, stdout, stderr). Kind 0 is an exit, 1 the deadline,
/// 2 the fuel, 3 a trap.
#[allow(clippy::too_many_arguments)]
pub fn almide_rt_wasmhost___os_run(
    wasm: &AlmideList<u8>,
    args: &[AlmideString],
    env_names: &[AlmideString],
    env_values: &[AlmideString],
    inherit_stdin: bool,
    given_stdin: bool,
    stdin: &AlmideList<u8>,
    capture: i64,
    dir_hosts: &[AlmideString],
    dir_guests: &[AlmideString],
    dir_readonly: &[bool],
    memory_bytes: i64,
    fuel: i64,
    timeout_ms: i64,
) -> Result<(i64, i64, AlmideString, AlmideList<u8>, AlmideList<u8>), AlmideString> {
    let __almide_r: Result<(i64, i64, String, std::vec::Vec<u8>, std::vec::Vec<u8>), String> = (|| {
        let dirs = dir_hosts
            .iter()
            .zip(dir_guests)
            .zip(dir_readonly)
            .map(|((host, guest), readonly)| almide_wasmhost::Dir { host: host.to_string(), guest: guest.to_string(), readonly: *readonly })
            .collect();
        let settings = almide_wasmhost::Settings::from_operands(
            args.iter().map(|arg| arg.to_string()).collect(),
            env_names.iter().zip(env_values).map(|(name, value)| (name.to_string(), value.to_string())).collect(),
            inherit_stdin,
            given_stdin,
            stdin.iter().copied().collect::<std::vec::Vec<u8>>(),
            capture,
            dirs,
            memory_bytes,
            fuel,
            timeout_ms,
        );
        // `[permissions] fs`: each directory is judged as the embedded host
        // judges it, before the guest is compiled.
        if let Some(gate) = ALMIDE_WASMHOST_DIR_GATE.get() {
            almide_wasmhost::judge_dirs(&settings.dirs, &|path, write| gate(path, write))?;
        }
        // A guest that shares this program's stdout writes after what the
        // program wrote before the run.
        if settings.capture == 0 {
            almide_stdout_flush();
        }
        let outcome = almide_wasmhost::run(wasm, settings)?;
        let (kind, code, text) = outcome.ended.parts();
        Ok((kind, code, text, outcome.stdout, outcome.stderr))
    })();
    __almide_r.map(|(kind, code, text, out, err)| (kind, code, text.into(), AlmideList::from(out), AlmideList::from(err))).map_err(Into::into)
}
