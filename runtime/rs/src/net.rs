include!("../../../crates/almide-rt-core/src/net_core.rs");

static ALMIDE_NET: std::sync::Mutex<AlmideNetTables> =
    std::sync::Mutex::new(AlmideNetTables { streams: std::vec::Vec::new(), listeners: std::vec::Vec::new(), udps: std::vec::Vec::new() });

fn almide_net<R>(f: impl FnOnce(&mut AlmideNetTables) -> R) -> R {
    almide_net_request_sync();
    f(&mut ALMIDE_NET.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
}

static ALMIDE_NET_LENT: AlmideLent<AlmideNetOpened> = AlmideLent::new();

static ALMIDE_NET_HOOK: std::sync::Once = std::sync::Once::new();

fn almide_net_request_sync() {
    ALMIDE_NET_HOOK.call_once(|| almide_request_hook(almide_net_request));
    if ALMIDE_CONTAIN.with(|c| c.get()) && !almide_net_request_active() {
        almide_net_request_begin();
    }
}

fn almide_net_request(stage: u8) {
    match stage {
        0 => almide_net_request_begin(),
        1 => {
            let _ = (almide_net_request_end(), ALMIDE_NET_LENT.take());
        }
        ALMIDE_REQUEST_LENT => ALMIDE_NET_LENT.give(almide_net_request_end()),
        _ => {
            let mut opened = almide_net_request_end();
            opened.extend(ALMIDE_NET_LENT.take());
            ALMIDE_NET.lock().unwrap_or_else(std::sync::PoisonError::into_inner).close_opened(&opened);
        }
    }
}

fn almide_net_stream_io<R>(h: i64, f: impl FnOnce(&mut AlmideNetTables) -> Result<R, String>) -> Result<R, String> {
    let clone = almide_net(|t| t.stream(h)?.try_clone().map_err(|e| net_io_error_text("TcpStream", &e)))?;
    let mut scratch = AlmideNetTables::default();
    scratch.streams.resize_with(h as usize, || None);
    scratch.streams.push(Some(clone));
    f(&mut scratch)
}

fn almide_net_tcp_connect_unlocked(host: &str, port: i64) -> Result<i64, String> {
    let s = almide_net_each_out("tcp_connect", host, port, almide_net_dial)?;
    Ok(almide_net(|t| almide_net_slot(&mut t.streams, s)))
}

fn almide_net_tcp_accept_unlocked(h: i64) -> Result<i64, String> {
    let l = almide_net(|t| t.listener(h)?.try_clone().map_err(|e| net_io_error_text("tcp_accept", &e)))?;
    let s = almide_net_accept(&l).map_err(|e| net_io_error_text("tcp_accept", &e))?;
    Ok(almide_net(|t| almide_net_slot(&mut t.streams, s)))
}

pub fn almide_rt_net___os_tcp_connect(host: &str, port: i64) -> Result<i64, AlmideString> { let __almide_r: Result<i64, String> = (|| { almide_net_tcp_connect_unlocked(host, port) })(); __almide_r.map_err(Into::into) }

pub fn almide_rt_net___os_tcp_read(handle: i64, len: i64) -> Result<AlmideList<u8>, AlmideString> { let __almide_r: Result<AlmideList<u8>, String> = (|| { almide_net_stream_io(handle, |t| t.tcp_read(handle, len)) })(); __almide_r.map_err(Into::into) }

pub fn almide_rt_net___os_tcp_write(handle: i64, data: &[u8]) -> Result<(), AlmideString> { let __almide_r: Result<(), String> = (|| { almide_net_stream_io(handle, |t| t.tcp_write(handle, data)) })(); __almide_r.map_err(Into::into) }

pub fn almide_rt_net___os_tcp_close(handle: i64) -> Result<(), AlmideString> { let __almide_r: Result<(), String> = (|| { almide_net(|t| t.tcp_close(handle)) })(); __almide_r.map_err(Into::into) }

pub fn almide_rt_net___os_tcp_is_open(handle: i64) -> bool {
    almide_net(|t| t.tcp_is_open(handle))
}

pub fn almide_rt_net___os_tcp_read_timeout(handle: i64, len: i64, timeout_ms: i64) -> Result<AlmideList<u8>, AlmideString> { let __almide_r: Result<AlmideList<u8>, String> = (|| { almide_net_stream_io(handle, |t| t.tcp_read_timeout(handle, len, timeout_ms)) })(); __almide_r.map_err(Into::into) }

pub fn almide_rt_net___os_tcp_available(handle: i64) -> Result<i64, AlmideString> { let __almide_r: Result<i64, String> = (|| { almide_net_stream_io(handle, |t| t.tcp_available(handle)) })(); __almide_r.map_err(Into::into) }

pub fn almide_rt_net___os_tcp_listen(host: &str, port: i64) -> Result<i64, AlmideString> { let __almide_r: Result<i64, String> = (|| { almide_net(|t| t.tcp_listen(host, port)) })(); __almide_r.map_err(Into::into) }

pub fn almide_rt_net___os_tcp_local_port(handle: i64) -> Result<i64, AlmideString> { let __almide_r: Result<i64, String> = (|| { almide_net(|t| t.tcp_local_port(handle)) })(); __almide_r.map_err(Into::into) }

pub fn almide_rt_net___os_tcp_accept(handle: i64) -> Result<i64, AlmideString> { let __almide_r: Result<i64, String> = (|| { almide_net_tcp_accept_unlocked(handle) })(); __almide_r.map_err(Into::into) }

pub fn almide_rt_net___os_tcp_close_listener(handle: i64) -> Result<(), AlmideString> { let __almide_r: Result<(), String> = (|| { almide_net(|t| t.tcp_close_listener(handle)) })(); __almide_r.map_err(Into::into) }

pub fn almide_rt_net___os_tcp_set_timeout(handle: i64, timeout_ms: i64) -> Result<(), AlmideString> { let __almide_r: Result<(), String> = (|| { almide_net_stream_io(handle, |t| t.tcp_set_timeout(handle, timeout_ms)) })(); __almide_r.map_err(Into::into) }

fn almide_net_udp_io<R>(h: i64, f: impl FnOnce(&mut AlmideNetTables) -> Result<R, String>) -> Result<R, String> {
    let mut scratch = almide_net(|t| t.udp_scratch(h))?;
    f(&mut scratch)
}

pub fn almide_rt_net___os_udp_bind(host: &str, port: i64) -> Result<i64, AlmideString> { let __almide_r: Result<i64, String> = (|| { almide_net(|t| t.udp_bind(host, port)) })(); __almide_r.map_err(Into::into) }

pub fn almide_rt_net___os_udp_local_port(handle: i64) -> Result<i64, AlmideString> { let __almide_r: Result<i64, String> = (|| { almide_net(|t| t.udp_local_port(handle)) })(); __almide_r.map_err(Into::into) }

pub fn almide_rt_net___os_udp_send_to(handle: i64, data: &[u8], host: &str, port: i64) -> Result<(), AlmideString> { let __almide_r: Result<(), String> = (|| { almide_net_udp_io(handle, |t| t.udp_send_to(handle, data, host, port)) })(); __almide_r.map_err(Into::into) }

pub fn almide_rt_net___os_udp_recv_from(handle: i64, max: i64) -> Result<(AlmideList<u8>, AlmideString, i64), AlmideString> {
    let __almide_r: Result<(AlmideList<u8>, String, i64), String> = almide_net_udp_io(handle, |t| t.udp_recv_from(handle, max));
    __almide_r.map(|(d, h, p)| (d, h.into(), p)).map_err(Into::into)
}

pub fn almide_rt_net___os_udp_close(handle: i64) -> Result<(), AlmideString> { let __almide_r: Result<(), String> = (|| { almide_net(|t| t.udp_close(handle)) })(); __almide_r.map_err(Into::into) }

pub fn almide_rt_net___os_lookup_host(host: &str) -> Result<AlmideList<AlmideString>, AlmideString> {
    let __almide_r: Result<AlmideList<String>, String> = almide_net_lookup_host(host).map(AlmideList::from);
    __almide_r.map(|v| v.into_iter().map(Into::into).collect()).map_err(Into::into)
}
