//! The embedded host's `http.serve` ops (#2650, C-367). The GUEST owns the
//! serve loop (stdlib/http_serve.almd): it binds once, then pulls one
//! request at a time and hands back one response, all inside the ONE
//! instance main runs in — so handler-visible state (values main computed
//! and the handler captured, the heap, the allocator) is the native
//! process's, request after request, never a fresh instance per request.
//! The host only moves bytes, through the SAME server core the native
//! runtime inlines (almide-rt-core's http_server_core), so the request the
//! handler reads and the response bytes the client receives are native's
//! by shared code.
//!
//! Ops (fs_call, a/b buffers, the usual `status<<32 | len` answer):
//!   70 bind   a = the port in decimal, or the port, the three limits and
//!             the host of `http.serve_with_limits` ([`bind_operand`], C-475);
//!             or `keep <ms>`, which binds nothing and has the next bind keep
//!             its connections (`http.serve_keep_alive`)
//!             → ok / err("bind failed: …")
//!   71 next   → ok(frames [method, target, body, k1, v1, …]), and one last
//!             cell `/<hex>` when the body is not UTF-8 (#5230), blocking
//!             until a request arrives; the connection is held for 72.
//!             ok(no frames) once a shutdown signal arrived: the guest's
//!             serve loop returns (ADR-0020 §5.6, #2692)
//!   72 reply  a = `<len>\n<payload>` cells (status, body, k1, v1, …) —
//!             the http_framed cell format — written to the held
//!             connection, which then closes, or is kept by the pool under
//!             `http.serve_keep_alive`
//!   75 run    a_len = the env of the guest's serve-loop closure: the host
//!             calls it and contains a handler abort to its request
//!             (#4203; host.rs `serve_contained`, [`abort_pending`])

use std::io::{BufWriter, Stdout, Write as _};
use std::net::TcpListener;
use std::sync::{Arc, Mutex, OnceLock};

use almide_rt_core::http_server_core::{
    HTTP_SERVER_DEFAULT_HOST, HTTP_SERVER_DEFAULT_LIMITS, HttpServerConn, HttpServerLimits, HttpServerPool, HttpServerWatch, http_server_pool,
    http_server_signal, http_server_watch, HTTP_SERVER_SIGNALS,
};

pub(crate) const OP_SERVE_BIND: i32 = almide_wasm::host_ops::nth(almide_wasm::host_ops::SERVE, 0);
pub(crate) const OP_SERVE_NEXT: i32 = almide_wasm::host_ops::nth(almide_wasm::host_ops::SERVE, 1);
pub(crate) const OP_SERVE_REPLY: i32 = almide_wasm::host_ops::nth(almide_wasm::host_ops::SERVE, 2);
const _: () = assert!(OP_SERVE_REPLY == *almide_wasm::host_ops::SERVE.end());
pub(crate) const OP_SERVE_RUN: i32 = *almide_wasm::host_ops::SERVE_RUN.start();

/// The run's connection pool and the connection whose response is pending.
/// The pool (the shared core's, #4021) accepts and reads up to 64 connections
/// at once under the 10 s request-head deadline, so a slow client holds one
/// of its workers, never the guest: the guest still handles one request at a
/// time, in the order requests arrive whole (C-367's one instance).
#[derive(Default)]
pub(crate) struct ServeState {
    pool: Option<HttpServerPool>,
    /// How long the next bind's connections are kept (`keep <ms>`).
    pub(crate) keep_alive_ms: i64,
    pending: Option<HttpServerConn>,
    /// The pending request's C-409 id (#4203): an abort answers it by name.
    pending_id: String,
    /// The shutdown watcher while the guest serves.
    watch: Option<HttpServerWatch>,
}

/// The product runner's stdout buffer, shared with the host's print ops.
pub(crate) type LiveOut = Arc<Mutex<BufWriter<Stdout>>>;

/// The run's stdout, which the forced stop flushes. Process-wide because
/// the signal handler is: one serving run per process (the product runner).
static FORCE_OUT: Mutex<Option<LiveOut>> = Mutex::new(None);

