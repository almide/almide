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

// ── The stop signals of a served component ──
//
// `http.serve`'s rules (http.rs, C-367): the first SIGTERM or SIGINT drains,
// a second flushes stdout and exits 1, and one that arrives after `serve`
// returned does the same while `main` goes on, since the handler stays.
mod almide_wasmhost_signals {
    use super::*;

    static ARRIVED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    fn arrived() -> usize {
        ARRIVED.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// The forced stop: flush stdout and exit 1, or return when a print in
    /// progress holds the buffer.
    fn force() {
        if almide_stdout_try_flush() {
            #[cfg(unix)]
            almide_rt_sys_ffi::exit_now(1);
            #[cfg(not(unix))]
            std::process::exit(1);
        }
    }

    pub const SIGNALS: almide_wasmhost::Signals = almide_wasmhost::Signals { arrived, force };

    #[cfg(unix)]
    extern "C" fn on_signal(_sig: i32) {
        if ARRIVED.fetch_add(1, std::sync::atomic::Ordering::SeqCst) >= 1 {
            force();
        }
    }

    /// Counts from none again, and installs the handler; answers what the
    /// signals did before. One the program was started with ignored stays
    /// ignored.
    #[cfg(unix)]
    pub fn arm() -> [(i32, almide_rt_sys_ffi::Disposition); 2] {
        use almide_rt_sys_ffi as ffi;
        ARRIVED.store(0, std::sync::atomic::Ordering::SeqCst);
        [ffi::SIGTERM, ffi::SIGINT].map(|sig| {
            let before = ffi::set_signal(sig, ffi::Disposition::handler(on_signal));
            if before == ffi::Disposition::IGNORE {
                ffi::set_signal(sig, ffi::Disposition::IGNORE);
            }
            (sig, before)
        })
    }

    /// A `serve` that ran on another thread than `main` (a `fan` arm) gives
    /// the signals back what they did before it.
    #[cfg(unix)]
    pub fn disarm(before: [(i32, almide_rt_sys_ffi::Disposition); 2]) {
        if std::thread::current().name() == Some("main") {
            return;
        }
        for (sig, disposition) in before {
            almide_rt_sys_ffi::set_signal(sig, disposition);
        }
    }

    // CTRL_C_EVENT = 0, CTRL_BREAK_EVENT = 1.
    #[cfg(windows)]
    extern "system" fn on_ctrl(event: u32) -> i32 {
        if event > 1 {
            return 0;
        }
        ARRIVED.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        1
    }

    #[cfg(windows)]
    pub fn arm() {
        ARRIVED.store(0, std::sync::atomic::Ordering::SeqCst);
        almide_rt_sys_ffi::set_console_ctrl_handler(on_ctrl, true);
    }

    #[cfg(windows)]
    pub fn disarm(_: ()) {
        almide_rt_sys_ffi::set_console_ctrl_handler(on_ctrl, false);
    }

    #[cfg(not(any(unix, windows)))]
    pub fn arm() {}

    #[cfg(not(any(unix, windows)))]
    pub fn disarm(_: ()) {}
}

/// `wasmhost.__os_listen` (#5138): a component bound to an address. Answers
/// its number and its port as two cells.
#[allow(clippy::too_many_arguments)]
pub fn almide_rt_wasmhost___os_listen(
    host: &str,
    port: i64,
    keep_alive: bool,
    max_in_flight: i64,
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
) -> Result<AlmideList<u8>, AlmideString> {
    let none = AlmideList::from(std::vec::Vec::<u8>::new());
    let settings = almide_wasmhost_settings(args, env_names, env_values, false, false, &none, capture, dir_hosts, dir_guests, dir_readonly, memory_bytes, fuel, timeout_ms, compiled_dir, compiled_readonly);
    let site = almide_wasmhost::listen(wasm, settings, &almide_wasmhost::Address { host: host.to_string(), port, keep_alive, max_in_flight }).map_err(AlmideString::from)?;
    let mut out = std::vec::Vec::new();
    let bound = i64::from(site.port());
    almide_wasmhost::int(&mut out, almide_wasmhost::keep_site(site));
    almide_wasmhost::int(&mut out, bound);
    Ok(AlmideList::from(out))
}

// ── A served component's answers, one closure for each thread ──
//
// The closure `wasmhost.serve` is given is an `Rc` and crosses no thread, so
// a thread that answers evaluates the served expression again, as `http.serve`
// does for its handler (http.rs, ADR-0020 §5.5): the hooks below are
// `@instance_factory`'s, and what they mean is written there.

type AlmideWasmhostAnswers = std::rc::Rc<dyn Fn(AlmideRcCow<AlmideList<u8>>) -> Result<AlmideRcCow<AlmideList<u8>>, AlmideString>>;
type AlmideWasmhostAnswersFactory = std::sync::Arc<dyn Fn() -> Result<AlmideWasmhostAnswers, AlmideString> + Send + Sync>;

enum AlmideWasmhostAnswersEntry {
    Here(Option<AlmideWasmhostAnswersFactory>),
    Offered(AlmideWasmhostAnswers, AlmideWasmhostAnswersFactory),
}

thread_local! {
    static ALMIDE_WASMHOST_ANSWERS_ENTRIES: std::cell::RefCell<std::vec::Vec<AlmideWasmhostAnswersEntry>> = const { std::cell::RefCell::new(std::vec::Vec::new()) };
}

pub struct AlmideWasmhostAnswersScope {
    depth: usize,
}

impl Drop for AlmideWasmhostAnswersScope {
    fn drop(&mut self) {
        // Dropped outside the borrow: an entry's closure may hold anything.
        let gone = ALMIDE_WASMHOST_ANSWERS_ENTRIES.with(|all| {
            let mut all = all.borrow_mut();
            let at = self.depth.min(all.len());
            all.split_off(at)
        });
        drop(gone);
    }
}

pub fn almide_wasmhost_answers_factory_mark() -> AlmideWasmhostAnswersScope {
    AlmideWasmhostAnswersScope { depth: ALMIDE_WASMHOST_ANSWERS_ENTRIES.with(|all| all.borrow().len()) }
}

fn almide_wasmhost_answers_enter(entry: AlmideWasmhostAnswersEntry) {
    ALMIDE_WASMHOST_ANSWERS_ENTRIES.with(|all| all.borrow_mut().push(entry));
}

pub fn almide_wasmhost_answers_factory_scope(build: impl Fn() -> Result<AlmideWasmhostAnswers, AlmideString> + Send + Sync + 'static) -> AlmideWasmhostAnswersScope {
    let scope = almide_wasmhost_answers_factory_mark();
    almide_wasmhost_answers_enter(AlmideWasmhostAnswersEntry::Here(Some(std::sync::Arc::new(build))));
    scope
}

pub fn almide_wasmhost_answers_here(answers: AlmideWasmhostAnswers, build: impl Fn() -> Result<AlmideWasmhostAnswers, AlmideString> + Send + Sync + 'static) -> AlmideWasmhostAnswers {
    almide_wasmhost_answers_enter(AlmideWasmhostAnswersEntry::Here(Some(std::sync::Arc::new(build))));
    answers
}

pub fn almide_wasmhost_answers_offered(answers: AlmideWasmhostAnswers, build: impl Fn() -> Result<AlmideWasmhostAnswers, AlmideString> + Send + Sync + 'static) -> AlmideWasmhostAnswers {
    almide_wasmhost_answers_enter(AlmideWasmhostAnswersEntry::Offered(answers.clone(), std::sync::Arc::new(build)));
    answers
}

pub trait AlmideWasmhostAnswersView {
    fn almide_wasmhost_answers(&self) -> &AlmideWasmhostAnswers;
}

impl AlmideWasmhostAnswersView for AlmideWasmhostAnswers {
    fn almide_wasmhost_answers(&self) -> &AlmideWasmhostAnswers {
        self
    }
}

impl<T: AlmideWasmhostAnswersView + ?Sized> AlmideWasmhostAnswersView for &T {
    fn almide_wasmhost_answers(&self) -> &AlmideWasmhostAnswers {
        (**self).almide_wasmhost_answers()
    }
}

pub fn almide_wasmhost_answers_selected(answers: impl AlmideWasmhostAnswersView) -> AlmideWasmhostAnswers {
    let answers = answers.almide_wasmhost_answers().clone();
    let factory = ALMIDE_WASMHOST_ANSWERS_ENTRIES.with(|all| {
        all.borrow().iter().rev().find_map(|entry| match entry {
            AlmideWasmhostAnswersEntry::Offered(offered, factory) if std::rc::Rc::ptr_eq(offered, &answers) => Some(factory.clone()),
            _ => None,
        })
    });
    almide_wasmhost_answers_enter(AlmideWasmhostAnswersEntry::Here(factory));
    answers
}

/// One question to the program, and its answer as the engine's cells.
fn almide_wasmhost_put(answers: &dyn Fn(AlmideRcCow<AlmideList<u8>>) -> Result<AlmideRcCow<AlmideList<u8>>, AlmideString>, question: std::vec::Vec<u8>) -> Result<std::vec::Vec<u8>, String> {
    let answer = answers(AlmideRcCow::from(AlmideList::from(question))).map_err(|error| error.to_string())?;
    Ok(answer.iter().copied().collect())
}

/// The threads of one served component that answer its guests' questions.
struct AlmideWasmhostDesk<'a> {
    service: &'a almide_wasmhost::Service,
    factory: Option<AlmideWasmhostAnswersFactory>,
    threads: std::sync::atomic::AtomicUsize,
    /// How many of them wait for a question.
    free: std::sync::atomic::AtomicUsize,
}

