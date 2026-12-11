// wasmhost — a WebAssembly guest run from an Almide program (ADR-0043,
// #5135, #5136), on the wasmtime the toolchain already carries.
//
// The engine is almide-rt-core's wasmhost_core.rs, which the embedded wasm
// host includes too, so a guest run from a program compiled to wasm ends
// exactly as one run from a native program. This file adds what is native's
// alone: the operands as the generated code passes them, the policy's
// closures, and the flush of this program's stdout before a guest that
// shares it writes.
//
// NOTE: no top-level `use` — every runtime module is spliced flat into the
// generated crate.

include!("../../../crates/almide-rt-core/src/wasmhost_core.rs");


/// The run's operands, as both intrinsics spread them.
#[allow(clippy::too_many_arguments)]
fn almide_wasmhost_settings(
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
    compiled_dir: &str,
    compiled_readonly: bool,
) -> almide_wasmhost::Settings {
    let dirs = dir_hosts
        .iter()
        .zip(dir_guests)
        .zip(dir_readonly)
        .map(|((host, guest), readonly)| almide_wasmhost::Dir { host: host.to_string(), guest: guest.to_string(), readonly: *readonly })
        .collect();
    let settings = almide_wasmhost::Settings::from_operands(almide_wasmhost::Operands {
        args: args.iter().map(|arg| arg.to_string()).collect(),
        env: env_names.iter().zip(env_values).map(|(name, value)| (name.to_string(), value.to_string())).collect(),
        inherit_stdin,
        given_stdin,
        stdin: stdin.iter().copied().collect::<std::vec::Vec<u8>>(),
        capture,
        dirs,
        memory_bytes,
        fuel,
        timeout_ms,
        compiled_dir: compiled_dir.to_string(),
        compiled_readonly,
    });
    settings
}

/// Before a run: this program's stdout flushed for a guest that shares it,
/// so the guest writes after what the program wrote.
fn almide_wasmhost_ready(settings: &almide_wasmhost::Settings) -> Result<(), AlmideString> {
    if settings.capture == 0 {
        almide_stdout_flush();
    }
    Ok(())
}

/// A run's end as one frame of cells (each an i64 LE length and that many
/// bytes): the kind (0 an exit, 1 the deadline, 2 the fuel, 3 a trap) and the
/// exit code as eight-byte i64 LE cells, then the trap text, stdout and
/// stderr — the frame the embedded host answers on wasm, read by
/// stdlib/wasmhost.almd on both legs.
fn almide_wasmhost_end(outcome: Result<almide_wasmhost::Outcome, String>) -> Result<AlmideList<u8>, AlmideString> {
    let outcome = outcome.map_err(AlmideString::from)?;
    let (kind, code, text) = outcome.ended.parts();
    let mut frame = std::vec::Vec::new();
    for cell in [&kind.to_le_bytes()[..], &code.to_le_bytes()[..], text.as_bytes(), &outcome.stdout, &outcome.stderr] {
        frame.extend_from_slice(&(cell.len() as i64).to_le_bytes());
        frame.extend_from_slice(cell);
    }
    Ok(AlmideList::from(frame))
}

/// `wasmhost.__os_run`: a run with no network.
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
    compiled_dir: &str,
    compiled_readonly: bool,
) -> Result<AlmideList<u8>, AlmideString> {
    let settings = almide_wasmhost_settings(args, env_names, env_values, inherit_stdin, given_stdin, stdin, capture, dir_hosts, dir_guests, dir_readonly, memory_bytes, fuel, timeout_ms, compiled_dir, compiled_readonly);
    almide_wasmhost_ready(&settings)?;
    almide_wasmhost_end(almide_wasmhost::run(wasm, settings, None))
}

/// The request head and body as the policy closures take them: method,
/// scheme, host, port, path, query, header names, header values, body state
/// (0 not read, 1 read, 2 too large) and the body.
type AlmideWasmhostAsked = (AlmideString, AlmideString, AlmideString, i64, AlmideString, AlmideString, AlmideList<AlmideString>, AlmideList<AlmideString>, i64, AlmideRcCow<AlmideList<u8>>);

