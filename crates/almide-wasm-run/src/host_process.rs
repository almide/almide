use std::sync::Mutex;

pub(crate) const OP_FIRST: i32 = *almide_wasm::host_ops::PROC.start();
pub(crate) const OP_LAST: i32 = *almide_wasm::host_ops::PROC.end();
pub(crate) const CHILD_FIRST: i32 = *almide_wasm::host_ops::PROC_CHILD.start();
pub(crate) const CHILD_LAST: i32 = *almide_wasm::host_ops::PROC_CHILD.end();
const _: () = assert!(
    *crate::wasi::PROC_OPS.start() == OP_FIRST
        && *crate::wasi::PROC_OPS.end() == OP_LAST
        && *crate::wasi::PROC_CHILD_OPS.start() == CHILD_FIRST
        && *crate::wasi::PROC_CHILD_OPS.end() == CHILD_LAST
);

pub(crate) fn is_op(op: i32) -> bool {
    crate::wasi::is_proc_op(op)
}

pub(crate) const OP_OUTPUT_BYTES: i32 = *almide_wasm::host_ops::PROC_BYTES.start();
pub(crate) const OP_SPAWN_DETACHED: i32 = almide_wasm::host_ops::nth(almide_wasm::host_ops::PROC_BYTES, 1);

pub(crate) fn is_bytes_op(op: i32) -> bool {
    almide_wasm::host_ops::PROC_BYTES.contains(&op)
}

pub(crate) type ProcTable = Mutex<Vec<Option<almide_rt_core::process_core::AlmideProcChild>>>;

/// One run's `process.start` children, on every leg that serves them: the
/// embedded lane's `fs_call` ops and the canonical import a stock (p1)
/// artifact carries ([`link_spawn_import`]). Dropping it is the run's end:
/// every child neither waited on nor stopped is stopped then, as native's
/// exit stops them (C-437). The embedded host also stops them explicitly
/// before it reports (`run_compiled`); a host that runs a p1 artifact stops
/// them when it drops the run's store (#4347). Before #4347 the import kept
/// its children in one process-wide table nothing ever stopped.
#[derive(Default)]
pub struct RunChildren(ProcTable);

