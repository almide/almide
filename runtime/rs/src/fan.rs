pub fn almide_rt_fan_map<A: Clone, B: Clone>(
    items: AlmideList<A>,
    f: std::rc::Rc<dyn Fn(A) -> Result<B, AlmideString>>,
) -> Result<AlmideList<B>, AlmideString> {
    let __almide_r: Result<AlmideList<B>, AlmideString> = (|| {
        let mut out = AlmideList::with_capacity(items.len());
        let mut first_err: Option<AlmideString> = None;
        for item in items {
            match (f(item), &first_err) {
                (Ok(v), None) => out.push(v),
                (Err(e), None) => first_err = Some(e),
                _ => {}
            }
        }
        match first_err {
            Some(e) => Err(e),
            None => Ok(out),
        }
    })();
    __almide_r.map_err(Into::into)
}

pub fn almide_rt_fan_map_par<A: Send + Sync + Clone, B: Send + Clone, F: Fn(A) -> Result<B, AlmideString> + Send + Sync>(
    items: AlmideList<A>,
    f: F,
) -> Result<AlmideList<B>, AlmideString> {
    items.almide_share();
    let __almide_r: Result<AlmideList<B>, String> = (|| {
        let mut slots: std::vec::Vec<Option<Result<B, String>>> = (0..items.len()).map(|_| None).collect();
        if items.len() < 2 || almide_rt_list_par_sequential() {
            for (slot, item) in slots.iter_mut().zip(items) {
                *slot = Some(f(item).map_err(String::from));
            }
            return almide_fan_map_settle_slots(slots);
        }
        let site = almide_rt_fan_map_par::<A, B, F> as fn(AlmideList<A>, F) -> Result<AlmideList<B>, AlmideString> as usize;
        let n = items.len();
        let (workers, clock) = AlmideFanClock::offer(site, n);
        if workers < 2 {
            clock.calling(|| {
                for (slot, item) in slots.iter_mut().zip(items) {
                    *slot = Some(f(item).map_err(String::from));
                }
                ((), n)
            });
            clock.record();
            return almide_fan_map_settle_slots(slots);
        }
        let block = almide_fan_block(n, workers);
        let blocks: std::vec::Vec<_> = items.chunks(block).zip(slots.chunks_mut(block)).enumerate().collect();
        let group = almide_fan_group(blocks.len());
        almide_fan_panic_if_any(&group, almide_fan_deal(blocks, workers, |blocks| {
            for (b, (chunk, out)) in blocks {
                let _blk = almide_fan_enter(&group, b);
                clock.worker(out.iter_mut().zip(chunk.iter()), |(slot, item)| {
                    *slot = Some(f(item.clone()).map_err(String::from));
                    Some(true)
                });
            }
        }));
        clock.record();
        almide_fan_map_settle_slots(slots)
    })();
    __almide_r.map_err(Into::into)
}

fn almide_fan_wait_workers<'s, 'e>(s: &'s std::thread::Scope<'s, 'e>, more: &'s (dyn Fn() -> bool + Sync), work: &'s (dyn Fn() + Sync)) {
    if more() {
        if let Some(slot) = almide_fan_arm_slot(almide_fan_wait_threads_max().saturating_sub(1)) {
            let _ = almide_worker_thread().spawn_scoped(s, move || {
                let _slot = slot;
                almide_fan_wait_workers(s, more, work);
            });
        }
    }
    work();
}

/// `fan.map` over an effect callback that waits on the outside (#2594).
/// Elements start in list order; the observation is the sequential one.
pub fn almide_rt_fan_map_wait<A: Send + Sync + Clone, B: Send + Clone, F: Fn(A) -> Result<B, AlmideString> + Send + Sync>(
    items: AlmideList<A>,
    f: F,
) -> Result<AlmideList<B>, AlmideString> {
    let slots = almide_fan_wait_each(items, |item| f(item).map_err(String::from));
    almide_fan_map_settle_slots(slots).map_err(Into::into)
}