/// A reply as the request closure gives it: kind (0 refuse, 1 name not
/// found, 2 fail, 3 read the body, 4 forward, 5 answer), a number (the body
/// limit, or the answer's status), a message, the addresses, header names,
/// header values, keep, the answer's body, and what a forward replaces in
/// the response (cells: each value, then what replaces it).
type AlmideWasmhostReply = (i64, i64, AlmideString, AlmideList<AlmideString>, AlmideList<AlmideString>, AlmideList<AlmideString>, bool, AlmideRcCow<AlmideList<u8>>, AlmideRcCow<AlmideList<u8>>);

/// What became of a request: received, the address (or the error), the
/// status, header names, header values, whether the body was kept, and it.
type AlmideWasmhostSent = (bool, AlmideString, i64, AlmideList<AlmideString>, AlmideList<AlmideString>, bool, AlmideRcCow<AlmideList<u8>>);

/// A socket use's answer as the socket closure gives it: kind (0 deny, 1
/// allow, 2 bind elsewhere), and the address and port a bind is made at.
type AlmideWasmhostUse = (i64, AlmideString, i64);

type AlmideWasmhostSocketFn = std::rc::Rc<dyn Fn(AlmideString, AlmideString, i64) -> Result<AlmideWasmhostUse, AlmideString>>;
type AlmideWasmhostLookupFn = std::rc::Rc<dyn Fn(AlmideString) -> Result<Option<AlmideList<AlmideString>>, AlmideString>>;
type AlmideWasmhostRequestFn = std::rc::Rc<dyn Fn(AlmideWasmhostAsked) -> Result<AlmideWasmhostReply, AlmideString>>;
type AlmideWasmhostSentFn = std::rc::Rc<dyn Fn(AlmideWasmhostAsked, AlmideWasmhostSent) -> Result<(), AlmideString>>;

/// A program's policy, its decisions made by Almide closures. A closure that
/// fails is a refusal.
struct AlmideWasmhostPolicy {
    sockets: bool,
    lookups: bool,
    socket: AlmideWasmhostSocketFn,
    lookup: AlmideWasmhostLookupFn,
    request: AlmideWasmhostRequestFn,
    sent: AlmideWasmhostSentFn,
}

fn almide_wasmhost_strings(items: &[String]) -> AlmideList<AlmideString> {
    items.iter().map(|item| AlmideString::from(item.as_str())).collect()
}

fn almide_wasmhost_asked(head: &almide_wasmhost::Head, seen: &almide_wasmhost::Seen) -> AlmideWasmhostAsked {
    let names: std::vec::Vec<String> = head.headers.iter().map(|(name, _)| name.clone()).collect();
    let values: std::vec::Vec<String> = head.headers.iter().map(|(_, value)| value.clone()).collect();
    let (state, body) = match seen {
        almide_wasmhost::Seen::NotRead => (0, std::vec::Vec::new()),
        almide_wasmhost::Seen::Read(bytes) => (1, bytes.clone()),
        almide_wasmhost::Seen::TooLarge => (2, std::vec::Vec::new()),
    };
    (
        head.method.as_str().into(),
        head.scheme.as_str().into(),
        head.host.as_str().into(),
        i64::from(head.port),
        head.path.as_str().into(),
        head.query.as_str().into(),
        almide_wasmhost_strings(&names),
        almide_wasmhost_strings(&values),
        state,
        AlmideRcCow::from(AlmideList::from(body)),
    )
}

fn almide_wasmhost_pairs(names: &AlmideList<AlmideString>, values: &AlmideList<AlmideString>) -> std::vec::Vec<(String, String)> {
    names.iter().zip(values.iter()).map(|(name, value)| (name.to_string(), value.to_string())).collect()
}

