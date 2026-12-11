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
//! the guest's bytes, stdin, the flags and limits, the directory compiled
//! code is kept in, then the arguments, the
//! environment and the directories, each list led by its length. The answer
//! is cells too: the kind (0 exit, 1 deadline, 2 fuel, 3 trap), the exit
//! code, the trap text, stdout and stderr. A run that cannot start answers
//! err with native's text. A directory comes as an `fs.Preopen`, judged by
//! `[permissions] fs` when the program made it.

// The policy half of the engine (run_with's hooks, #5136) is compiled with
// the rest and answered by native today; ADR-0043 records how this host will
// call the hooks back into the program.
use almide_rt_core::wasmhost_core as almide_wasmhost;

/// The run operation's host op (`host_ops::WASMHOST`).
pub(crate) const OP_RUN: i32 = *almide_wasm::host_ops::WASMHOST.start();

/// A prepared guest's operations (`host_ops::WASMHOST_PREPARED`), as their
/// distance from [`OP_RUN`].
const OP_PREPARE: i32 = *almide_wasm::host_ops::WASMHOST_PREPARED.start() - OP_RUN;
const OP_INVOKE: i32 = OP_PREPARE + 1;
const OP_INVOKE_START: i32 = OP_PREPARE + 2;

/// Is `op` one of `wasmhost`'s operations?
pub(crate) fn is_op(op: i32) -> bool {
    almide_wasm::host_ops::WASMHOST.contains(&op) || almide_wasm::host_ops::WASMHOST_PREPARED.contains(&op)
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

    fn pairs(&mut self) -> Result<Vec<(String, String)>, String> {
        (0..self.count()?).map(|_| Ok((self.text()?, self.text()?))).collect()
    }

    fn count(&mut self) -> Result<usize, String> {
        usize::try_from(self.int()?).map_err(|_| "wasmhost.run: malformed operand frame".to_string())
    }
}

/// The guest's bytes and its settings, read from the frame.
fn operands(frame: &[u8]) -> Result<(Vec<u8>, almide_wasmhost::Settings), String> {
    let mut c = Cells { rest: frame };
    operands_from(&mut c)
}

fn operands_from(c: &mut Cells<'_>) -> Result<(Vec<u8>, almide_wasmhost::Settings), String> {
    let wasm = c.bytes()?.to_vec();
    let stdin = c.bytes()?.to_vec();
    let inherit_stdin = c.int()? != 0;
    let given_stdin = c.int()? != 0;
    let capture = c.int()?;
    let memory_bytes = c.int()?;
    let fuel = c.int()?;
    let timeout_ms = c.int()?;
    let compiled_dir = c.text()?;
    let compiled_readonly = c.int()? != 0;
    let args = (0..c.count()?).map(|_| c.text()).collect::<Result<Vec<_>, _>>()?;
    let env = c.pairs()?;
    let dirs = (0..c.count()?)
        .map(|_| Ok(almide_wasmhost::Dir { host: c.text()?, guest: c.text()?, readonly: c.int()? != 0 }))
        .collect::<Result<Vec<_>, String>>()?;
    let settings = almide_wasmhost::Settings::from_operands(almide_wasmhost::Operands { args, env, inherit_stdin, given_stdin, stdin, capture, dirs, memory_bytes, fuel, timeout_ms, compiled_dir, compiled_readonly });
    Ok((wasm, settings))
}

fn cell(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(&(bytes.len() as i64).to_le_bytes());
    out.extend_from_slice(bytes);
}

fn int(out: &mut Vec<u8>, n: i64) {
    cell(out, &n.to_le_bytes());
}

fn texts(out: &mut Vec<u8>, items: &[String]) {
    int(out, items.len() as i64);
    for item in items {
        cell(out, item.as_bytes());
    }
}

/// The end of a run as its cells: kind, exit code, trap text, stdout, stderr.
fn end_cells(out: &mut Vec<u8>, outcome: almide_wasmhost::Outcome) {
    let (kind, code, text) = outcome.ended.parts();
    int(out, kind);
    int(out, code);
    cell(out, text.as_bytes());
    cell(out, &outcome.stdout);
    cell(out, &outcome.stderr);
}

/// A run of `run_with` the program is answering, and the question it was
/// last asked (its kind, and where the answer goes).
struct Answering {
    running: almide_wasmhost::StartedRun,
    pending: Option<(i64, tokio::sync::oneshot::Sender<almide_wasmhost::Answer>)>,
}

/// The runs of `run_with` in progress, by handle. A hook may start a run of
/// its own, so several are open at once, the innermost answered first.
static ANSWERING: std::sync::Mutex<Vec<Option<std::sync::Arc<std::sync::Mutex<Answering>>>>> = std::sync::Mutex::new(Vec::new());

fn answering(handle: i64) -> Result<std::sync::Arc<std::sync::Mutex<Answering>>, String> {
    let runs = ANSWERING.lock().unwrap_or_else(|p| p.into_inner());
    usize::try_from(handle).ok().and_then(|i| runs.get(i).cloned().flatten()).ok_or_else(|| format!("wasmhost.run_with: no run {handle}"))
}

