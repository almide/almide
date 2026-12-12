// wasmhost_core's prepared guests (#5137): a guest compiled and linked once
// and run many times, each run a fresh instance from wasmtime's pooling
// allocator. `include!`d inside wasmhost_core.rs's `almide_wasmhost` module, so
// it shares that module's imports and types; inlined at embed time like every
// runtime `include!`.
//
// A run of a prepared guest is one `wasmhost.run` with the compiling and the
// linking already done: its own store, its own instance, its own view of the
// host from the same settings, and the same ends. Nothing of one run is seen
// by the next.
//
// The guest runs on the thread that asked for it while few others run: a
// server that answers each request on a thread of its own has that thread
// already, and giving the run to another and the answer back costs more than a
// small guest takes. With more in progress it goes to a runner, and as many run
// at a time as there are cores (`Turns`). A hook is answered by the asking thread between
// two steps of the guest, outside the runtime's scheduler, so it may start
// runs of its own, as `run_with`'s may.

    /// How much of a slot's linear memory (and of its tables) stays resident
    /// between runs and is reset in place. Above it, pages are handed back to
    /// the kernel, as wasmtime does by default with all of them: each then
    /// costs the next run a page fault, and the process a TLB shootdown on
    /// every core it runs on. On Linux 6.7 and later the pages a run touched
    /// are found with `PAGEMAP_SCAN`; elsewhere the whole span is reset.
    const KEEP_RESIDENT: usize = 1 << 20;

    /// A pool of wasmtime's default size: up to 1000 instances at once, each
    /// memory in a slot of 4 GiB of address space that is reserved, not used.
    /// A 64-bit memory is not held to a slot, so a guest with one does not
    /// compile for a pool.
    fn pool(config: &mut Config) {
        let mut pool = wasmtime::PoolingAllocationConfig::default();
        pool.linear_memory_keep_resident(KEEP_RESIDENT);
        pool.table_keep_resident(KEEP_RESIDENT);
        pool.pagemap_scan(wasmtime::Enabled::Auto);
        config.allocation_strategy(wasmtime::InstanceAllocationStrategy::Pooling(pool));
        config.wasm_memory64(false);
    }

    struct Prepared {
        engine: Engine,
        linked: Linked,
        settings: Settings,
        /// How many of this guest's runs there may be at once.
        slots: usize,
        used: std::sync::atomic::AtomicUsize,
    }

    /// The prepared guests of this process, by name. A run holds the one it
    /// started with, so preparing a name again changes the runs after it only.
    static PREPARED: LazyLock<std::sync::RwLock<HashMap<String, Arc<Prepared>>>> = LazyLock::new(Default::default);

    /// Prepares `bytes` under `name`, to be run under `settings` at most
    /// `slots` at a time (0 or less: as many as the pool holds). `Some` is why
    /// a guest that can run does not fit the pool; `Err` is one that cannot.
    pub fn prepare_guest(name: &str, bytes: &[u8], settings: Settings, slots: i64) -> Result<Option<String>, String> {
        let ceilings = Ceilings::of(&settings, true);
        kept_apart(&settings)?;
        let fitted = shared_engine(ceilings).and_then(|engine| Ok((compiled(ceilings, &engine, bytes, settings.keep.as_ref())?, engine)));
        let (code, engine) = match fitted {
            Ok(fitted) => fitted,
            Err(why) => {
                // A guest the ordinary engine takes is one the pool cannot hold.
                let ordinary = Ceilings::of(&settings, false);
                compiled(ordinary, &shared_engine(ordinary)?, bytes, settings.keep.as_ref())?;
                return Ok(Some(why));
            }
        };
        let linked = link_guest(&engine, &code)?;
        if matches!(&linked, Linked::Module(pre) if pre.module().get_export("_start").is_none()) {
            return Err("wasmhost.prepare: the module exports no `_start`; a guest is a WASI command".to_string());
        }
        let slots = usize::try_from(slots).ok().filter(|slots| *slots > 0).unwrap_or(usize::MAX);
        let prepared = Arc::new(Prepared { engine, linked, settings, slots, used: std::sync::atomic::AtomicUsize::new(0) });
        PREPARED.write().unwrap_or_else(|poisoned| poisoned.into_inner()).insert(name.to_string(), prepared);
        Ok(None)
    }

    /// Counts one more of at most `most`, when there is room. (A CAS loop, not
    /// `fetch_update`: newer toolchains deprecate it, as list.rs notes.)
    pub fn take_one(count: &std::sync::atomic::AtomicUsize, most: usize) -> bool {
        use std::sync::atomic::Ordering::{Relaxed, SeqCst};
        let mut now = count.load(Relaxed);
        while now < most {
            match count.compare_exchange_weak(now, now + 1, SeqCst, Relaxed) {
                Ok(_) => return true,
                Err(other) => now = other,
            }
        }
        false
    }

    /// One run's place among the instances its guest may have.
    struct Slot(Arc<Prepared>);

    impl Slot {
        fn take(prepared: Arc<Prepared>) -> Option<Slot> {
            take_one(&prepared.used, prepared.slots).then(|| Slot(prepared))
        }
    }

    impl Drop for Slot {
        fn drop(&mut self) {
            self.0.used.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
        }
    }

    /// Starts one run of the guest prepared under `name`, given `stdin` and
    /// `env` besides what it was prepared with. `net` as [`start`] takes it.
    pub fn start_prepared(name: &str, stdin: Vec<u8>, env: &[(String, String)], net: Option<(bool, bool)>) -> Result<StartedRun, String> {
        let found = PREPARED.read().unwrap_or_else(|poisoned| poisoned.into_inner()).get(name).cloned();
        let prepared = found.ok_or_else(|| "wasmhost.invoke: no guest is prepared under this name".to_string())?;
        let Some(slot) = Slot::take(prepared.clone()) else { return Ok(StartedRun { guest: Guest::NoPlace, capture: None }) };
        let capture = capture_of(&prepared.settings);
        let (tx, asks) = tokio::sync::mpsc::unbounded_channel::<Message>();
        let mut given = given(&prepared.settings, Input::Given(stdin), capture.as_ref(), net, net.map(|_| Asker::Running(tx)))?;
        for (name, value) in env {
            given.wasi.env(name, value);
        }
        let guest = Box::pin(async move {
            let Prepared { engine, linked, settings, .. } = &*slot.0;
            // Counted from the guest's first step, not from its wait for a turn.
            run_linked(engine, linked, given, settings, Deadline::arm(settings.timeout_ms)).await
        });
        Ok(StartedRun { guest: Guest::Here(Some(InHand { guest, asks })), capture })
    }

    /// Runs the guest prepared under `name` to its end.
    pub fn invoke(name: &str, stdin: Vec<u8>, env: &[(String, String)], policy: Option<&dyn Policy>) -> Result<Outcome, String> {
        start_prepared(name, stdin, env, policy.map(|policy| (policy.sockets(), policy.lookups())))?.finish(policy)
    }

    /// Whether the guest prepared under `name` writes to this program's own
    /// stdout.
    pub fn prepared_shares_stdout(name: &str) -> bool {
        PREPARED.read().unwrap_or_else(|poisoned| poisoned.into_inner()).get(name).is_some_and(|prepared| prepared.settings.capture == 0)
    }

    /// A guest between two steps. It is `Send`, so the next step may be taken
    /// by another thread.
    struct InHand {
        guest: Pin<Box<dyn Future<Output = Reached> + Send>>,
        asks: tokio::sync::mpsc::UnboundedReceiver<Message>,
    }

    impl InHand {
        /// Runs the guest on this thread until it asks something or ends.
        fn step(&mut self) -> Message {
            wasmtime_wasi::runtime::in_tokio(async {
                tokio::select! {
                    biased;
                    Some(asked) = self.asks.recv() => asked,
                    reached = &mut self.guest => Message::Done(reached),
                }
            })
        }

        /// The same in its turn: on this thread while few runs are in
        /// progress, else on a runner's. `None` is a step lost with its thread. The turn is over
        /// while a question is answered, since the hook may take long, or run
        /// a guest that needs one.
        fn advance(mut self) -> Option<(InHand, Message)> {
            {
                let mut now = turns();
                if now.running >= few() || !now.waiting.is_empty() {
                    let (back, taken) = mpsc::channel();
                    let step = Waiting { run: self, back };
                    if now.running < cores() && now.waiting.is_empty() {
                        now.running += 1;
                        give(now, step);
                    } else {
                        now.waiting.push_back(step);
                        drop(now);
                        if let Some(told) = CROWDED.get() {
                            told();
                        }
                    }
                    return wait(&taken);
                }
                now.running += 1;
                now.moved = Instant::now();
            }
            let turn = Turn;
            let said = self.step();
            drop(turn);
            Some((self, said))
        }
    }

    /// The runs in progress, held to one for each core: more threads than
    /// cores only compete for them. A step that finds every core taken waits
    /// here for a runner, a thread that goes from one waiting step to the next
    /// without giving up its core; waking the asking thread for each would
    /// leave the core idle until it is scheduled.
    ///
    /// A run may take as long as it likes, and every turn may be taken by such
    /// a one, so when steps wait and none has begun or ended for `STALL`, the
    /// one that has waited longest goes ahead, and one run more than cores is
    /// in progress until one ends.
    struct Turns {
        running: usize,
        waiting: VecDeque<Waiting>,
        /// The runners with nothing to do, the last to stop at the end: its
        /// caches are the warmest.
        idle: Vec<mpsc::Sender<Waiting>>,
        moved: Instant,
    }

    struct Waiting {
        run: InHand,
        back: mpsc::Sender<(InHand, Message)>,
    }

    const STALL: Duration = Duration::from_millis(10);

    /// Told each time a step has to wait for a core ([`tell_when_crowded`]).
    static CROWDED: std::sync::OnceLock<fn()> = std::sync::OnceLock::new();

    /// Has `told` called whenever guests have every core and another waits:
    /// threads of the program that only feed them do better to be few.
    pub fn tell_when_crowded(told: fn()) {
        let _ = CROWDED.set(told);
    }

    static TURNS: LazyLock<Mutex<Turns>> = LazyLock::new(|| Mutex::new(Turns { running: 0, waiting: VecDeque::new(), idle: Vec::new(), moved: Instant::now() }));

    fn turns() -> std::sync::MutexGuard<'static, Turns> {
        TURNS.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn cores() -> usize {
        static CORES: LazyLock<usize> = LazyLock::new(|| std::thread::available_parallelism().map_or(4, |cores| cores.get()));
        *CORES
    }

    /// How many steps are in progress at most when one is taken by the thread
    /// that asks for it. With more, a runner takes it: a thread that computes
    /// is scheduled later for the connection it reads next, which at 32
    /// requests at a time showed in the slowest of them.
    fn few() -> usize {
        (cores() / 4).max(1)
    }

    /// The end of a step taken by a runner, whichever step that was.
    fn wait(taken: &mpsc::Receiver<(InHand, Message)>) -> Option<(InHand, Message)> {
        loop {
            match taken.recv_timeout(STALL) {
                Ok(step) => return Some(step),
                Err(mpsc::RecvTimeoutError::Disconnected) => return None,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    let mut now = turns();
                    let stalled = now.moved.elapsed() >= STALL;
                    if let Some(first) = stalled.then(|| now.waiting.pop_front()).flatten() {
                        now.running += 1;
                        give(now, first);
                    }
                }
            }
        }
    }

    /// Gives `first`, whose turn is counted, to the runner that stopped last
    /// or to a new one.
    fn give(mut now: std::sync::MutexGuard<'static, Turns>, first: Waiting) {
        now.moved = Instant::now();
        let idle = now.idle.pop();
        drop(now);
        let first = match idle {
            Some(runner) => match runner.send(first) {
                Ok(()) => return,
                Err(mpsc::SendError(first)) => first,
            },
            None => first,
        };
        let turn = Turn;
        // Without a thread to be had the step is lost, and its turn given back.
        let _ = std::thread::Builder::new().name("almide-guest".into()).spawn(move || runner(turn, first));
    }

    /// Takes one waiting step after another in one turn, then waits to be
    /// given more. A runner there is no core for ends.
    fn runner(mut turn: Turn, first: Waiting) {
        let (me, given) = mpsc::channel::<Waiting>();
        let mut step = first;
        loop {
            let Waiting { mut run, back } = step;
            let said = run.step();
            let mut now = turns();
            now.moved = Instant::now();
            let next = if now.running > cores() { None } else { now.waiting.pop_front() };
            if let Some(next) = next {
                drop(now);
                let _ = back.send((run, said));
                step = next;
                continue;
            }
            now.running -= 1;
            std::mem::forget(turn);
            let stay = now.idle.len() < cores();
            if stay {
                now.idle.push(me.clone());
            }
            drop(now);
            let _ = back.send((run, said));
            if !stay {
                return;
            }
            let Ok(next) = given.recv() else { return };
            turn = Turn;
            step = next;
        }
    }

    /// One counted place among the runs in progress.
    struct Turn;

    impl Drop for Turn {
        /// The turn goes to the step that has waited longest, unless there
        /// are more runs than cores.
        fn drop(&mut self) {
            let mut now = turns();
            now.moved = Instant::now();
            let next = if now.running > cores() { None } else { now.waiting.pop_front() };
            match next {
                Some(next) => give(now, next),
                None => now.running -= 1,
            }
        }
    }
