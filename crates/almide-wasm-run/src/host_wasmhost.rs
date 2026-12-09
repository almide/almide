//! The embedded host's `wasmhost` (ADR-0043): a program compiled to wasm runs
//! a WebAssembly guest on this host's own wasmtime, with the SAME engine code
//! native runs (almide-rt-core's wasmhost_core.rs, which
//! runtime/rs/src/wasmhost.rs includes verbatim), so exit codes, trap texts,
//! fuel, deadlines, memory limits, preopens and captured streams agree with
//! native by construction.
//!
//! One operation, `run`: the frame in, the run's end out. It reaches the host
//! two ways, as `almide:process/spawn` does (ADR-0025):
//!
//! - the raw module's `almide.fs_call` (the embedded lane — `almide run
//!   --target wasm`, `almide test`), like every other embedded service;
//! - the `almide:wasmhost/run.call` import itself, which a stock artifact
//!   carries and a stock runtime refuses at load ([`link_run_import`]).
//!
//! The frame is stdlib/wasmhost_wasm.almd's: a run of cells, each an i64 LE
//! length and that many bytes, numbers as i64 LE cells of eight bytes —
//! the guest's bytes, stdin, the flags and limits, then the arguments, the
//! environment and the directories, each list led by its length. The answer
//! is cells too: the kind (0 exit, 1 deadline, 2 fuel, 3 trap), the exit
//! code, the trap text, stdout and stderr. A run that cannot start answers
//! err with native's text. A directory outside the host's `[permissions] fs`
//! is refused before the guest is compiled, with the refusal every fs call
//! of this host gives.

include!("../../almide-rt-core/src/wasmhost_core.rs");

/// The run operation's host op (`host_ops::WASMHOST`).
pub(crate) const OP_RUN: i32 = *almide_wasm::host_ops::WASMHOST.start();

/// Is `op` one of `wasmhost`'s operations?
pub(crate) fn is_op(op: i32) -> bool {
    almide_wasm::host_ops::WASMHOST.contains(&op)
}

/// The frame's cells, read in order.
struct Cells<'a> {
    rest: &'a [u8],
}

impl<'a> Cells<'a> {
    fn bytes(&mut self) -> Result<&'a [u8], String> {
        let malformed = || "wasmhost.run: malformed operand frame".to_string();
        let (head, tail) = self.rest.split_at_checked(8).ok_or_else(malformed)?;
        let n = usize::try_from(i64::from_le_bytes(head.try_into().map_err(|_| malformed())?)).map_err(|_| malformed())?;
        let (cell, rest) = tail.split_at_checked(n).ok_or_else(malformed)?;
        self.rest = rest;
        Ok(cell)
    }

    fn int(&mut self) -> Result<i64, String> {
        let cell = self.bytes()?;
        Ok(i64::from_le_bytes(cell.try_into().map_err(|_| "wasmhost.run: malformed operand frame".to_string())?))
    }

    fn text(&mut self) -> Result<String, String> {
        String::from_utf8(self.bytes()?.to_vec()).map_err(|_| "wasmhost.run: malformed operand frame".to_string())
    }

    fn count(&mut self) -> Result<usize, String> {
        usize::try_from(self.int()?).map_err(|_| "wasmhost.run: malformed operand frame".to_string())
    }
}

/// The guest's bytes and its settings, read from the frame.
fn operands(frame: &[u8]) -> Result<(Vec<u8>, almide_wasmhost::Settings), String> {
    let mut c = Cells { rest: frame };
    let wasm = c.bytes()?.to_vec();
    let stdin = c.bytes()?.to_vec();
    let inherit_stdin = c.int()? != 0;
    let given_stdin = c.int()? != 0;
    let capture = c.int()?;
    let memory_bytes = c.int()?;
    let fuel = c.int()?;
    let timeout_ms = c.int()?;
    let args = (0..c.count()?).map(|_| c.text()).collect::<Result<Vec<_>, _>>()?;
    let env = (0..c.count()?).map(|_| Ok((c.text()?, c.text()?))).collect::<Result<Vec<_>, String>>()?;
    let dirs = (0..c.count()?)
        .map(|_| Ok(almide_wasmhost::Dir { host: c.text()?, guest: c.text()?, readonly: c.int()? != 0 }))
        .collect::<Result<Vec<_>, String>>()?;
    let settings = almide_wasmhost::Settings::from_operands(args, env, inherit_stdin, given_stdin, stdin, capture, dirs, memory_bytes, fuel, timeout_ms);
    Ok((wasm, settings))
}