/// As many questions are answered at once as `http.serve` runs handlers.
const ALMIDE_WASMHOST_ANSWERING: usize = 64;

/// Answers questions with `answers` until the service has stopped, and starts
/// another thread when a question leaves none waiting for the next one.
fn almide_wasmhost_attend<'s>(scope: &'s std::thread::Scope<'s, '_>, desk: &'s AlmideWasmhostDesk<'_>, answers: &dyn Fn(AlmideRcCow<AlmideList<u8>>) -> Result<AlmideRcCow<AlmideList<u8>>, AlmideString>) {
    use std::sync::atomic::Ordering::SeqCst;
    loop {
        desk.free.fetch_add(1, SeqCst);
        let asked = desk.service.next();
        let others = desk.free.fetch_sub(1, SeqCst) - 1;
        let Some((call, reply)) = asked else { return };
        if others == 0 {
            almide_wasmhost_join_in(scope, desk);
        }
        let (kind, question) = almide_wasmhost::question(&call);
        let decided = almide_wasmhost_put(answers, question).and_then(|cells| almide_wasmhost::answer_of(kind, &mut almide_wasmhost::Cells { rest: &cells }));
        // With no answer the engine refuses what was asked.
        if let Ok(decided) = decided {
            let _ = reply.send(decided);
        }
    }
}