impl almide_wasmhost::Policy for AlmideWasmhostPolicy {
    fn sockets(&self) -> bool {
        self.sockets
    }

    fn lookups(&self) -> bool {
        self.lookups
    }

    fn socket(&self, used: &str, address: std::net::IpAddr, port: u16) -> almide_wasmhost::SocketReply {
        match (self.socket)(used.into(), address.to_string().as_str().into(), i64::from(port)) {
            Ok((kind, at, port)) => almide_wasmhost::socket_reply_of(kind, &at, port),
            Err(_) => almide_wasmhost::SocketReply::Deny,
        }
    }

    fn lookup(&self, name: &str) -> Option<std::vec::Vec<std::net::IpAddr>> {
        let answered = (self.lookup)(name.into()).ok()??;
        Some(almide_wasmhost::addresses_of(&answered.iter().map(|address| address.to_string()).collect::<std::vec::Vec<String>>()))
    }

    fn request(&self, head: &almide_wasmhost::Head, seen: &almide_wasmhost::Seen) -> almide_wasmhost::Reply {
        let Ok((kind, number, message, addresses, names, values, keep, body, replace)) = (self.request)(almide_wasmhost_asked(head, seen)) else {
            return almide_wasmhost::Reply::Refuse;
        };
        almide_wasmhost::reply_of(almide_wasmhost::PolicyReply {
            kind,
            number,
            message: message.to_string(),
            addresses: &addresses.iter().map(|address| address.to_string()).collect::<std::vec::Vec<String>>(),
            headers: almide_wasmhost_pairs(&names, &values),
            keep,
            body: body.iter().copied().collect(),
            replace: &replace,
        })
    }

    fn sent(&self, head: &almide_wasmhost::Head, seen: &almide_wasmhost::Seen, sent: &almide_wasmhost::Sent) {
        let told: AlmideWasmhostSent = match sent {
            almide_wasmhost::Sent::Received { address, status, headers, body } => {
                let names: std::vec::Vec<String> = headers.iter().map(|(name, _)| name.clone()).collect();
                let values: std::vec::Vec<String> = headers.iter().map(|(_, value)| value.clone()).collect();
                (
                    true,
                    address.to_string().as_str().into(),
                    i64::from(*status),
                    almide_wasmhost_strings(&names),
                    almide_wasmhost_strings(&values),
                    body.is_some(),
                    AlmideRcCow::from(AlmideList::from(body.clone().unwrap_or_default())),
                )
            }
            almide_wasmhost::Sent::NotSent(error) => (false, error.as_str().into(), 0, AlmideList::from(std::vec::Vec::new()), AlmideList::from(std::vec::Vec::new()), false, AlmideRcCow::from(AlmideList::from(std::vec::Vec::<u8>::new()))),
        };
        let _ = (self.sent)(almide_wasmhost_asked(head, seen), told);
    }
}

/// `wasmhost.__os_run_with`: a run whose network the policy decides.
#[allow(clippy::too_many_arguments)]
pub fn almide_rt_wasmhost___os_run_with(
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
    compiled_dir: &str,
    compiled_readonly: bool,
    sockets: bool,
    lookups: bool,
    socket: std::rc::Rc<dyn Fn(AlmideString, AlmideString, i64) -> Result<AlmideWasmhostUse, AlmideString>>,
    lookup: std::rc::Rc<dyn Fn(AlmideString) -> Result<Option<AlmideList<AlmideString>>, AlmideString>>,
    request: std::rc::Rc<dyn Fn(AlmideWasmhostAsked) -> Result<AlmideWasmhostReply, AlmideString>>,
    sent: std::rc::Rc<dyn Fn(AlmideWasmhostAsked, AlmideWasmhostSent) -> Result<(), AlmideString>>,
) -> Result<AlmideList<u8>, AlmideString> {
    let settings = almide_wasmhost_settings(args, env_names, env_values, inherit_stdin, given_stdin, stdin, capture, dir_hosts, dir_guests, dir_readonly, memory_bytes, fuel, timeout_ms, compiled_dir, compiled_readonly);
    let policy = AlmideWasmhostPolicy { sockets, lookups, socket, lookup, request, sent };
    almide_wasmhost_ready(&settings)?;
    almide_wasmhost_end(almide_wasmhost::run(wasm, settings, Some(&policy)))
}