impl std::ops::Deref for RunChildren {
    type Target = Mutex<Vec<Option<almide_rt_core::process_core::AlmideProcChild>>>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl Drop for RunChildren {
    fn drop(&mut self) {
        stop_unwaited(&self.0);
    }
}

/// The store data of a host that links [`link_spawn_import`]: where the
/// run's children live. One store = one run, so its children end with it.
pub trait SpawnHost {
    fn spawn_children(&self) -> &RunChildren;
}

fn handle_number(h: &str) -> Option<i64> {
    h.trim().parse().ok()
}

fn with_child<R>(procs: &ProcTable, h: &str, f: impl FnOnce(&mut almide_rt_core::process_core::AlmideProcChild) -> R) -> Result<R, String> {
    let mut t = procs.lock().unwrap_or_else(|p| p.into_inner());
    let n = handle_number(h);
    let c = n
        .and_then(|i| usize::try_from(i).ok())
        .and_then(|i| t.get_mut(i))
        .and_then(|c| c.as_mut())
        .ok_or_else(|| match n {
            Some(i) => format!("invalid ProcessChild handle: {i}"),
            None => format!("invalid ProcessChild handle: {}", almide_base::err_text::almide_rt_errtext_quote(h)),
        })?;
    Ok(f(c))
}

pub(crate) fn stop_unwaited(procs: &ProcTable) {
    use almide_rt_core::process_core as core;
    let mut t = procs.lock().unwrap_or_else(|p| p.into_inner());
    for c in t.iter_mut().flatten() {
        if c.step(core::almide_proc_try_wait_poll).is_none() {
            let _ = c.stop(core::ALMIDE_PROC_EXIT_GRACE_MS);
        }
    }
}

static ALLOW: Mutex<Option<Vec<String>>> = Mutex::new(None);

/// Bound the commands this host may start (`[permissions] proc`, the
/// project's manifest); `None` lifts the bound. Process-wide: one project per
/// `almide` invocation.
pub fn set_allowlist(list: Option<Vec<String>>) {
    *ALLOW.lock().unwrap_or_else(|p| p.into_inner()) = list;
}

fn allowed(call: &'static str, cmd: &str) -> Result<(), String> {
    match &*ALLOW.lock().unwrap_or_else(|p| p.into_inner()) {
        Some(list) if !list.iter().any(|c| c == cmd) => {
            let shown = almide_base::err_text::almide_rt_errtext_escape(cmd);
            Err(format!("{call}(\"{shown}\"): `{shown}` is not in [permissions] proc"))
        }
        _ => Ok(()),
    }
}

fn cells(frame: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut rest = frame;
    while !rest.is_empty() {
        let nl = rest.find('\n').ok_or("malformed process frame (missing length)")?;
        let n: usize = rest[..nl].parse().map_err(|_| "malformed process frame (bad length)")?;
        let tail = &rest[nl + 1..];
        let end = tail.char_indices().nth(n).map_or(tail.len(), |(i, _)| i);
        if end == tail.len() && tail.chars().count() < n {
            return Err("malformed process frame (short cell)".to_string());
        }
        out.push(tail[..end].to_string());
        rest = &tail[end..];
    }
    Ok(out)
}

fn status_text((code, stdout, stderr): (i64, String, String)) -> String {
    format!("{code}\n{}\n{stdout}{stderr}", stdout.chars().count())
}

fn head_and_args(b: &str) -> Result<(String, Vec<String>), String> {
    let mut all = cells(b)?;
    if all.is_empty() {
        return Err("malformed process frame (missing operand)".to_string());
    }
    let head = all.remove(0);
    Ok((head, all))
}

#[cfg(unix)]
fn signal(pid: i32, sig: i32) -> Result<(), i32> {
    let Some(pid) = rustix::process::Pid::from_raw(pid) else { return Err(3) };
    let r = if sig == 0 {
        rustix::process::test_kill_process(pid)
    } else {
        match rustix::process::Signal::from_named_raw(sig) {
            Some(s) => rustix::process::kill_process(pid, s),
            None => return Err(22),
        }
    };
    r.map_err(|e| e.raw_os_error())
}
#[cfg(windows)]
fn signal(pid: i32, sig: i32) -> Result<(), i32> {
    almide_rt_core::process_core::almide_proc_signal_windows(pid, sig)
}

pub(crate) fn call(op: i32, a: &str, b: &str, flush: &dyn Fn(), procs: &ProcTable) -> Result<String, String> {
    use almide_rt_core::process_core as core;
    match op {
        80 => {
            allowed("process.exec", a)?;
            core::almide_proc_exec(a, &cells(b)?)
        }
        81 => {
            let (cmd, args) = head_and_args(b)?;
            allowed("process.exec_in", &cmd)?;
            core::almide_proc_exec_in(a, &cmd, &args)
        }
        82 => {
            let (input, args) = head_and_args(b)?;
            allowed("process.exec_with_stdin", a)?;
            core::almide_proc_exec_with_stdin(a, &args, &input)
        }
        83 => {
            allowed("process.exec_status", a)?;
            core::almide_proc_exec_status(a, &cells(b)?).map(status_text)
        }
        84 => {
            let mut all = cells(b)?;
            if all.len() < 3 {
                return Err("malformed process frame (missing operand)".to_string());
            }
            let rest = all.split_off(3);
            let ms: i64 = all[0].parse().map_err(|_| "malformed process frame (bad timeout)".to_string())?;
            allowed("process.output", a)?;
            core::almide_proc_output(a, &rest, &all[1], &all[2], ms, core::almide_proc_try_wait_poll).map(status_text)
        }
        85 => {
            allowed("process.run", a)?;
            flush();
            core::almide_proc_run(a, &cells(b)?).map(|c| c.to_string())
        }
        87 => {
            allowed("process.kill", "kill")?;
            let num = |s: &str| s.parse::<i64>().map_err(|_| format!("malformed process operand `{}`", almide_base::err_text::almide_rt_errtext_escape(s)));
            core::almide_proc_kill(num(a)?, num(b)?, signal).map(|()| String::new())
        }
        89 => Ok(std::process::id().to_string()),
        90 => {
            let mut all = cells(b)?;
            if all.len() < 3 {
                return Err("malformed process frame (missing operand)".to_string());
            }
            let rest = all.split_off(3);
            let ms: i64 = all[2].parse().map_err(|_| "malformed process frame (bad timeout)".to_string())?;
            allowed("process.run", &all[0])?;
            flush();
            core::almide_proc_run_cmd(&all[0], &rest, a, &all[1], ms).map(|c| c.to_string())
        }
        146 => {
            let mut all = cells(b)?;
            if all.len() < 3 {
                return Err("malformed process frame (missing operand)".to_string());
            }
            let rest = all.split_off(3);
            let ms: i64 = all[0].parse().map_err(|_| "malformed process frame (bad timeout)".to_string())?;
            allowed("process.start", a)?;
            flush();
            let c = core::AlmideProcChild::start("process.start", a, &rest, &all[1], &all[2], ms)?;
            let mut t = procs.lock().unwrap_or_else(|p| p.into_inner());
            t.push(Some(c));
            Ok((t.len() - 1).to_string())
        }
        147 => with_child(procs, a, |c| if c.step(core::almide_proc_try_wait_poll).is_some() { "1" } else { "0" }.to_string()),
        148 => with_child(procs, a, |c| c.wait(core::almide_proc_try_wait_poll))?.map(status_text),
        149 => {
            let grace: i64 = b.parse().map_err(|_| format!("malformed process operand `{}`", almide_base::err_text::almide_rt_errtext_escape(b)))?;
            with_child(procs, a, |c| c.stop(grace))?.map(status_text)
        }
        150 => Ok(with_child(procs, a, |c| c.read_new(b == "2")).unwrap_or_default()),
        151 => Ok(with_child(procs, a, |c| c.pid()).unwrap_or(-1).to_string()),
        _ => Err(format!("unknown process op {op}")),
    }
}

struct ByteCells<'a> {
    rest: &'a [u8],
}