/// The handle the program answers `running` by.
fn open(running: almide_wasmhost::StartedRun) -> i64 {
    let mut runs = ANSWERING.lock().unwrap_or_else(|p| p.into_inner());
    let place = runs.iter().position(Option::is_none).unwrap_or(runs.len());
    if place == runs.len() {
        runs.push(None);
    }
    runs[place] = Some(std::sync::Arc::new(std::sync::Mutex::new(Answering { running, pending: None })));
    place as i64
}

fn finish(handle: i64) {
    let mut runs = ANSWERING.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(slot) = usize::try_from(handle).ok().and_then(|i| runs.get_mut(i)) {
        *slot = None;
    }
}

/// An outgoing request as the policy functions take it (native's
/// `almide_wasmhost_asked`): method, scheme, host, port, path, query, header
/// names, header values, the body's state (0 not read, 1 read, 2 too large)
/// and the body.
fn asked(out: &mut Vec<u8>, head: &almide_wasmhost::Head, seen: &almide_wasmhost::Seen) {
    for text in [&head.method, &head.scheme, &head.host] {
        cell(out, text.as_bytes());
    }
    int(out, i64::from(head.port));
    cell(out, head.path.as_bytes());
    cell(out, head.query.as_bytes());
    texts(out, &head.headers.iter().map(|(name, _)| name.clone()).collect::<Vec<_>>());
    texts(out, &head.headers.iter().map(|(_, value)| value.clone()).collect::<Vec<_>>());
    let (state, body): (i64, &[u8]) = match seen {
        almide_wasmhost::Seen::NotRead => (0, &[]),
        almide_wasmhost::Seen::Read(bytes) => (1, bytes),
        almide_wasmhost::Seen::TooLarge => (2, &[]),
    };
    int(out, state);
    cell(out, body);
}

/// A question as the program reads it: its kind (0 socket, 1 lookup, 2
/// request, 3 sent), then what the policy function is given.
fn question(call: &almide_wasmhost::Call) -> (i64, Vec<u8>) {
    let mut out = Vec::new();
    let kind = match call {
        almide_wasmhost::Call::Socket(used, address) => {
            int(&mut out, 0);
            cell(&mut out, used.as_bytes());
            cell(&mut out, address.ip().to_string().as_bytes());
            int(&mut out, i64::from(address.port()));
            0
        }
        almide_wasmhost::Call::Lookup(name) => {
            int(&mut out, 1);
            cell(&mut out, name.as_bytes());
            1
        }
        almide_wasmhost::Call::Request(head, seen) => {
            int(&mut out, 2);
            asked(&mut out, head, seen);
            2
        }
        almide_wasmhost::Call::Sent(head, seen, sent) => {
            int(&mut out, 3);
            asked(&mut out, head, seen);
            match sent {
                almide_wasmhost::Sent::Received { address, status, headers, body } => {
                    int(&mut out, 1);
                    cell(&mut out, address.to_string().as_bytes());
                    int(&mut out, i64::from(*status));
                    texts(&mut out, &headers.iter().map(|(name, _)| name.clone()).collect::<Vec<_>>());
                    texts(&mut out, &headers.iter().map(|(_, value)| value.clone()).collect::<Vec<_>>());
                    int(&mut out, i64::from(body.is_some()));
                    cell(&mut out, body.as_deref().unwrap_or_default());
                }
                almide_wasmhost::Sent::NotSent(error) => {
                    int(&mut out, 0);
                    cell(&mut out, error.as_bytes());
                    int(&mut out, 0);
                    texts(&mut out, &[]);
                    texts(&mut out, &[]);
                    int(&mut out, 0);
                    cell(&mut out, &[]);
                }
            }
            3
        }
    };
    (kind, out)
}

/// The program's answer to a question of `kind`, read from its cells.
fn answer(kind: i64, c: &mut Cells<'_>) -> Result<almide_wasmhost::Answer, String> {
    let list = |c: &mut Cells<'_>| -> Result<Vec<String>, String> { (0..c.count()?).map(|_| c.text()).collect() };
    Ok(match kind {
        0 => almide_wasmhost::Answer::Socket(almide_wasmhost::socket_reply_of(c.int()?, &c.text()?, c.int()?)),
        1 => {
            let found = c.int()? != 0;
            almide_wasmhost::Answer::Addresses(if found { Some(almide_wasmhost::addresses_of(&list(c)?)) } else { None })
        }
        2 => {
            let k = c.int()?;
            let number = c.int()?;
            let message = c.text()?;
            let addresses = list(c)?;
            let names = list(c)?;
            let values = list(c)?;
            let keep = c.int()? != 0;
            let body = c.bytes()?.to_vec();
            let replace = c.bytes()?;
            almide_wasmhost::Answer::Reply(almide_wasmhost::reply_of(almide_wasmhost::PolicyReply {
                kind: k,
                number,
                message,
                addresses: &addresses,
                headers: names.into_iter().zip(values).collect(),
                keep,
                body,
                replace,
            }))
        }
        _ => almide_wasmhost::Answer::Noted,
    })
}

