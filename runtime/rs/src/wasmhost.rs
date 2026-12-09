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

/// `wasmhost.__os_run`: the run's operands spread out, its end as one frame
/// of cells (each an i64 LE length and that many bytes): the kind (0 an
/// exit, 1 the deadline, 2 the fuel, 3 a trap) and the exit code as
/// eight-byte i64 LE cells, then the trap text, stdout and stderr. The frame
/// is the one the embedded host answers on wasm, read by stdlib/wasmhost.almd
/// on both legs.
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
) -> Result<AlmideList<u8>, AlmideString> {
    let __almide_r: Result<std::vec::Vec<u8>, String> = (|| {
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
        // A guest that shares this program's stdout writes after what the
        // program wrote before the run.
        if settings.capture == 0 {
            almide_stdout_flush();
        }
        let outcome = almide_wasmhost::run(wasm, settings)?;
        let (kind, code, text) = outcome.ended.parts();
        let mut frame = std::vec::Vec::new();
        for cell in [&kind.to_le_bytes()[..], &code.to_le_bytes()[..], text.as_bytes(), &outcome.stdout, &outcome.stderr] {
            frame.extend_from_slice(&(cell.len() as i64).to_le_bytes());
            frame.extend_from_slice(cell);
        }
        Ok(frame)
    })();
    __almide_r.map(AlmideList::from).map_err(Into::into)
}