impl<'a> ByteCells<'a> {
    fn bytes(&mut self) -> Result<&'a [u8], String> {
        let malformed = || "malformed process frame".to_string();
        let (head, tail) = self.rest.split_at_checked(8).ok_or_else(malformed)?;
        let n = usize::try_from(i64::from_le_bytes(head.try_into().map_err(|_| malformed())?)).map_err(|_| malformed())?;
        let (cell, rest) = tail.split_at_checked(n).ok_or_else(malformed)?;
        self.rest = rest;
        Ok(cell)
    }
    fn text(&mut self) -> Result<String, String> {
        String::from_utf8(self.bytes()?.to_vec()).map_err(|_| "malformed process frame (text is not UTF-8)".to_string())
    }
    fn number(&mut self) -> Result<i64, String> {
        let cell = self.bytes()?;
        Ok(i64::from_le_bytes(cell.try_into().map_err(|_| "malformed process frame (bad number)".to_string())?))
    }
    fn texts(&mut self) -> Result<Vec<String>, String> {
        let n = self.number()?;
        (0..n).map(|_| self.text()).collect()
    }
}

pub(crate) fn call_bytes(op: i32, frame: &[u8], flush: &dyn Fn()) -> Result<Vec<u8>, String> {
    use almide_rt_core::process_core as core;
    let mut c = ByteCells { rest: frame };
    match op {
        OP_OUTPUT_BYTES => {
            let cmd = c.text()?;
            let dir = c.text()?;
            let stdin = c.bytes()?;
            let ms = c.number()?;
            let max = c.number()?;
            let args = c.texts()?;
            allowed("process.output_bytes", &cmd)?;
            flush();
            let (code, out, err, cut) = core::almide_proc_output_bytes(&cmd, &args, &dir, stdin, core::AlmideProcBytesLimits { timeout_ms: ms, max }, core::almide_proc_try_wait_poll)?;
            let mut answer = Vec::with_capacity(24 + out.len() + err.len());
            answer.extend_from_slice(&code.to_le_bytes());
            answer.extend_from_slice(&i64::from(cut).to_le_bytes());
            answer.extend_from_slice(&(out.len() as i64).to_le_bytes());
            answer.extend_from_slice(&out);
            answer.extend_from_slice(&err);
            Ok(answer)
        }
        OP_SPAWN_DETACHED => {
            let log = c.text()?;
            let cmd = c.text()?;
            let dir = c.text()?;
            let stdin = c.text()?;
            let ms = c.number()?;
            let args = c.texts()?;
            allowed("process.spawn_detached", &cmd)?;
            flush();
            crate::host_fs_scope::judged(&log, || core::almide_proc_spawn_detached(&log, &cmd, &args, &dir, &stdin, ms)).map(|pid| pid.to_le_bytes().to_vec())
        }
        _ => Err(format!("unknown process op {op}")),
    }
}