fn almide_fan_wait_each<A: Send + Sync + Clone, R: Send>(items: AlmideList<A>, f: impl Fn(A) -> R + Send + Sync) -> std::vec::Vec<Option<R>> {
    items.almide_share();
    let n = items.len();
    if n < 2 || almide_rt_list_par_sequential() {
        return items.into_iter().map(|item| Some(f(item))).collect();
    }
    let mut slots: std::vec::Vec<Option<R>> = (0..n).map(|_| None).collect();
    let group = almide_fan_group(n);
    let queue = AlmideFanBlocks::new(items.iter().zip(slots.iter_mut()).collect());
    let next = std::sync::atomic::AtomicUsize::new(0);
    let more = || next.load(std::sync::atomic::Ordering::Relaxed) < n;
    let left: std::sync::Mutex<Option<(usize, std::boxed::Box<dyn std::any::Any + Send>)>> = std::sync::Mutex::new(None);
    let work = || loop {
        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let Some((item, slot)) = queue.take(i) else { return };
        let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _elem = almide_fan_enter(&group, i);
            f(item.clone())
        }));
        match ran {
            Ok(v) => *slot = Some(v),
            Err(p) => {
                almide_abort_caught();
                next.store(n, std::sync::atomic::Ordering::Relaxed);
                let mut left = left.lock().unwrap_or_else(|e| e.into_inner());
                if left.as_ref().is_none_or(|(at, _)| i < *at) {
                    *left = Some((i, p));
                }
                return;
            }
        }
    };
    std::thread::scope(|s| {
        let (more, work): (&(dyn Fn() -> bool + Sync), &(dyn Fn() + Sync)) = (&more, &work);
        almide_fan_wait_workers(s, more, work);
    });
    if let Some((_, p)) = left.into_inner().unwrap_or_else(|e| e.into_inner()) {
        almide_resume(p);
    }
    drop(queue);
    slots
}

pub fn almide_rt_list_wait_map<A: Send + Sync + Clone, B: Send + Clone, F: Fn(A) -> B + Send + Sync>(xs: AlmideList<A>, f: F) -> AlmideList<B> {
    almide_fan_wait_each(xs, f).into_iter().map(|b| b.expect("list.wait_map: every slot is written by its worker")).collect()
}

fn almide_fan_map_settle_slots<B: Clone>(slots: std::vec::Vec<Option<Result<B, String>>>) -> Result<AlmideList<B>, String> {
    let mut out = AlmideList::with_capacity(slots.len());
    for slot in slots {
        match slot {
            Some(Ok(v)) => out.push(v),
            Some(Err(e)) => return Err(e),
            None => unreachable!("fan.map_par: an element that never ran"),
        }
    }
    Ok(out)
}

pub fn almide_rt_fan_race<T>(
    thunks: std::vec::Vec<impl Fn() -> Result<T, AlmideString>>,
) -> Result<T, AlmideString> {
    let __almide_r: Result<T, AlmideString> = (|| {
        match thunks.into_iter().next() {
            Some(thunk) => thunk(),
            None => Err(AlmideString::from("fan.race: no candidates")),
        }
    })();
    __almide_r.map_err(Into::into)
}

pub fn almide_rt_fan_any<T>(
    thunks: std::vec::Vec<impl Fn() -> Result<T, AlmideString>>,
) -> Result<T, AlmideString> {
    let __almide_r: Result<T, AlmideString> = (|| {
        for thunk in &thunks {
            if let Ok(val) = thunk() {
                return Ok(val);
            }
        }
        Err(AlmideString::from("fan.any: all candidates failed"))
    })();
    __almide_r.map_err(Into::into)
}

pub fn almide_rt_fan_any_map<A: Clone, B>(
    items: AlmideList<A>,
    f: std::rc::Rc<dyn Fn(A) -> Result<B, AlmideString>>,
) -> Result<B, AlmideString> {
    let __almide_r: Result<B, AlmideString> = (|| {
        for item in items {
            if let Ok(v) = f(item) {
                return Ok(v);
            }
        }
        Err(AlmideString::from("fan.any: all candidates failed"))
    })();
    __almide_r.map_err(Into::into)
}

pub fn almide_rt_fan_settle<T: Send + 'static + Clone>(
    thunks: std::vec::Vec<impl Fn() -> Result<T, AlmideString> + Send + Sync>,
) -> AlmideList<Result<T, AlmideString>> {
    let group = almide_fan_group(thunks.len());
    let group = &group;
    std::thread::scope(|s| {
        let handles: std::vec::Vec<_> = thunks
            .iter()
            .enumerate()
            .map(|(i, thunk)| s.spawn(move || {
                let _elem = almide_fan_enter(group, i);
                thunk().map_err(String::from)
            }))
            .collect();
        handles
            .into_iter()
            .map(|h| almide_fan_join(h).map_err(AlmideString::from))
            .collect()
    })
}