/// Serve one operation. `flush` runs before a guest that shares this
/// program's stdout starts, as native flushes its own.
pub(crate) fn call(op: i32, frame: &[u8], flush: &dyn Fn()) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    match op - OP_RUN {
        // run: the frame in, the end out.
        0 => {
            let (wasm, settings) = operands(frame)?;
            if settings.capture == 0 {
                flush();
            }
            let outcome = almide_wasmhost::run(&wasm, settings, None)?;
            end_cells(&mut out, outcome);
        }
        // run_with's start: the frame and the policy's two switches in, the
        // run's handle out.
        1 => {
            let mut c = Cells { rest: frame };
            let (wasm, settings) = operands_from(&mut c)?;
            let sockets = c.int()? != 0;
            let lookups = c.int()? != 0;
            if settings.capture == 0 {
                flush();
            }
            let running = almide_wasmhost::start(&wasm, settings, Some((sockets, lookups)))?;
            int(&mut out, open(running));
        }
        // The next question, or (kind 4) the run's end.
        2 => {
            let handle = Cells { rest: frame }.int()?;
            let run = answering(handle)?;
            let mut run = run.lock().unwrap_or_else(|p| p.into_inner());
            match run.running.next_step() {
                almide_wasmhost::Step::Ask(call, reply) => {
                    let (kind, asked) = question(&call);
                    run.pending = Some((kind, reply));
                    out = asked;
                }
                almide_wasmhost::Step::Done(outcome) => {
                    drop(run);
                    finish(handle);
                    int(&mut out, 4);
                    end_cells(&mut out, outcome?);
                }
            }
        }
        // The program's answer to the question it was last asked.
        3 => {
            let mut c = Cells { rest: frame };
            let handle = c.int()?;
            let run = answering(handle)?;
            let mut run = run.lock().unwrap_or_else(|p| p.into_inner());
            let (kind, reply) = run.pending.take().ok_or_else(|| "wasmhost.run_with: an answer with no question".to_string())?;
            let _ = reply.send(answer(kind, &mut c)?);
        }
        // prepare: the guest's name and slots, then a run's frame in; why the
        // pool cannot hold it out, empty when it is ready.
        OP_PREPARE => {
            let mut c = Cells { rest: frame };
            let name = c.text()?;
            let slots = c.int()?;
            let (wasm, settings) = operands_from(&mut c)?;
            out = almide_wasmhost::prepare_guest(&name, &wasm, settings, slots)?.unwrap_or_default().into_bytes();
        }
        // invoke: the guest's name, stdin and added environment in, the end out.
        OP_INVOKE => {
            let mut c = Cells { rest: frame };
            let (name, stdin, env) = (c.text()?, c.bytes()?.to_vec(), c.pairs()?);
            if almide_wasmhost::prepared_shares_stdout(&name) {
                flush();
            }
            end_cells(&mut out, almide_wasmhost::invoke(&name, stdin, &env, None)?);
        }
        // invoke_with's start: the same, and the policy's two switches in, the
        // run's handle out; its questions and its end are run_with's.
        OP_INVOKE_START => {
            let mut c = Cells { rest: frame };
            let (name, stdin, env) = (c.text()?, c.bytes()?.to_vec(), c.pairs()?);
            let net = (c.int()? != 0, c.int()? != 0);
            if almide_wasmhost::prepared_shares_stdout(&name) {
                flush();
            }
            int(&mut out, open(almide_wasmhost::start_prepared(&name, stdin, &env, Some(net))?));
        }
        _ => return Err(format!("unknown wasmhost op {op}")),
    }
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
/// canonical-ABI lowering of `call: func(op: u32, frame: list<u8>) ->
/// result<list<u8>, string>` — `(op, frame_ptr, frame_len, retptr)`, the
/// operation the host op less 158, the answer's bytes placed
/// with the guest's `cabi_realloc` export, the discriminant at `retptr` and
/// `(ptr, len)` at `retptr + 4`.
pub(crate) fn link_run_import<T: 'static>(linker: &mut wasmtime::Linker<T>) -> anyhow::Result<()> {
    let ty = wasmtime::FuncType::new(linker.engine(), std::iter::repeat_n(wasmtime::ValType::I32, 4), []);
    linker.func_new("almide:wasmhost/run", "call", ty, |mut caller, params, _results| {
        let [op, ptr, len, ret] = [params[0].unwrap_i32(), params[1].unwrap_i32(), params[2].unwrap_i32(), params[3].unwrap_i32()];
        run_call(&mut caller, op, ptr, len, ret)
    })?;
    Ok(())
}

fn run_call<T>(caller: &mut wasmtime::Caller<'_, T>, op: i32, ptr: i32, len: i32, ret: i32) -> wasmtime::Result<()> {
    let mem = caller
        .get_export("memory")
        .and_then(|e| e.into_memory())
        .ok_or_else(|| wasmtime::Error::msg("almide:wasmhost/run: the guest exports no memory"))?;
    // Bounds-checked before anything is allocated (#4135).
    let frame = crate::host::read_guest(caller, mem, ptr, len)?;
    let (disc, answer) = match call(OP_RUN + op, &frame, &|| {}) {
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