pub(crate) fn dispatch_bytes(op: i32, frame: &[u8], flush: &dyn Fn()) -> (i64, Vec<u8>) {
    let (status, answer) = match call_bytes(op, frame, flush) {
        Ok(a) => (0i64, a),
        Err(m) => (1i64, m.into_bytes()),
    };
    ((status << 32) | (answer.len() as i64 & 0xFFFF_FFFF), answer)
}

pub(crate) fn dispatch(op: i32, a: &str, b: &[u8], flush: &dyn Fn(), procs: &ProcTable) -> (i64, Vec<u8>) {
    let (status, text) = match call(op, a, &String::from_utf8_lossy(b), flush, procs) {
        Ok(t) => (0i64, t),
        Err(m) => (1i64, m),
    };
    ((status << 32) | (text.len() as i64 & 0xFFFF_FFFF), text.into_bytes())
}

/// Define `almide:process/spawn.call` on a core-module linker: the
/// canonical-ABI lowering of `call: func(op: op, a: string, b: string) ->
/// result<string, string>` — `(op, a_ptr, a_len, b_ptr, b_len, retptr)`,
/// the answer's bytes placed with the guest's `cabi_realloc` export, the
/// discriminant at `retptr` and `(ptr, len)` at `retptr + 4`.
pub fn link_spawn_import<T: SpawnHost + 'static>(linker: &mut wasmtime::Linker<T>) -> anyhow::Result<()> {
    let ty = wasmtime::FuncType::new(linker.engine(), std::iter::repeat_n(wasmtime::ValType::I32, 6), []);
    linker.func_new("almide:process/spawn", "call", ty, |mut caller, params, _results| {
        let mut args = [0i32; 6];
        for (slot, v) in args.iter_mut().zip(params) {
            *slot = v.unwrap_i32();
        }
        spawn_call(&mut caller, args)
    })?;
    Ok(())
}

fn spawn_call<T: SpawnHost>(caller: &mut wasmtime::Caller<'_, T>, [op, a_ptr, a_len, b_ptr, b_len, ret]: [i32; 6]) -> wasmtime::Result<()> {
    let mem = caller
        .get_export("memory")
        .and_then(|e| e.into_memory())
        .ok_or_else(|| wasmtime::Error::msg("almide:process/spawn: the guest exports no memory"))?;
    let read = |caller: &wasmtime::Caller<'_, T>, ptr: i32, len: i32| -> wasmtime::Result<String> {
        let buf = crate::host::read_guest(caller, mem, ptr, len)?;
        String::from_utf8(buf).map_err(|_| wasmtime::Error::msg("almide:process/spawn: operand is not UTF-8"))
    };
    let a = read(caller, a_ptr, a_len)?;
    let b = read(caller, b_ptr, b_len)?;
    if op == crate::wasi::LIMIT_CASE {
        let until = a.parse().ok().and_then(|ns| std::time::Instant::now().checked_add(std::time::Duration::from_nanos(ns)));
        almide_rt_core::wait_core::almide_rt_wait_set(until);
        return mem.write(&mut *caller, ret as u32 as usize, &[0u8; 12]).map_err(Into::into);
    }
    let (disc, text) = match call(crate::wasi::proc_op_of_case(op), &a, &b, &|| {}, caller.data().spawn_children()) {
        Ok(t) => (0u8, t),
        Err(m) => (1u8, m),
    };
    let realloc = caller
        .get_export("cabi_realloc")
        .and_then(|e| e.into_func())
        .ok_or_else(|| wasmtime::Error::msg("almide:process/spawn: the guest exports no cabi_realloc"))?
        .typed::<(i32, i32, i32, i32), i32>(&*caller)?;
    let len = i32::try_from(text.len()).map_err(|_| wasmtime::Error::msg("almide:process/spawn: answer too large"))?;
    let ptr = realloc.call(&mut *caller, (0, 0, 1, len))?;
    mem.write(&mut *caller, ptr as u32 as usize, text.as_bytes())?;
    let mut cell = [0u8; 12];
    cell[0] = disc;
    cell[4..8].copy_from_slice(&ptr.to_le_bytes());
    cell[8..12].copy_from_slice(&len.to_le_bytes());
    mem.write(&mut *caller, ret as u32 as usize, &cell)?;
    Ok(())
}

#[cfg(test)]
#[path = "tests/host_process_test.rs"]
mod tests;