/// The forced stop (a second signal, or the drain outlasting the request
/// timeout): flush the run's stdout and exit 1. The buffer is behind a lock
/// the print ops share, so any thread can flush it — no handing back to the
/// guest's thread as native does. Once only: a racing second caller waits
/// for the first one's exit.
fn force_stop() {
    static STOPPING: OnceLock<()> = OnceLock::new();
    if STOPPING.set(()).is_err() {
        loop {
            std::thread::park();
        }
    }
    if let Some(out) = FORCE_OUT.lock().ok().and_then(|g| g.clone()) {
        let _ = out.lock().map(|mut w| w.flush());
    }
    std::process::exit(1);
}

/// Arm shutdown for a guest that bound a listener: the process's signal
/// handler (installed once; `ctrlc` has no uninstall) counts the signal, and
/// from the second on — during the drain or after `serve` returned — stops
/// the run by force. The first one is the watcher's to act on.
fn arm(listener: &TcpListener, drain_ms: u64, out: LiveOut) -> HttpServerWatch {
    remember_out(out);
    install();
    http_server_watch(listener, drain_ms, Box::new(force_stop))
}

/// The stdout the forced stop flushes.
pub(crate) fn remember_out(out: LiveOut) {
    if let Ok(mut g) = FORCE_OUT.lock() {
        *g = Some(out);
    }
}

fn install() {
    static INSTALLED: OnceLock<bool> = OnceLock::new();
    INSTALLED.get_or_init(|| {
        ctrlc::set_handler(|| {
            if http_server_signal() >= 2 {
                force_stop();
            }
        })
        .is_ok()
    });
}

/// The stop signals of a component the program serves (`wasmhost.serve`): the
/// same handler, counting from none again.
pub(crate) fn arm_signals() -> almide_rt_core::wasmhost_core::Signals {
    use std::sync::atomic::Ordering::SeqCst;
    HTTP_SERVER_SIGNALS.store(0, SeqCst);
    install();
    almide_rt_core::wasmhost_core::Signals { arrived: || HTTP_SERVER_SIGNALS.load(SeqCst), force: force_stop }
}

/// The bind op's operand: `<port>` for `http.serve`, or
/// `<port> <max_in_flight> <request_timeout_ms> <max_body_bytes> <host>` for
/// `http.serve_with_limits` (C-475) — the host is last, so whatever text it
/// holds is taken whole and refused by the bind if it is not an address.
///
/// The one-cell form is read as it was before the limits existed: the whole
/// operand trimmed, so a port with blanks around it is still that port. An
/// operand that is not the five-cell form is the one-cell form.
pub(crate) fn bind_operand(a: &str) -> (i64, HttpServerLimits, &str) {
    let mut cells = a.splitn(5, ' ');
    let port = cells.next().unwrap_or("");
    let mut int = || cells.next().and_then(|c| c.parse::<i64>().ok());
    match (port.parse::<i64>(), int(), int(), int()) {
        (Ok(port), Some(in_flight), Some(timeout_ms), Some(body)) => {
            (port, HttpServerLimits::of(in_flight, timeout_ms, body), cells.next().unwrap_or(""))
        }
        _ => (a.trim().parse().unwrap_or(0), HTTP_SERVER_DEFAULT_LIMITS, HTTP_SERVER_DEFAULT_HOST),
    }
}

fn raw_body_cell(body: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut cell = String::with_capacity(1 + 2 * body.len());
    cell.push('/');
    for b in body {
        cell.push(DIGITS[usize::from(b >> 4)] as char);
        cell.push(DIGITS[usize::from(b & 15)] as char);
    }
    cell
}

fn pack(status: i64, len: usize) -> i64 {
    (status << 32) | (len as i64 & 0xFFFF_FFFF)
}

fn err_s(m: String) -> (i64, Vec<u8>) {
    (pack(1, m.len()), m.into_bytes())
}

/// The host's http_framed cell parser: (first cell, second cell, pairs).
type ParseCells = fn(&str) -> Result<(String, String, Vec<(String, String)>), String>;