/// Each directory a guest is to see must be one this host may reach: read
/// for a read-only one, read and write otherwise.
fn within_scope(dirs: &[almide_wasmhost::Dir]) -> Result<(), String> {
    use almide_rt_core::fs_beneath_core as fb;
    for dir in dirs {
        let _writing = (!dir.readonly).then(fb::fs_scoped_writing);
        if !fb::fs_scoped_admits(&dir.host) {
            return Err(fb::fs_scope_refusal(&dir.host));
        }
    }
    Ok(())
}

fn cell(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(&(bytes.len() as i64).to_le_bytes());
    out.extend_from_slice(bytes);
}

/// Serve one run. `flush` runs before a guest that shares this program's
/// stdout starts, as native flushes its own.
pub(crate) fn call(op: i32, frame: &[u8], flush: &dyn Fn()) -> Result<Vec<u8>, String> {
    if op != OP_RUN {
        return Err(format!("unknown wasmhost op {op}"));
    }
    let (wasm, settings) = operands(frame)?;
    within_scope(&settings.dirs)?;
    if settings.capture == 0 {
        flush();
    }
    let outcome = almide_wasmhost::run(&wasm, settings)?;
    let (kind, code, text) = outcome.ended.parts();
    let mut out = Vec::with_capacity(48 + text.len() + outcome.stdout.len() + outcome.stderr.len());
    cell(&mut out, &kind.to_le_bytes());
    cell(&mut out, &code.to_le_bytes());
    cell(&mut out, text.as_bytes());
    cell(&mut out, &outcome.stdout);
    cell(&mut out, &outcome.stderr);
    Ok(out)
}

/// The `fs_call` form: status 0 = ok, 1 = err, the answer parked for
/// `host_read`.
pub(crate) fn dispatch(op: i32, b: &[u8], flush: &dyn Fn()) -> (i64, Vec<u8>) {
    let (status, answer) = match call(op, b, flush) {
        Ok(a) => (0i64, a),
        Err(m) => (1i64, m.into_bytes()),
    };
    ((status << 32) | (answer.len() as i64 & 0xFFFF_FFFF), answer)
}

/// Define `almide:wasmhost/run.call` on a core-module linker: the
/// canonical-ABI lowering of `call: func(frame: list<u8>) -> result<list<u8>,
/// string>` — `(frame_ptr, frame_len, retptr)`, the answer's bytes placed
/// with the guest's `cabi_realloc` export, the discriminant at `retptr` and
/// `(ptr, len)` at `retptr + 4`.
pub fn link_run_import<T: 'static>(linker: &mut wasmtime::Linker<T>) -> anyhow::Result<()> {
    let ty = wasmtime::FuncType::new(linker.engine(), std::iter::repeat_n(wasmtime::ValType::I32, 3), []);
    linker.func_new("almide:wasmhost/run", "call", ty, |mut caller, params, _results| {
        let [ptr, len, ret] = [params[0].unwrap_i32(), params[1].unwrap_i32(), params[2].unwrap_i32()];
        run_call(&mut caller, ptr, len, ret)
    })?;
    Ok(())
}

fn run_call<T>(caller: &mut wasmtime::Caller<'_, T>, ptr: i32, len: i32, ret: i32) -> wasmtime::Result<()> {
    let mem = caller
        .get_export("memory")
        .and_then(|e| e.into_memory())
        .ok_or_else(|| wasmtime::Error::msg("almide:wasmhost/run: the guest exports no memory"))?;
    // Bounds-checked before anything is allocated (#4135).
    let frame = crate::host::read_guest(caller, mem, ptr, len)?;
    let (disc, answer) = match call(OP_RUN, &frame, &|| {}) {
        Ok(a) => (0u8, a),
        Err(m) => (1u8, m.into_bytes()),
    };
    let realloc = caller
        .get_export("cabi_realloc")
        .and_then(|e| e.into_func())
        .ok_or_else(|| wasmtime::Error::msg("almide:wasmhost/run: the guest exports no cabi_realloc"))?
        .typed::<(i32, i32, i32, i32), i32>(&*caller)?;
    let n = i32::try_from(answer.len()).map_err(|_| wasmtime::Error::msg("almide:wasmhost/run: answer too large"))?;
    let at = realloc.call(&mut *caller, (0, 0, 1, n))?;
    mem.write(&mut *caller, at as u32 as usize, &answer)?;
    let mut slot = [0u8; 12];
    slot[0] = disc;
    slot[4..8].copy_from_slice(&at.to_le_bytes());
    slot[8..12].copy_from_slice(&n.to_le_bytes());
    mem.write(&mut *caller, ret as u32 as usize, &slot)?;
    Ok(())
}

#[cfg(test)]
#[path = "tests/host_wasmhost_test.rs"]
mod tests;
