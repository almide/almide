use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use almide_rt_core::http_client_core as core;

#[derive(Default)]
pub(crate) struct HttpCalls {
    next: u32,
    live: HashMap<u32, Arc<core::AlmideHttpCallShared>>,
    request: Option<u32>,
}

impl HttpCalls {
    pub(crate) fn request_begin(&mut self) {
        self.request = Some(self.next + 1);
    }

    pub(crate) fn request_end(&mut self) {
        self.request = None;
    }

    pub(crate) fn request_abort(&mut self) -> usize {
        let Some(first) = self.request.take() else { return 0 };
        let ids: Vec<u32> = self.live.keys().copied().filter(|id| *id >= first).collect();
        for id in &ids {
            if let Some(sh) = self.live.remove(id) {
                sh.cancel();
            }
        }
        ids.len()
    }
}

impl Drop for HttpCalls {
    fn drop(&mut self) {
        for sh in self.live.values() {
            sh.cancel();
        }
    }
}

fn pack(status: i64, len: usize) -> i64 {
    (status << 32) | (len as i64 & 0xFFFF_FFFF)
}

fn ok_text(t: String) -> (i64, Vec<u8>) {
    (pack(0, t.len()), t.into_bytes())
}

fn err_text(m: String) -> (i64, Vec<u8>) {
    (pack(1, m.len()), m.into_bytes())
}

fn cell(s: &str) -> String {
    format!("{}\n{}", s.chars().count(), s)
}

enum Limits {
    Named(i64, i64),
    Classic,
    Plain,
}

type StartFrame = (String, Vec<u8>, Limits, Vec<(String, String)>);

fn take_cell(rest: &[u8]) -> Result<(&[u8], &[u8]), String> {
    let nl = rest.iter().position(|&b| b == b'\n').ok_or_else(|| "malformed http call frame (missing length)".to_string())?;
    let n: usize = std::str::from_utf8(&rest[..nl])
        .ok()
        .and_then(|d| d.parse().ok())
        .ok_or_else(|| "malformed http call frame (bad length)".to_string())?;
    let tail = &rest[nl + 1..];
    let mut end = 0;
    for _ in 0..n {
        if end >= tail.len() {
            return Err("malformed http call frame (short cell)".to_string());
        }
        end += 1;
        while end < tail.len() && tail[end] & 0xC0 == 0x80 {
            end += 1;
        }
    }
    Ok((&tail[..end], &tail[end..]))
}

fn parse_start_frame(frame: &[u8]) -> Result<StartFrame, String> {
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    let int = |s: String| s.parse::<i64>().map_err(|_| "malformed http call frame (bad limit)".to_string());
    let (method, rest) = take_cell(frame)?;
    let (body, rest) = take_cell(rest)?;
    let (total, rest) = take_cell(rest)?;
    let (idle, mut rest) = take_cell(rest)?;
    let mut headers = Vec::new();
    while !rest.is_empty() {
        let (k, r1) = take_cell(rest)?;
        let (v, r2) = take_cell(r1)?;
        headers.push((text(k), text(v)));
        rest = r2;
    }
    let (total, idle) = (text(total), text(idle));
    let limits = match (total.as_str(), idle.as_str()) {
        ("classic", "classic") => Limits::Classic,
        ("plain", "plain") => Limits::Plain,
        _ => Limits::Named(int(total)?, int(idle)?),
    };
    Ok((text(method), body.to_vec(), limits, headers))
}

fn frames<S: AsRef<[u8]>>(items: &[S]) -> Vec<u8> {
    let mut b = Vec::new();
    for s in items {
        let s = s.as_ref();
        b.extend_from_slice(&(s.len() as u32).to_le_bytes());
        b.extend_from_slice(s);
    }
    b
}

pub(crate) fn open(calls: &Mutex<HttpCalls>, url: &str, frame: &[u8]) -> (i64, Vec<u8>) {
    let (method, body, limits, headers) = match parse_start_frame(frame) {
        Ok(f) => f,
        Err(m) => return err_text(m),
    };
    let spawned = match limits {
        Limits::Named(total_ms, idle_ms) => core::http_call_spawn(&method, url, &body, headers, total_ms, idle_ms),
        Limits::Classic => core::http_call_spawn_classic(&method, url, &body, headers),
        Limits::Plain => match std::str::from_utf8(&body) {
            Ok(body) => Ok(core::http_call_spawn_plain(&method, url, body, headers)),
            Err(_) => Err("malformed http call frame (body is not text)".to_string()),
        },
    };
    match spawned {
        Ok(sh) => {
            let mut t = calls.lock().unwrap_or_else(|p| p.into_inner());
            t.next += 1;
            let id = t.next;
            t.live.insert(id, sh);
            (pack(0, id as usize), Vec::new())
        }
        Err(m) => err_text(m),
    }
}

pub(crate) fn by_id(calls: &Mutex<HttpCalls>, op: i32, id: u32) -> (i64, Vec<u8>) {
    if op == 59 {
        let gone = calls.lock().unwrap_or_else(|p| p.into_inner()).live.remove(&id);
        if let Some(sh) = gone {
            sh.cancel();
        }
        return (0, Vec::new());
    }
    let Some(sh) = calls.lock().unwrap_or_else(|p| p.into_inner()).live.get(&id).cloned() else {
        return err_text(format!("unknown http call {id}"));
    };
    match op {
        54 => ok_text(if core::http_call_poll(&sh).is_some() { "1" } else { "0" }.to_string()),
        55 => match core::http_call_wait(&sh) {
            Ok((status, headers, body)) => {
                let mut items = vec![status.to_string().into_bytes(), body];
                for (k, v) in headers {
                    items.push(k.into_bytes());
                    items.push(v.into_bytes());
                }
                let b = frames(&items);
                (pack(0, b.len()), b)
            }
            Err(m) => err_text(m),
        },
        56 => ok_text(core::http_call_read_new(&sh)),
        57 => {
            sh.cancel();
            ok_text(String::new())
        }
        58 => {
            let (piece, ended) = core::http_call_stream_step(&sh);
            ok_text(match ended {
                None => format!("c{}", cell(&piece)),
                Some(Ok(())) => format!("o{}", cell(&piece)),
                Some(Err(e)) => format!("x{}{}", cell(&piece), e),
            })
        }
        _ => err_text(format!("unknown http call op {op}")),
    }
}
