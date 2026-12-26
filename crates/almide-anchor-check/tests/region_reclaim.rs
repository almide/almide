use almide_anchor_check::{check_rc, decode, RcFns, RcReport};

fn module(body: &str) -> Vec<u8> {
    wat::parse_str(format!(
        r#"(module (memory 1)
             (global $heap (mut i32) (i32.const 0))
             (func $alloc (param i32) (result i32) i32.const 64)
             (func $free (param i32))
             (func $main (local i32 i32) {body}))"#
    ))
    .expect("wat")
}

fn rc(body: &str, events: &str) -> Result<RcReport, String> {
    let bytes = module(body);
    let bodies = decode(&bytes)?;
    let releases = [0u32].into_iter().collect();
    let mut r = RcReport::default();
    check_rc(&bodies, 0, RcFns { inc: None, releases: &releases, sigs: &Default::default(), judges: &[], alloc: None, flat: None, free: None }, &[(2, events.to_string())], &[vec![], vec![]], &mut r).map(|()| r)
}

const RESTORE: &str = "i32.const 0 local.get 0 i32.const 4 i32.add i32.const 64 memory.copy \
                       local.get 0 i32.load global.set $heap \
                       local.get 0 call $free";

#[test]
fn a_reclaim_is_held_to_the_restore_in_its_window() -> Result<(), String> {
    let r = rc(RESTORE, "w-@0-12")?;
    assert_eq!(r.frames, 1);
    rc(RESTORE, "w-@0-10")?;
    rc(&format!("nop nop {RESTORE} nop"), "w-@2-12")?;
    Ok(())
}

#[test]
fn a_reclaim_whose_window_misses_part_of_the_restore_is_refused() {
    assert!(rc(RESTORE, "w-@6-12").is_err());
    assert!(rc(RESTORE, "w-@0-9").is_err());
    assert!(rc(RESTORE, "w-").is_err());
    assert!(rc(RESTORE, "w-@?").is_err());
}

#[test]
fn a_reclaim_over_a_patched_restore_is_refused() {
    let no_copy = "local.get 0 i32.load global.set $heap local.get 0 call $free";
    assert!(rc(no_copy, "w-@0-12").is_err());
    let no_rewind = "i32.const 0 local.get 0 i32.const 4 i32.add i32.const 64 memory.copy \
                     local.get 0 i32.load drop local.get 0 call $free";
    assert!(rc(no_rewind, "w-@0-12").is_err());
    let other = "i32.const 0 local.get 0 i32.const 4 i32.add i32.const 64 memory.copy \
                 local.get 1 i32.load global.set $heap local.get 0 call $free";
    assert!(rc(other, "w-@0-12").is_err());
    assert!(rc("nop", "w-@0-1").is_err());
}

#[test]
fn a_reclaim_never_takes_a_release_call() {
    let released = "i32.const 0 local.get 0 i32.const 4 i32.add i32.const 64 memory.copy \
                    local.get 0 i32.load global.set $heap local.get 0 call $alloc drop";
    assert!(rc(released, "w-@0-13").is_err());
}