fn almide_wasmhost_join_in<'s>(scope: &'s std::thread::Scope<'s, '_>, desk: &'s AlmideWasmhostDesk<'_>) {
    use std::sync::atomic::Ordering::SeqCst;
    let Some(factory) = desk.factory.clone() else { return };
    if !almide_wasmhost::take_one(&desk.threads, ALMIDE_WASMHOST_ANSWERING) {
        return;
    }
    let run = move || {
        almide_host_worker_enter();
        if let Ok(answers) = factory() {
            almide_wasmhost_attend(scope, desk, &*answers);
        }
        desk.threads.fetch_sub(1, SeqCst);
    };
    if almide_host_worker_thread().name("almide-wasmhost-answer".into()).spawn_scoped(scope, run).is_err() {
        desk.threads.fetch_sub(1, SeqCst);
    }
}

/// `wasmhost.__serve`: what `wasmhost.serve` is lowered to, its `GuestSite`
/// passed as the record's fields. The body is `almide_wasmhost_serve_on`, which
/// borrows the program's answers, as `http.serve`'s is `almide_http_serve_on`:
/// a native build that takes the closure without boxing it calls the same body.
pub fn almide_rt_wasmhost___serve(id: i64, _port: i64, answers: std::rc::Rc<dyn Fn(AlmideRcCow<AlmideList<u8>>) -> Result<AlmideRcCow<AlmideList<u8>>, AlmideString>>) -> Result<(), AlmideString> {
    almide_wasmhost_serve_on(id, &*answers)
}

/// The factory of the serve call running now, taken: the innermost entry when
/// it is this call's own. A call that registered none finds none.
fn almide_wasmhost_answers_factory_take() -> Option<AlmideWasmhostAnswersFactory> {
    ALMIDE_WASMHOST_ANSWERS_ENTRIES.with(|all| match all.borrow_mut().last_mut() {
        Some(AlmideWasmhostAnswersEntry::Here(factory)) => factory.take(),
        _ => None,
    })
}

fn almide_wasmhost_serve_on(id: i64, answers: &dyn Fn(AlmideRcCow<AlmideList<u8>>) -> Result<AlmideRcCow<AlmideList<u8>>, AlmideString>) -> Result<(), AlmideString> {
    // Taken before anything can fail, so it is this call's or nobody's.
    let factory = almide_wasmhost_answers_factory_take();
    let switches = almide_wasmhost_put(answers, almide_wasmhost::ask_switches())?;
    let net = almide_wasmhost::switches(&mut almide_wasmhost::Cells { rest: &switches })?;
    almide_stdout_flush();
    let signals = almide_wasmhost_signals::arm();
    let service = almide_wasmhost::serve_kept(id, net, almide_wasmhost_signals::SIGNALS)?;
    let desk = AlmideWasmhostDesk { service: &service, factory, threads: 1.into(), free: 0.into() };
    std::thread::scope(|scope| almide_wasmhost_attend(scope, &desk, answers));
    almide_wasmhost_signals::disarm(signals);
    Ok(())
}
