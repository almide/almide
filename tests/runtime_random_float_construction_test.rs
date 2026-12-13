#[allow(dead_code, clippy::all, clippy::pedantic)]
mod runtime_random {
    use almide_str::AlmideList;
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/runtime/rs/src/random.rs"
    ));
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/runtime/rs/src/sys.rs"));

    fn almide_abort(msg: impl std::fmt::Display) -> ! {
        panic!("{msg}")
    }

    fn almide_abort_oom() -> ! {
        panic!("out of memory")
    }

    pub fn float_from_u64(r: u64) -> f64 {
        almide_float_from_u64(r)
    }

    pub fn os_entropy(chunk: &mut [u8]) -> bool {
        almide_os_entropy(chunk)
    }

    #[cfg(windows)]
    pub fn set_console_ctrl_handler(handler: extern "system" fn(u32) -> i32, add: bool) -> bool {
        almide_rt_sys_ffi::set_console_ctrl_handler(handler, add)
    }
}

#[test]
fn every_boundary_draw_lands_below_one() {
    for r in [
        u64::MAX,
        u64::MAX - 1,
        u64::MAX - 1023,
        u64::MAX - 1024,
        u64::MAX - 2047,
        1u64 << 63,
        (1u64 << 63) - 1,
        1u64 << 53,
        (1u64 << 11) - 1,
    ] {
        let f = runtime_random::float_from_u64(r);
        assert!(
            (0.0..1.0).contains(&f),
            "almide_float_from_u64({r}) = {f}, outside [0, 1)"
        );
    }
}

#[test]
fn the_ends_of_the_u64_range_are_exact() {
    assert_eq!(runtime_random::float_from_u64(0), 0.0);
    assert_eq!(
        runtime_random::float_from_u64(u64::MAX),
        1.0 - f64::EPSILON / 2.0
    );
    assert_eq!(runtime_random::float_from_u64((1u64 << 11) - 1), 0.0);
    assert_eq!(
        runtime_random::float_from_u64(1u64 << 11),
        1.0 / 9007199254740992.0
    );
}

#[test]
fn the_public_draw_stays_in_range() {
    for _ in 0..100_000 {
        let f = runtime_random::almide_rt_random_float();
        assert!((0.0..1.0).contains(&f), "random.float() returned {f}");
    }
}

#[test]
fn random_bytes_fills_every_chunk() {
    for n in [0usize, 1, 255, 256, 257, 300, 1024] {
        assert_eq!(runtime_random::almide_rt_random_bytes(n as i64).len(), n);
    }
    let a = runtime_random::almide_rt_random_bytes(600);
    assert!(a[256..512].iter().any(|&b| b != 0), "second chunk never drawn");
    assert!(a[512..].iter().any(|&b| b != 0), "third chunk never drawn");
    assert_ne!(
        runtime_random::almide_rt_random_bytes(32),
        runtime_random::almide_rt_random_bytes(32)
    );
}

#[test]
#[should_panic(expected = "random.bytes: negative length -1")]
fn random_bytes_refuses_a_negative_length() {
    runtime_random::almide_rt_random_bytes(-1);
}

#[test]
fn the_os_random_source_answers_on_this_host() {
    let mut a = [0u8; 256];
    let mut b = [0u8; 256];
    assert!(runtime_random::os_entropy(&mut a), "the OS random source failed on this host");
    assert!(runtime_random::os_entropy(&mut b), "the OS random source failed on this host");
    assert!(a.iter().any(|&x| x != 0), "the OS random source left the buffer zeroed");
    assert_ne!(a, b, "two 256-byte OS draws were equal");
}

/// Ctrl-C and disarms when it returns. Its SAFETY: invariant is the prototype
/// (a PHANDLER_ROUTINE and a BOOL, wincon.h) and a handler alive for the whole
/// program. The OS answers for both here: the add succeeds, the remove finds
/// the very handler the add installed, and a second remove fails because it is
/// gone — a wrong signature or a mangled pointer cannot round-trip that way.
/// No console event is raised: the runner's other processes share its console.
#[cfg(windows)]
#[test]
fn the_console_ctrl_handler_is_added_and_removed_by_the_os() {
    extern "system" fn on_ctrl(_event: u32) -> i32 {
        0
    }
    assert!(runtime_random::set_console_ctrl_handler(on_ctrl, true), "SetConsoleCtrlHandler refused to add the handler");
    assert!(runtime_random::set_console_ctrl_handler(on_ctrl, false), "SetConsoleCtrlHandler did not find the handler it had just added");
    assert!(
        !runtime_random::set_console_ctrl_handler(on_ctrl, false),
        "SetConsoleCtrlHandler removed a handler a second time: the first remove did not take out the one the add installed"
    );
}
