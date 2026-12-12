// wasmhost_core's ceilings: the deadline and the memory a guest may have.
// `include!`d inside wasmhost_core.rs's `almide_wasmhost` module, so it shares
// that module's imports and types; inlined at embed time like every runtime
// `include!`.

    /// The deadline, kept two ways. A computing guest is stopped at its next
    /// loop or call once the epoch has passed the due time (`prepare`); a
    /// waiting guest runs no code for a trap to reach, so `hold` ends the
    /// wait itself by dropping the run.
    #[derive(Clone, Copy)]
    struct Deadline {
        due: Option<Instant>,
    }

    impl Deadline {
        fn arm(timeout_ms: u64) -> Deadline {
            Deadline { due: (timeout_ms > 0).then(|| Instant::now() + Duration::from_millis(timeout_ms)) }
        }

        async fn hold<T>(self, run: impl Future<Output = Result<T, Error>>) -> Result<T, Error> {
            let Some(due) = self.due else { return run.await };
            match tokio::time::timeout_at(due.into(), run).await {
                Ok(ended) => ended,
                Err(_) => Err(Error::new(Trap::Interrupt)),
            }
        }

        /// The guest's instance, made within the deadline. Making one runs the
        /// guest's start functions, so a ceiling met there ends the run as it
        /// would from its entry point on: the inner `Err`.
        async fn instance<T>(self, making: impl Future<Output = Result<T, Error>>) -> Result<Result<T, Error>, NotRun> {
            match self.hold(making).await {
                Ok(instance) => Ok(Ok(instance)),
                Err(error) if matches!(error.downcast_ref::<Trap>(), Some(Trap::Interrupt | Trap::OutOfFuel)) => Ok(Err(error)),
                Err(error) => Err(not_instantiated(error)),
            }
        }
    }

    fn prepare<T: 'static>(store: &mut Store<T>, settings: &Settings, deadline: Deadline) {
        if settings.fuel > 0 {
            let _ = store.set_fuel(settings.fuel);
        }
        if let Some(due) = deadline.due {
            store.set_epoch_deadline(1);
            store.epoch_deadline_callback(move |_| Ok(if Instant::now() >= due { UpdateDeadline::Interrupt } else { UpdateDeadline::Continue(1) }));
        }
    }

    /// What is left of `memory_bytes` for a guest: one sum for all its linear
    /// memories and all its tables, however many it has (wasmtime's own
    /// `StoreLimits` holds each memory to the number by itself). `None` is no
    /// ceiling.
    struct Room {
        left: Option<usize>,
    }

    /// What one table element is counted as: a pointer, which is what it is.
    const ELEMENT: usize = std::mem::size_of::<usize>();

    impl Room {
        fn of(settings: &Settings) -> Room {
            Room { left: (settings.memory_bytes > 0).then_some(settings.memory_bytes) }
        }

        fn take(&mut self, (current, desired): (usize, usize), maximum: Option<usize>, each: usize) -> bool {
            if maximum.is_some_and(|maximum| desired > maximum) {
                return false;
            }
            let Some(left) = self.left else { return true };
            let rest = desired.saturating_sub(current).checked_mul(each).and_then(|more| left.checked_sub(more));
            self.left = Some(rest.unwrap_or(left));
            rest.is_some()
        }
    }

    impl wasmtime::ResourceLimiter for Room {
        fn memory_growing(&mut self, current: usize, desired: usize, maximum: Option<usize>) -> wasmtime::Result<bool> {
            Ok(self.take((current, desired), maximum, 1))
        }

        fn table_growing(&mut self, current: usize, desired: usize, maximum: Option<usize>) -> wasmtime::Result<bool> {
            Ok(self.take((current, desired), maximum, ELEMENT))
        }
    }
