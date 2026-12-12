//! `wasmhost`'s prepared guests (#5137) under many threads at once: runs with
//! no deadline that never end hold up no other run, and the instances a guest
//! may have are given back however a run ends. What a program sees is
//! tests/wasmhost_prepared_test.rs's.
#![cfg(feature = "wasmhost")]
use std::time::{Duration, Instant};

use almide_rt_core::wasmhost_core::{invoke, prepare_guest, start_prepared, Ended, Operands, Settings, StartedRun, Step};

/// A module whose `_start` is `body`.
fn command(body: &[u8]) -> Vec<u8> {
    let mut wasm = b"\0asm\x01\0\0\0\x01\x04\x01\x60\0\0\x03\x02\x01\0\x07\x0a\x01\x06_start\0\0\x0a".to_vec();
    wasm.extend([body.len() as u8 + 4, 1, body.len() as u8 + 2, 0]);
    wasm.extend(body);
    wasm.push(0x0b);
    wasm
}

fn settings(fuel: i64, timeout_ms: i64) -> Settings {
    Settings::from_operands(Operands {
        args: vec![],
        env: vec![],
        inherit_stdin: false,
        given_stdin: false,
        stdin: vec![],
        capture: 64,
        dirs: vec![],
        memory_bytes: 0,
        fuel,
        timeout_ms,
        compiled_dir: String::new(),
        compiled_readonly: false,
    })
}

/// `loop br 0 end`, which never ends.
const SPIN: &[u8] = &[0x03, 0x40, 0x0c, 0x00, 0x0b];

#[test]
fn runs_that_take_every_turn_hold_up_no_other() -> Result<(), String> {
    let cores = std::thread::available_parallelism().map_err(|error| error.to_string())?.get();
    // Long enough to outlast the quick run, and ended by fuel, not a deadline:
    // such a run never yields.
    prepare_guest("long", &command(SPIN), settings(3_000_000_000, 0), 0)?;
    prepare_guest("quick", &command(&[]), settings(0, 0), 0)?;
    let long: Vec<_> = (0..cores * 2).map(|_| std::thread::spawn(|| invoke("long", vec![], &[], None).map(|run| run.ended))).collect();
    std::thread::sleep(Duration::from_millis(100));
    let asked = Instant::now();
    assert!(matches!(invoke("quick", vec![], &[], None)?.ended, Ended::Exited(0)));
    let waited = asked.elapsed();
    let still_running = long.iter().any(|run| !run.is_finished());
    for run in long {
        assert!(matches!(run.join().expect("a long run's thread ends")?, Ended::OutOfFuel));
    }
    assert!(still_running, "the long runs ended before the quick one was asked for: {waited:?}");
    Ok(())
}

#[test]
fn an_instance_is_given_back_when_its_run_ends_or_is_dropped() -> Result<(), String> {
    prepare_guest("one", &command(SPIN), settings(0, 20), 1)?;
    let ended = |run: Result<StartedRun, String>| match run?.next_step() {
        Step::Done(outcome) => Ok::<_, String>(outcome?.ended),
        Step::Ask(..) => panic!("a core module asks nothing"),
    };
    let held = start_prepared("one", vec![], &[], None);
    assert!(matches!(ended(start_prepared("one", vec![], &[], None))?, Ended::PoolFull));
    assert!(matches!(ended(held)?, Ended::PastDeadline));
    let held = start_prepared("one", vec![], &[], None);
    assert!(matches!(ended(start_prepared("one", vec![], &[], None))?, Ended::PoolFull));
    drop(held);
    assert!(matches!(ended(start_prepared("one", vec![], &[], None))?, Ended::PastDeadline));
    Ok(())
}

#[test]
fn a_guest_the_pool_cannot_hold_is_told_when_it_is_prepared() {
    // A memory of 64-bit addresses, one page.
    let wide = b"\0asm\x01\0\0\0\x01\x04\x01\x60\0\0\x03\x02\x01\0\x05\x03\x01\x04\x01\x07\x0a\x01\x06_start\0\0\x0a\x04\x01\x02\0\x0b";
    assert!(prepare_guest("wide", wide, settings(0, 0), 0).unwrap().is_some());
    // A table larger than a slot's.
    let tables = b"\0asm\x01\0\0\0\x01\x04\x01\x60\0\0\x03\x02\x01\0\x04\x06\x01\x70\0\xc0\x84\x3d\x07\x0a\x01\x06_start\0\0\x0a\x04\x01\x02\0\x0b";
    assert!(prepare_guest("tables", tables, settings(0, 0), 0).unwrap().is_some());
    // Not a command: an error, as `run` has it.
    assert!(prepare_guest("library", b"\0asm\x01\0\0\0", settings(0, 0), 0).is_err());
}