/// Serve one of the ops 70..=72; `frames` is the host's list encoding and
/// `parse_cells` its http_framed cell parser (both live in host.rs). `live`
/// is the product runner's stdout: only a live run handles shutdown signals
/// (the buffered test harness never serves a real client).
pub(crate) fn dispatch(
    state: &Mutex<ServeState>,
    live: Option<&LiveOut>,
    op: i32,
    a: &str,
    b: &[u8],
    frames: fn(&[String]) -> Vec<u8>,
    parse_cells: ParseCells,
) -> (i64, Vec<u8>) {
    let mut st = state.lock().expect("serve state");
    match op {
        OP_SERVE_BIND => {
            if let Some(ms) = a.strip_prefix("keep ") {
                st.keep_alive_ms = ms.parse().unwrap_or(0);
                return (pack(0, 0), Vec::new());
            }
            let (port, limits, host) = bind_operand(a);
            let limits = limits.keeping(std::mem::take(&mut st.keep_alive_ms));
            match almide_rt_core::http_server_core::http_server_bind_on(host, port) {
                Ok(l) => {
                    st.watch = live.map(|out| arm(&l, limits.request_timeout_ms, out.clone()));
                    st.pool = Some(http_server_pool(l, limits));
                    (pack(0, 0), Vec::new())
                }
                Err(m) => err_s(m),
            }
        }
        OP_SERVE_NEXT => {
            let Some(pool) = st.pool.as_ref() else {
                return err_s("http.serve: no listener bound".to_string());
            };
            let Some((stream, (method, path, body, headers))) = pool.next() else {
                // A shutdown signal: the pool's accept thread has closed the
                // listener (connections still queued are refused); dropping
                // the pool waits for the responses its workers still write,
                // then the watcher stops. The guest's loop ends on the empty
                // answer, `http.serve` returns, and the run flushes stdout
                // when main ends.
                st.pool = None;
                st.watch = None;
                return (pack(0, 0), Vec::new());
            };
            st.pending = Some(stream);
            let (body, raw) = almide_rt_core::http_server_core::http_server_body_text(body);
            st.pending_id = almide_rt_core::http_server_core::http_server_request_id(&method, &path, &body);
            let mut cells = vec![method, path, body];
            for (k, v) in headers {
                cells.push(k);
                cells.push(v);
            }
            cells.extend(raw.map(|b| raw_body_cell(&b)));
            let buf = frames(&cells);
            (pack(0, buf.len()), buf)
        }
        _ => {
            let Some(stream) = st.pending.take() else {
                return err_s("http.serve: no request pending".to_string());
            };
            // The cells' body is empty: the body crosses as bytes in `b` (#4311).
            let (status, _, headers) = match parse_cells(a) {
                Ok(p) => p,
                Err(m) => return err_s(m),
            };
            let status: i64 = status.parse().unwrap_or(0);
            // A client that hung up before the response is native's
            // `let _ = write_response(..)`: ignored, the loop goes on.
            let _ = almide_rt_core::http_server_core::http_server_write(stream, status, &headers, b);
            (pack(0, 0), Vec::new())
        }
    }
}

/// A runtime abort inside the handler of the pending request (#4203): answer
/// it with the fixed C-409 500 native's serve loop sends, and give back the
/// one stderr line naming the request and the abort. `None` when no request
/// is pending — the abort is not a handler's, and stays the run's abort.
pub(crate) fn abort_pending(state: &Mutex<ServeState>, abort: &str) -> Option<String> {
    use almide_rt_core::http_server_core::{http_server_handler_abort_line, http_server_handler_error_body, http_server_write};
    let mut st = state.lock().expect("serve state");
    let conn = st.pending.take()?;
    let id = std::mem::take(&mut st.pending_id);
    drop(st);
    let plain = [("Content-Type".to_string(), "text/plain".to_string())];
    let _ = http_server_write(conn, 500, &plain, http_server_handler_error_body(&id));
    Some(http_server_handler_abort_line(&id, abort))
}
