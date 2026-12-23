use std::io::{BufWriter, Stdout, Write as _};
use std::net::TcpListener;
use std::sync::{Arc, Mutex, OnceLock};

use almide_rt_core::http_server_core::{
    HTTP_SERVER_DEFAULT_HOST, HTTP_SERVER_DEFAULT_LIMITS, HttpServerConn, HttpServerLimits, HttpServerPool, HttpServerWatch, http_server_pool,
    http_server_signal, http_server_watch,
};

pub(crate) const OP_SERVE_BIND: i32 = almide_wasm::host_ops::nth(almide_wasm::host_ops::SERVE, 0);
pub(crate) const OP_SERVE_NEXT: i32 = almide_wasm::host_ops::nth(almide_wasm::host_ops::SERVE, 1);
pub(crate) const OP_SERVE_REPLY: i32 = almide_wasm::host_ops::nth(almide_wasm::host_ops::SERVE, 2);
const _: () = assert!(OP_SERVE_REPLY == *almide_wasm::host_ops::SERVE.end());
pub(crate) const OP_SERVE_RUN: i32 = *almide_wasm::host_ops::SERVE_RUN.start();

#[derive(Default)]
pub(crate) struct ServeState {
    pool: Option<HttpServerPool>,
    pub(crate) keep_alive_ms: i64,
    pending: Option<HttpServerConn>,
    pending_id: String,
    received: Option<Vec<u8>>,
    watch: Option<HttpServerWatch>,
}

pub(crate) type LiveOut = Arc<Mutex<BufWriter<Stdout>>>;

static FORCE_OUT: Mutex<Option<LiveOut>> = Mutex::new(None);

fn end(code: i32) {
    static STOPPING: OnceLock<()> = OnceLock::new();
    if STOPPING.set(()).is_err() {
        loop {
            std::thread::park();
        }
    }
    if let Some(out) = FORCE_OUT.lock().ok().and_then(|g| g.clone()) {
        let _ = out.lock().map(|mut w| w.flush());
    }
    std::process::exit(code);
}

fn arm(listener: &TcpListener, limits: HttpServerLimits, out: LiveOut) -> HttpServerWatch {
    static INSTALLED: OnceLock<bool> = OnceLock::new();
    if let Ok(mut g) = FORCE_OUT.lock() {
        *g = Some(out);
    }
    INSTALLED.get_or_init(|| {
        ctrlc::set_handler(|| {
            if http_server_signal() >= 2 {
                end(1);
            }
        })
        .is_ok()
    });
    http_server_watch(listener, limits, true, Box::new(end))
}

pub(crate) fn bind_operand(a: &str) -> (i64, HttpServerLimits, &str) {
    let mut cells = a.splitn(8, ' ');
    let port = cells.next().unwrap_or("");
    let mut int = || cells.next().and_then(|c| c.parse::<i64>().ok());
    match (port.parse::<i64>(), int(), int(), int(), int()) {
        (Ok(port), Some(in_flight), Some(timeout_ms), Some(body), Some(body_ms)) => {
            let handler_reads = cells.next() == Some("true");
            let stop_ms = cells.next().and_then(|c| c.parse().ok()).unwrap_or(timeout_ms);
            let limits = HttpServerLimits::of(in_flight, timeout_ms, body).reading(body_ms, handler_reads, stop_ms);
            (port, limits, cells.next().unwrap_or(""))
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

type ParseCells = fn(&str) -> Result<(String, String, Vec<(String, String)>), String>;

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
            if a == "receive" {
                return match st.pending.as_mut().and_then(HttpServerConn::receive) {
                    None => err_s(String::new()),
                    Some(Err(why)) => err_s(why),
                    Some(Ok(body)) => {
                        st.received = Some(body);
                        (pack(0, 0), Vec::new())
                    }
                };
            }
            if a == "refuse" {
                let Some(conn) = st.pending.take_if(|conn| conn.refused().is_some()) else { return err_s(String::new()) };
                let _ = almide_rt_core::http_server_core::http_server_refuse(conn);
                return (pack(0, 0), Vec::new());
            }
            let (port, limits, host) = bind_operand(a);
            let limits = limits.keeping(std::mem::take(&mut st.keep_alive_ms));
            match almide_rt_core::http_server_core::http_server_bind_on(host, port) {
                Ok(l) => {
                    st.watch = live.map(|out| arm(&l, limits, out.clone()));
                    st.pool = Some(http_server_pool(l, limits));
                    (pack(0, 0), Vec::new())
                }
                Err(m) => err_s(m),
            }
        }
        OP_SERVE_NEXT => {
            if let Some(body) = st.received.take() {
                let (body, raw) = almide_rt_core::http_server_core::http_server_body_text(body);
                let buf = frames(&[Some(body), raw.map(|b| raw_body_cell(&b))].into_iter().flatten().collect::<Vec<_>>());
                return (pack(0, buf.len()), buf);
            }
            let Some(pool) = st.pool.as_ref() else {
                return err_s("http.serve: no listener bound".to_string());
            };
            let Some((stream, (method, path, body, headers))) = pool.next() else {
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
            let (status, _, headers) = match parse_cells(a) {
                Ok(p) => p,
                Err(m) => return err_s(m),
            };
            let status: i64 = status.parse().unwrap_or(0);
            let _ = almide_rt_core::http_server_core::http_server_write(stream, status, &headers, b);
            (pack(0, 0), Vec::new())
        }
    }
}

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