/// `wasmhost.__os_prepare`: a guest compiled and linked under a name. Empty
/// when it is ready; else why the pool cannot hold it.
#[allow(clippy::too_many_arguments)]
pub fn almide_rt_wasmhost___os_prepare(
    at: &str,
    wasm: &AlmideList<u8>,
    args: &[AlmideString],
    env_names: &[AlmideString],
    env_values: &[AlmideString],
    capture: i64,
    dir_hosts: &[AlmideString],
    dir_guests: &[AlmideString],
    dir_readonly: &[bool],
    memory_bytes: i64,
    fuel: i64,
    timeout_ms: i64,
    compiled_dir: &str,
    compiled_readonly: bool,
    slots: i64,
) -> Result<AlmideString, AlmideString> {
    let none = AlmideList::from(std::vec::Vec::<u8>::new());
    let settings = almide_wasmhost_settings(args, env_names, env_values, false, false, &none, capture, dir_hosts, dir_guests, dir_readonly, memory_bytes, fuel, timeout_ms, compiled_dir, compiled_readonly);
    almide_wasmhost::tell_when_crowded(almide_cores_taken);
    let why = almide_wasmhost::prepare_guest(at, wasm, settings, slots).map_err(AlmideString::from)?;
    Ok(AlmideString::from(why.unwrap_or_default()))
}

fn almide_wasmhost_invoke(at: &str, stdin: &AlmideList<u8>, env_names: &[AlmideString], env_values: &[AlmideString], policy: Option<&dyn almide_wasmhost::Policy>) -> Result<AlmideList<u8>, AlmideString> {
    if almide_wasmhost::prepared_shares_stdout(at) {
        almide_stdout_flush();
    }
    let env: std::vec::Vec<(String, String)> = env_names.iter().zip(env_values).map(|(name, value)| (name.to_string(), value.to_string())).collect();
    almide_wasmhost_end(almide_wasmhost::invoke(at, stdin.as_slice().to_vec(), &env, policy))
}

/// `wasmhost.__os_invoke`: one run of a prepared guest, with no network.
pub fn almide_rt_wasmhost___os_invoke(at: &str, stdin: &AlmideList<u8>, env_names: &[AlmideString], env_values: &[AlmideString]) -> Result<AlmideList<u8>, AlmideString> {
    almide_wasmhost_invoke(at, stdin, env_names, env_values, None)
}

/// `wasmhost.__os_invoke_with`: the same, its network the policy's.
#[allow(clippy::too_many_arguments)]
pub fn almide_rt_wasmhost___os_invoke_with(
    at: &str,
    stdin: &AlmideList<u8>,
    env_names: &[AlmideString],
    env_values: &[AlmideString],
    sockets: bool,
    lookups: bool,
    socket: std::rc::Rc<dyn Fn(AlmideString, AlmideString, i64) -> Result<AlmideWasmhostUse, AlmideString>>,
    lookup: std::rc::Rc<dyn Fn(AlmideString) -> Result<Option<AlmideList<AlmideString>>, AlmideString>>,
    request: std::rc::Rc<dyn Fn(AlmideWasmhostAsked) -> Result<AlmideWasmhostReply, AlmideString>>,
    sent: std::rc::Rc<dyn Fn(AlmideWasmhostAsked, AlmideWasmhostSent) -> Result<(), AlmideString>>,
) -> Result<AlmideList<u8>, AlmideString> {
    let policy = AlmideWasmhostPolicy { sockets, lookups, socket, lookup, request, sent };
    almide_wasmhost_invoke(at, stdin, env_names, env_values, Some(&policy))
}
