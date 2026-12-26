use almide_anchor_check::{check_rc, decode, At, RcFns, RcReport};

mod common;
use common::module;

fn rc(body: &str, events: &str) -> Result<RcReport, String> {
    let bytes = module("(local i32 i32)", body);
    let bodies = decode(&bytes)?;
    let mut r = RcReport::default();
    let releases = [0u32].into_iter().collect();
    check_rc(&bodies, 0, RcFns { inc: None, releases: &releases, sigs: &Default::default(), judges: &[], alloc: None, flat: None, free: None }, &[(1, events.to_string())], &[vec![], vec![]], &mut r).map(|()| r)
}

#[test]
fn a_recorded_release_on_its_local_is_matched() -> Result<(), String> {
    let r = rc("local.get 0 call $alloc drop", "d0")?;
    assert_eq!((r.frames, r.events, r.calls), (1, 1, 1));
    rc("local.get 0 local.set 1 local.get 1 call $alloc drop", "d0")?;
    Ok(())
}

#[test]
fn a_dropped_release_a_doubled_one_and_one_on_another_local_are_refused() {
    assert!(rc("local.get 0 call $alloc drop", "").unwrap_err().contains("no call []; calls with no recorded event [d@1"));
    assert!(rc("local.get 0 call $alloc drop", "d0 d0").unwrap_err().contains("no call [d0]"));
    assert!(rc("local.get 1 call $alloc drop", "d0").is_err());
    assert!(rc("local.get 0 call $alloc drop local.get 0 call $alloc drop", "d0").is_err());
}

#[test]
fn a_dead_release_is_not_live_and_a_pre_abort_release_is_an_event() -> Result<(), String> {
    rc("return local.get 0 call $alloc drop", "")?;
    assert!(rc("local.get 0 call $alloc drop unreachable", "").unwrap_err().contains("calls with no recorded event [d@"));
    let r = rc("local.get 0 call $alloc drop unreachable", "d0")?;
    assert_eq!((r.frames, r.calls), (1, 1));
    Ok(())
}

#[test]
fn a_rebind_release_matches_a_release_or_the_judge_on_its_local() -> Result<(), String> {
    let bytes = module("(local i32 i32)", "local.get 0 call $alloc local.set 0");
    let bodies = decode(&bytes)?;
    let releases = std::collections::HashSet::new();
    let mut r = RcReport::default();
    check_rc(&bodies, 0, RcFns { inc: None, releases: &releases, sigs: &Default::default(), judges: &[At { func: 1, op: 1 }], alloc: None, flat: None, free: None }, &[(1, "o0".into())], &[vec![], vec![]], &mut r)?;
    assert_eq!((r.rebind_unmatched, r.judges_unmatched), (0, 0));
    let mut r = RcReport::default();
    check_rc(&bodies, 0, RcFns { inc: None, releases: &releases, sigs: &Default::default(), judges: &[], alloc: None, flat: None, free: None }, &[(1, "o0".into())], &[vec![], vec![]], &mut r)?;
    assert_eq!(r.rebind_unmatched, 1);
    Ok(())
}

#[test]
fn an_rc_call_inside_an_arm_window_needs_its_event() -> Result<(), String> {
    let bytes = module("(local i32 i32)", "local.get 0 call $alloc drop");
    let bodies = decode(&bytes)?;
    let releases = [0u32].into_iter().collect();
    assert!(check_rc(&bodies, 0, RcFns { inc: None, releases: &releases, sigs: &Default::default(), judges: &[], alloc: None, flat: None, free: None }, &[(1, String::new())], &[vec![(1, 0, 2)], vec![]], &mut RcReport::default()).is_err());
    check_rc(&bodies, 0, RcFns { inc: None, releases: &releases, sigs: &Default::default(), judges: &[], alloc: None, flat: None, free: None }, &[(1, "d-@0-2".into())], &[vec![(1, 0, 2)], vec![]], &mut RcReport::default())?;
    assert!(check_rc(&bodies, 0, RcFns { inc: None, releases: &releases, sigs: &Default::default(), judges: &[], alloc: None, flat: None, free: None }, &[(1, String::new())], &[vec![(1, 2, 2)], vec![]], &mut RcReport::default()).is_err());
    Ok(())
}

#[test]
fn an_arm_share_out_takes_only_the_rc_inc_in_its_own_window_on_its_variable() -> Result<(), String> {
    let bytes = module("(local i32 i32)", "local.get 0 call $alloc drop");
    let bodies = decode(&bytes)?;
    let none = std::collections::HashSet::new();
    let arms = [vec![(1, 0, 2)], vec![]];
    let run = |events: &str| check_rc(&bodies, 0, RcFns { inc: Some(0), releases: &none, sigs: &Default::default(), judges: &[], alloc: None, flat: None, free: None }, &[(1, events.to_string())], &arms, &mut RcReport::default());
    run("s0@0-2")?;
    assert!(run("s1@0-2").is_err());
    assert!(run("s0@2-2").is_err());
    assert!(run("s0").is_err());
    let gone = module("(local i32 i32)", "local.get 0 drop");
    assert!(check_rc(&decode(&gone)?, 0, RcFns { inc: Some(0), releases: &none, sigs: &Default::default(), judges: &[], alloc: None, flat: None, free: None }, &[(1, "s0@0-2".into())], &arms, &mut RcReport::default())
        .unwrap_err()
        .contains("no call [s0]"));
    Ok(())
}

#[test]
fn a_variables_release_inside_its_judge_is_matched() -> Result<(), String> {
    let bytes = module("(local i32 i32)", "local.get 0 call $alloc local.set 0");
    let bodies = decode(&bytes)?;
    let releases = std::collections::HashSet::new();
    let mut r = RcReport::default();
    check_rc(&bodies, 0, RcFns { inc: None, releases: &releases, sigs: &Default::default(), judges: &[At { func: 1, op: 1 }], alloc: None, flat: None, free: None }, &[(1, "d0".into())], &[vec![], vec![]], &mut r)?;
    assert!(check_rc(&bodies, 0, RcFns { inc: None, releases: &releases, sigs: &Default::default(), judges: &[], alloc: None, flat: None, free: None }, &[(1, "d0".into())], &[vec![], vec![]], &mut RcReport::default()).is_err());
    Ok(())
}

#[test]
fn a_write_inside_a_block_left_by_falling_through_still_defines_the_read() -> Result<(), String> {
    let r = rc("(block local.get 0 local.set 1) local.get 1 call $alloc drop", "d0")?;
    assert_eq!(r.calls, 1);
    assert!(rc("(block local.get 0 i32.eqz br_if 0 local.get 0 local.set 1) local.get 1 call $alloc drop", "d0").is_err());
    assert!(rc("local.get 0 (if (then local.get 0 local.set 1)) local.get 1 call $alloc drop", "d0").is_err());
    Ok(())
}

#[test]
fn an_unlogged_routine_or_element_release_is_refused() -> Result<(), String> {
    let releases: std::collections::HashSet<u32> = [0u32].into_iter().collect();
    let bytes = module("(local i32 i32)", "local.get 0 call $alloc drop");
    let bodies = decode(&bytes)?;
    let mut r = RcReport::default();
    assert!(check_rc(&bodies, 0, RcFns { inc: None, releases: &releases, sigs: &Default::default(), judges: &[], alloc: None, flat: None, free: None }, &[(1, String::new())], &[vec![], vec![(1, 0, 2)]], &mut r).is_err());
    assert!(check_rc(&bodies, 0, RcFns { inc: None, releases: &releases, sigs: &Default::default(), judges: &[], alloc: None, flat: None, free: None }, &[(1, String::new())], &[vec![(1, 0, 2)], vec![]], &mut RcReport::default()).is_err());
    let bytes = module("(local i32 i32)", "local.get 0 i32.load offset=12 call $alloc drop local.get 0 local.get 1 i32.store offset=12");
    let bodies = decode(&bytes)?;
    check_rc(&bodies, 0, RcFns { inc: None, releases: &releases, sigs: &Default::default(), judges: &[], alloc: None, flat: None, free: None }, &[(1, "r-@0-2".into())], &[vec![], vec![]], &mut RcReport::default())?;
    assert!(check_rc(&bodies, 0, RcFns { inc: None, releases: &releases, sigs: &Default::default(), judges: &[], alloc: None, flat: None, free: None }, &[(1, String::new())], &[vec![], vec![]], &mut RcReport::default()).is_err());
    assert!(check_rc(&bodies, 0, RcFns { inc: None, releases: &releases, sigs: &Default::default(), judges: &[], alloc: None, flat: None, free: None }, &[(1, "r-@3-6".into())], &[vec![], vec![]], &mut RcReport::default()).is_err());
    let bytes = module("(local i32 i32)", "local.get 0 i32.load offset=12 call $alloc drop");
    let bodies = decode(&bytes)?;
    assert!(check_rc(&bodies, 0, RcFns { inc: None, releases: &releases, sigs: &Default::default(), judges: &[], alloc: None, flat: None, free: None }, &[(1, String::new())], &[vec![], vec![]], &mut RcReport::default()).is_err());
    Ok(())
}

#[test]
fn an_if_whose_arms_both_yield_one_local_is_that_local() -> Result<(), String> {
    let joined = "local.get 1 (if (result i32) (then local.get 0) (else local.get 0)) local.set 1 local.get 1 call $alloc drop";
    let r = rc(joined, "d0")?;
    assert_eq!(r.calls, 1);
    assert!(rc(&joined.replace("(else local.get 0)", "(else local.get 1)"), "d0").is_err());
    Ok(())
}

#[test]
fn an_event_on_a_cell_holder_matches_the_release_of_its_occupant() -> Result<(), String> {
    let r = rc("local.get 0 i32.load offset=12 call $alloc drop", &format!("d{}", 0xA000_0000u32))?;
    assert_eq!(r.calls, 1);
    assert!(rc("local.get 1 i32.load offset=12 call $alloc drop", &format!("d{}", 0xA000_0000u32)).is_err());
    Ok(())
}

#[test]
fn a_release_an_arm_consumes_is_matched_inside_its_window() -> Result<(), String> {
    let r = consuming("local.get 0 call $all", "d0", &[1])?;
    assert_eq!(r.signed, 1);
    let bytes = module("(local i32 i32)", "local.get 0 call $alloc drop");
    let bodies = decode(&bytes)?;
    let none = std::collections::HashSet::new();
    assert!(check_rc(&bodies, 0, RcFns { inc: None, releases: &none, sigs: &Default::default(), judges: &[], alloc: None, flat: None, free: None }, &[(1, "d0".into())], &[vec![(1, 0, 2)], vec![]], &mut RcReport::default()).is_err());
    assert!(check_rc(&bodies, 0, RcFns { inc: None, releases: &none, sigs: &Default::default(), judges: &[], alloc: None, flat: None, free: None }, &[(1, "d0".into())], &[vec![], vec![]], &mut RcReport::default()).is_err());
    Ok(())
}

fn consuming(main: &str, events: &str, signed: &[u32]) -> Result<RcReport, String> {
    let bytes = wat::parse_str(format!(
        r#"(module (memory 1)
             (func $rel (param i32))
             (func $all (param i32) local.get 0 call $rel)
             (func $some (param i32) local.get 0 (if (then local.get 0 call $rel)))
             (func $main (local i32) {main})
             (func $push_fixed (param i32) (result i32)
               local.get 0 i32.load (if (then local.get 0 return))
               local.get 0 call $rel i32.const 0)
             (func $push_old (param i32) (result i32)
               local.get 0 i32.load (if (then local.get 0 return))
               local.get 0 i32.load (if (then local.get 0 call $rel)) i32.const 0))"#
    ))
    .expect("wat");
    let bodies = decode(&bytes)?;
    let releases = [0u32].into_iter().collect();
    let sigs: std::collections::HashMap<u32, Vec<bool>> = signed.iter().map(|&g| (g, vec![true])).collect();
    let mut r = RcReport::default();
    check_rc(&bodies, 0, RcFns { inc: None, releases: &releases, sigs: &sigs, judges: &[], alloc: None, flat: None, free: None }, &[(3, events.to_string())], &[vec![(3, 0, usize::MAX)], vec![]], &mut r).map(|()| r)
}

#[test]
fn a_consumed_release_needs_a_callee_whose_signature_consumes_the_parameter() -> Result<(), String> {
    assert_eq!(consuming("local.get 0 call $all", "d0", &[1])?.signed, 1);
    assert!(consuming("local.get 0 call $all", "d0", &[]).unwrap_err().contains("declares that it consumes"));
    Ok(())
}

#[test]
fn an_unsigned_push_routine_consumes_nothing() -> Result<(), String> {
    assert!(consuming("local.get 0 call $push_old drop", "d0", &[]).is_err());
    assert_eq!(consuming("local.get 0 call $push_fixed drop", "d0", &[4])?.signed, 1);
    Ok(())
}

#[test]
fn one_taking_call_accounts_for_one_consumed_release() -> Result<(), String> {
    assert_eq!(consuming("local.get 0 call $all local.get 0 call $all", "d0 d0", &[1])?.signed, 2);
    assert!(consuming("local.get 0 call $all", "d0 d0", &[1]).is_err());
    Ok(())
}

#[test]
fn an_alias_release_does_not_steal_the_aliased_variables_call() -> Result<(), String> {
    let bytes = module("(local i32 i32)", "local.get 0 local.set 1 local.get 1 call $alloc drop local.get 0 call $alloc drop");
    let bodies = decode(&bytes)?;
    let releases: std::collections::HashSet<u32> = [0u32].into_iter().collect();
    let mut r = RcReport::default();
    check_rc(&bodies, 0, RcFns { inc: None, releases: &releases, sigs: &Default::default(), judges: &[], alloc: None, flat: None, free: None }, &[(1, "d0 d1".into())], &[vec![], vec![]], &mut r)?;
    assert_eq!(r.calls, 2);
    assert!(check_rc(&bodies, 0, RcFns { inc: None, releases: &releases, sigs: &Default::default(), judges: &[], alloc: None, flat: None, free: None }, &[(1, "d0 d1 d0".into())], &[vec![], vec![]], &mut RcReport::default()).is_err());
    Ok(())
}

#[test]
fn an_unnamed_event_takes_the_call_outside_the_arm_window_first() -> Result<(), String> {
    let bytes = module("(local i32 i32)", "local.get 0 call $alloc drop local.get 0 call $alloc drop");
    let bodies = decode(&bytes)?;
    let none = std::collections::HashSet::new();
    assert!(check_rc(&bodies, 0, RcFns { inc: Some(0), releases: &none, sigs: &Default::default(), judges: &[], alloc: None, flat: None, free: None }, &[(1, "a-".into())], &[vec![(1, 0, 2)], vec![]], &mut RcReport::default()).is_err());
    check_rc(&bodies, 0, RcFns { inc: Some(0), releases: &none, sigs: &Default::default(), judges: &[], alloc: None, flat: None, free: None }, &[(1, "a- a-@0-2".into())], &[vec![(1, 0, 2)], vec![]], &mut RcReport::default())?;
    Ok(())
}

#[test]
fn a_move_into_an_arm_accounts_for_one_release_inside_its_window() -> Result<(), String> {
    let bytes = module("(local i32 i32)", "local.get 0 call $alloc drop");
    let bodies = decode(&bytes)?;
    let releases: std::collections::HashSet<u32> = [0u32].into_iter().collect();
    let win = [vec![(1, 0, 2)], vec![]];
    let mut r = RcReport::default();
    check_rc(&bodies, 0, RcFns { inc: None, releases: &releases, sigs: &Default::default(), judges: &[], alloc: None, flat: None, free: None }, &[(1, "m0@0-2".into())], &win, &mut r)?;
    assert_eq!(r.calls, 1);
    assert!(check_rc(&bodies, 0, RcFns { inc: None, releases: &releases, sigs: &Default::default(), judges: &[], alloc: None, flat: None, free: None }, &[(1, "m0@5-9".into())], &win, &mut RcReport::default()).is_err());
    let bytes = module("(local i32 i32)", "local.get 0 call $alloc drop local.get 0 call $alloc drop");
    let bodies = decode(&bytes)?;
    assert!(check_rc(&bodies, 0, RcFns { inc: None, releases: &releases, sigs: &Default::default(), judges: &[], alloc: None, flat: None, free: None }, &[(1, "m0@0-5".into())], &[vec![(1, 0, 5)], vec![]], &mut RcReport::default()).is_err());
    Ok(())
}

#[test]
fn a_move_released_once_per_path_is_accounted_on_every_path() -> Result<(), String> {
    let releases: std::collections::HashSet<u32> = [0u32].into_iter().collect();
    let bytes = module(
        "(local i32 i32)",
        "local.get 1 (if (then local.get 0 call $alloc drop) (else local.get 0 call $alloc drop))",
    );
    let bodies = decode(&bytes)?;
    check_rc(&bodies, 0, RcFns { inc: None, releases: &releases, sigs: &Default::default(), judges: &[], alloc: None, flat: None, free: None }, &[(1, "m0@0-20".into())], &[vec![(1, 0, 20)], vec![]], &mut RcReport::default())?;
    let bytes = module("(local i32 i32)", "local.get 1 (if (then local.get 0 call $alloc drop local.get 0 call $alloc drop))");
    let bodies = decode(&bytes)?;
    assert!(check_rc(&bodies, 0, RcFns { inc: None, releases: &releases, sigs: &Default::default(), judges: &[], alloc: None, flat: None, free: None }, &[(1, "m0@0-20".into())], &[vec![(1, 0, 20)], vec![]], &mut RcReport::default()).is_err());
    Ok(())
}

#[test]
fn an_event_outside_every_branch_site_accounts_for_one_release_per_path() -> Result<(), String> {
    let releases: std::collections::HashSet<u32> = [0u32].into_iter().collect();
    let bytes = module(
        "(local i32 i32)",
        "local.get 1 (if (then local.get 0 call $alloc drop) (else local.get 0 call $alloc drop))",
    );
    let bodies = decode(&bytes)?;
    check_rc(&bodies, 0, RcFns { inc: None, releases: &releases, sigs: &Default::default(), judges: &[], alloc: None, flat: None, free: None }, &[(1, "d0".into())], &[vec![], vec![]], &mut RcReport::default())?;
    assert!(check_rc(&bodies, 0, RcFns { inc: None, releases: &releases, sigs: &Default::default(), judges: &[], alloc: None, flat: None, free: None }, &[(1, "( d0 )".into())], &[vec![], vec![]], &mut RcReport::default()).is_err());
    let bytes = module("(local i32 i32)", "local.get 0 call $alloc drop local.get 0 call $alloc drop");
    let bodies = decode(&bytes)?;
    assert!(check_rc(&bodies, 0, RcFns { inc: None, releases: &releases, sigs: &Default::default(), judges: &[], alloc: None, flat: None, free: None }, &[(1, "d0".into())], &[vec![], vec![]], &mut RcReport::default()).is_err());
    Ok(())
}

#[test]
fn a_cell_variables_event_meets_a_call_through_its_cell() -> Result<(), String> {
    let bytes = module("(local i32 i32)", "local.get 0 i32.load offset=12 local.set 1 local.get 1 call $alloc drop");
    let bodies = decode(&bytes)?;
    let none = std::collections::HashSet::new();
    check_rc(&bodies, 0, RcFns { inc: Some(0), releases: &none, sigs: &Default::default(), judges: &[], alloc: None, flat: None, free: None }, &[(1, "a0".into())], &[vec![], vec![]], &mut RcReport::default())?;
    assert!(check_rc(&bodies, 0, RcFns { inc: Some(0), releases: &none, sigs: &Default::default(), judges: &[], alloc: None, flat: None, free: None }, &[(1, "a0 a0".into())], &[vec![], vec![]], &mut RcReport::default()).is_err());
    Ok(())
}

#[test]
fn code_past_an_if_whose_arms_both_leave_is_dead() -> Result<(), String> {
    let releases: std::collections::HashSet<u32> = [0u32].into_iter().collect();
    let bytes = module(
        "(local i32 i32)",
        "local.get 1 (if (then local.get 0 call $alloc drop return) (else local.get 0 call $alloc drop return)) local.get 0 call $alloc drop",
    );
    let bodies = decode(&bytes)?;
    check_rc(&bodies, 0, RcFns { inc: None, releases: &releases, sigs: &Default::default(), judges: &[], alloc: None, flat: None, free: None }, &[(1, "( d0 d0 )".into())], &[vec![], vec![]], &mut RcReport::default())?;
    let bytes = module(
        "(local i32 i32)",
        "local.get 1 (if (then local.get 0 call $alloc drop br 0) (else local.get 0 call $alloc drop return)) local.get 0 call $alloc drop",
    );
    let bodies = decode(&bytes)?;
    assert!(check_rc(&bodies, 0, RcFns { inc: None, releases: &releases, sigs: &Default::default(), judges: &[], alloc: None, flat: None, free: None }, &[(1, "( d0 d0 )".into())], &[vec![], vec![]], &mut RcReport::default()).is_err());
    Ok(())
}

#[test]
fn a_call_result_names_the_argument_its_callee_may_return() -> Result<(), String> {
    let bytes = wat::parse_str(
        r#"(module (memory 1)
             (func $inc (param i32))
             (func $view (param i32) (result i32) local.get 0 i32.load (if (then local.get 0 return)) i32.const 64)
             (func $main (local i32 i32) local.get 0 call $view local.set 1 local.get 1 call $inc))"#,
    )
    .expect("wat");
    let bodies = decode(&bytes)?;
    let none = std::collections::HashSet::new();
    check_rc(&bodies, 0, RcFns { inc: Some(0), releases: &none, sigs: &Default::default(), judges: &[], alloc: None, flat: None, free: None }, &[(2, "a0".into())], &[vec![], vec![]], &mut RcReport::default())?;
    let bytes = wat::parse_str(
        r#"(module (memory 1)
             (func $inc (param i32))
             (func $fresh (param i32) (result i32) i32.const 64)
             (func $main (local i32 i32) local.get 0 call $fresh local.set 1 local.get 1 call $inc))"#,
    )
    .expect("wat");
    let bodies = decode(&bytes)?;
    assert!(check_rc(&bodies, 0, RcFns { inc: Some(0), releases: &none, sigs: &Default::default(), judges: &[], alloc: None, flat: None, free: None }, &[(2, "a0".into())], &[vec![], vec![]], &mut RcReport::default()).is_err());
    Ok(())
}

#[test]
fn a_move_may_be_released_by_an_enclosing_window() -> Result<(), String> {
    let bytes = module("(local i32 i32)", "nop nop nop local.get 0 call $alloc drop");
    let bodies = decode(&bytes)?;
    let releases: std::collections::HashSet<u32> = [0u32].into_iter().collect();
    check_rc(&bodies, 0, RcFns { inc: None, releases: &releases, sigs: &Default::default(), judges: &[], alloc: None, flat: None, free: None }, &[(1, "m0@0-2".into())], &[vec![(1, 0, 2), (1, 0, 6)], vec![]], &mut RcReport::default())?;
    assert!(check_rc(&bodies, 0, RcFns { inc: None, releases: &releases, sigs: &Default::default(), judges: &[], alloc: None, flat: None, free: None }, &[(1, "m0@0-2".into())], &[vec![(1, 0, 2)], vec![]], &mut RcReport::default()).is_err());
    Ok(())
}

#[test]
fn events_in_two_arms_of_one_site_share_the_call_past_the_join() -> Result<(), String> {
    let bytes = module("(local i32 i32 i32)", "local.get 2 (if (result i32) (then local.get 0) (else local.get 0)) call $alloc drop");
    let bodies = decode(&bytes)?;
    let none = std::collections::HashSet::new();
    check_rc(&bodies, 0, RcFns { inc: Some(0), releases: &none, sigs: &Default::default(), judges: &[], alloc: None, flat: None, free: None }, &[(1, "( a0 | a0 )".into())], &[vec![], vec![]], &mut RcReport::default())?;
    assert!(check_rc(&bodies, 0, RcFns { inc: Some(0), releases: &none, sigs: &Default::default(), judges: &[], alloc: None, flat: None, free: None }, &[(1, "a0 a0".into())], &[vec![], vec![]], &mut RcReport::default()).is_err());
    Ok(())
}

#[test]
fn an_unreachable_release_is_never_refused_and_may_carry_an_event() -> Result<(), String> {
    let releases: std::collections::HashSet<u32> = [0u32].into_iter().collect();
    let bytes = module("(local i32 i32)", "unreachable local.get 0 call $alloc drop");
    let bodies = decode(&bytes)?;
    check_rc(&bodies, 0, RcFns { inc: None, releases: &releases, sigs: &Default::default(), judges: &[], alloc: None, flat: None, free: None }, &[(1, "d0".into())], &[vec![], vec![]], &mut RcReport::default())?;
    check_rc(&bodies, 0, RcFns { inc: None, releases: &releases, sigs: &Default::default(), judges: &[], alloc: None, flat: None, free: None }, &[(1, "".into())], &[vec![], vec![]], &mut RcReport::default())?;
    Ok(())
}

#[test]
fn rebinds_in_two_arms_share_the_release_past_the_join() -> Result<(), String> {
    let body = "local.get 1 (if (then) (else)) local.get 0 call $alloc drop i32.const 0 local.set 0 local.get 0 call $alloc drop";
    rc(body, "( o0 | o0 ) d0")?;
    assert!(rc(body, "o0 o0 d0").is_err());
    Ok(())
}

#[test]
fn a_write_in_the_other_arm_does_not_hide_the_def() -> Result<(), String> {
    let body = "local.get 0 local.set 1 local.get 0 (if (then i32.const 0 local.set 1) (else local.get 1 call $alloc drop))";
    rc(body, "d0")?;
    let joined = "local.get 0 local.set 1 local.get 0 (if (then i32.const 0 local.set 1)) local.get 1 call $alloc drop";
    assert!(rc(joined, "d0").is_err());
    Ok(())
}

#[test]
fn an_anchored_if_pairs_each_arm_event_with_its_arm_value() -> Result<(), String> {
    let bytes = module("(local i32 i32 i32)", "local.get 2 (if (result i32) (then local.get 0) (else local.get 1)) call $alloc drop");
    let bodies = decode(&bytes)?;
    let releases: std::collections::HashSet<u32> = [0u32].into_iter().collect();
    let run = |ev: &str| check_rc(&bodies, 0, RcFns { inc: None, releases: &releases, sigs: &Default::default(), judges: &[], alloc: None, flat: None, free: None }, &[(1, ev.into())], &[vec![], vec![]], &mut RcReport::default());
    run("(@1-3 d0 |@1-3 d1 )")?;
    assert!(run("(@1-3 d1 |@1-3 d0 )").is_err(), "arms swapped");
    assert!(run("( d0 | d1 )").is_err(), "no anchor");
    assert!(run("(@1-3 d0 |@1-4 d1 )").is_err(), "arm boundary anchored elsewhere");
    assert!(run("(@1-3 ( d0 | ) |@1-3 d1 )").is_err(), "an event on some of the arm's paths only");
    Ok(())
}

#[test]
fn an_arm_pair_takes_the_join_call_from_a_temporary_that_fits_elsewhere() -> Result<(), String> {
    let body = "local.get 2 (if (result i32) (then local.get 0) (else local.get 1)) local.set 3 local.get 3 call $alloc drop local.get 4 call $alloc drop";
    let bytes = module("(local i32 i32 i32 i32 i32)", body);
    let bodies = decode(&bytes)?;
    let releases: std::collections::HashSet<u32> = [0u32].into_iter().collect();
    let run = |ev: &str| check_rc(&bodies, 0, RcFns { inc: None, releases: &releases, sigs: &Default::default(), judges: &[], alloc: None, flat: None, free: None }, &[(1, ev.into())], &[vec![], vec![]], &mut RcReport::default());
    run("(@1-3 d0 |@1-3 d1 ) d-")?;
    run("d- (@1-3 d0 |@1-3 d1 )")?;
    assert!(run("(@1-3 d0 |@1-3 d1 )").is_err(), "the temporary's call has no event");
    assert!(run("(@1-3 d1 |@1-3 d0 ) d-").is_err(), "arms swapped");
    assert!(run("( d0 | d1 ) d-").is_err(), "no anchor");
    Ok(())
}

#[test]
fn a_select_site_over_an_anchored_if_pairs_too() -> Result<(), String> {
    let bytes = module("(local i32 i32 i32)", "local.get 2 (if (result i32) (then local.get 0) (else local.get 1)) call $alloc drop");
    let bodies = decode(&bytes)?;
    let releases: std::collections::HashSet<u32> = [0u32].into_iter().collect();
    let run = |ev: &str| check_rc(&bodies, 0, RcFns { inc: None, releases: &releases, sigs: &Default::default(), judges: &[], alloc: None, flat: None, free: None }, &[(1, ev.into())], &[vec![], vec![]], &mut RcReport::default());
    run("(@1-3 |@1-3 ) (@1-3 d0 |@1-3 d1 )")?;
    assert!(run("(@1-3 |@1-3 ) (@1-3 d1 |@1-3 d0 )").is_err());
    Ok(())
}

#[test]
fn a_nested_select_pairs_one_event_per_leaf_path() -> Result<(), String> {
    let body = "local.get 2 (if (result i32) (then local.get 3 (if (result i32) (then local.get 0) (else local.get 1))) (else local.get 4)) call $alloc drop";
    let bytes = module("(local i32 i32 i32 i32 i32)", body);
    let bodies = decode(&bytes)?;
    let releases: std::collections::HashSet<u32> = [0u32].into_iter().collect();
    let run = |ev: &str| check_rc(&bodies, 0, RcFns { inc: None, releases: &releases, sigs: &Default::default(), judges: &[], alloc: None, flat: None, free: None }, &[(1, ev.into())], &[vec![], vec![]], &mut RcReport::default());
    run("(@1-8 (@3-5 d0 |@3-5 d1 ) |@1-8 d4 )")?;
    assert!(run("(@1-8 (@3-5 d1 |@3-5 d0 ) |@1-8 d4 )").is_err(), "inner leaves swapped");
    assert!(run("(@1-8 d4 |@1-8 (@3-5 d0 |@3-5 d1 ) )").is_err(), "inner site under the other outer arm");
    assert!(run("(@3-5 d0 |@3-5 d1 ) (@1-8 |@1-8 d4 )").is_err(), "inner site outside the outer arm");
    assert!(run("(@1-8 (@3-5 d0 |@3-5 ) |@1-8 d4 )").is_err(), "a leaf without its event");
    assert!(run("(@1-8 ( d0 | d1 ) |@1-8 d4 )").is_err(), "inner site unanchored");
    assert!(run("(@1-8 (@3-5 d0 |@3-5 d1 ) |@1-8 d1 )").is_err(), "outer leaf names another value");
    assert!(run("(@1-8 (@3-5 d0 d0 |@3-5 d1 ) |@1-8 d4 )").is_err(), "two events on one leaf path");
    let body = "local.get 2 (if (result i32) (then local.get 3 (if (result i32) (then local.get 0) (else local.get 1))) (else local.get 3 (if (result i32) (then local.get 4) (else local.get 0)))) call $alloc drop";
    let bytes = module("(local i32 i32 i32 i32 i32)", body);
    let bodies = decode(&bytes)?;
    let run = |ev: &str| check_rc(&bodies, 0, RcFns { inc: None, releases: &releases, sigs: &Default::default(), judges: &[], alloc: None, flat: None, free: None }, &[(1, ev.into())], &[vec![], vec![]], &mut RcReport::default());
    run("(@1-8 (@3-5 d0 |@3-5 d1 ) |@1-8 (@10-12 d4 |@10-12 d0 ) )")?;
    assert!(run("(@1-8 (@10-12 d4 |@10-12 d0 ) |@1-8 (@3-5 d0 |@3-5 d1 ) )").is_err(), "inner sites crossed");
    assert!(run("(@1-8 (@3-5 d0 |@3-5 d1 ) |@1-8 (@10-12 d0 |@10-12 d4 ) )").is_err(), "second inner leaves swapped");
    Ok(())
}

#[test]
fn a_select_takes_back_leaves_a_later_site_can_replace() -> Result<(), String> {
    let body = "local.get 2 (if (result i32) (then local.get 0) (else local.get 1)) call $alloc drop local.get 2 (if (then local.get 1 call $alloc drop) (else local.get 0 call $alloc drop))";
    let bytes = module("(local i32 i32 i32)", body);
    let bodies = decode(&bytes)?;
    let releases: std::collections::HashSet<u32> = [0u32].into_iter().collect();
    let run = |ev: &str| check_rc(&bodies, 0, RcFns { inc: None, releases: &releases, sigs: &Default::default(), judges: &[], alloc: None, flat: None, free: None }, &[(1, ev.into())], &[vec![], vec![]], &mut RcReport::default());
    run("(@1-3 |@1-3 ) (@1-3 d0 |@1-3 d1 ) ( ^@9-9 d1 | ^@13-13 d0 )")?;
    assert!(run("(@1-3 |@1-3 ) (@1-3 d0 |@1-3 d1 ) ( ^@9-9 d0 | ^@13-13 d1 )").is_err(), "later arms swapped");
    assert!(run("(@1-3 |@1-3 ) (@1-3 d1 |@1-3 d0 ) ( ^@9-9 d1 | ^@13-13 d0 )").is_err(), "select leaves swapped");
    Ok(())
}

#[test]
fn exclusive_rebinds_share_a_call_a_displaced_one_can_still_join() -> Result<(), String> {
    let body = "local.get 0 local.get 0 call $alloc drop call $alloc drop";
    rc(body, "( o0 | o0 ) d0")?;
    rc(body, "( o0 | o0 | o0 ) d0")?;
    rc(body, "( ( o0 | o0 ) | ( o0 | o0 ) ) d0")?;
    assert!(rc(body, "( o0 | o0 | o0 ) d0 d0").is_err(), "one release too many");
    assert!(rc(body, "d0 d0 ( d0 | d0 )").is_err(), "events on one path never share");
    Ok(())
}

#[test]
fn an_anchored_arm_takes_only_calls_in_its_shipped_arm() -> Result<(), String> {
    let releases: std::collections::HashSet<u32> = [0u32].into_iter().collect();
    let check = |body: &str, ev: &str| {
        let bytes = module("(local i32 i32 i32)", body);
        let bodies = decode(&bytes)?;
        check_rc(&bodies, 0, RcFns { inc: None, releases: &releases, sigs: &Default::default(), judges: &[], alloc: None, flat: None, free: None }, &[(1, ev.into())], &[vec![], vec![]], &mut RcReport::default())
    };
    let both = "local.get 2 (if (then local.get 0 call $alloc drop) (else local.get 1 call $alloc drop))";
    check(both, "( ^@1-1 d0 | ^@5-5 d1 )")?;
    check(both, "( d0 d1 )")?;
    assert!(check(both, "( ^@1-1 d0 d1 )").is_err(), "separator dropped");
    assert!(check(both, "( ^@1-1 | ^@5-5 d0 d1 )").is_err(), "separator moved by one event");
    assert!(check(both, "( ^@5-5 d0 | ^@1-1 d1 )").is_err(), "arms swapped");
    assert!(check(both, "( ^@2-2 d0 | ^@5-5 d1 )").unwrap_err().contains("opens no arm"), "an anchor on no arm");
    assert!(check(both, "( ^@? d0 | ^@5-5 d1 )").unwrap_err().contains("name no instruction"), "an arm anchor lost");
    let one = "local.get 2 (if (then local.get 0 call $alloc drop)) local.get 1 call $alloc drop";
    check(one, "( ^@1-1 d0 | ^@5-5 ) d1")?;
    assert!(check(one, "( ^@1-1 | ^@5-5 d0 ) d1").is_err(), "an event in the empty arm");
    check("local.get 2 (if (then nop) (else nop)) local.get 0 call $alloc drop", "( ^@1-1 d0 | ^@3-3 )")?;
    assert!(check("local.get 0 call $alloc drop local.get 2 (if (then nop) (else nop))", "( ^@4-4 d0 | ^@6-6 )").is_err(), "a call before the if");
    Ok(())
}

#[test]
fn a_windowed_temporary_event_takes_a_call_in_its_window() -> Result<(), String> {
    rc("local.get 0 call $alloc drop", "d-@0-1")?;
    assert!(rc("local.get 0 call $alloc drop", "d-@2-3").is_err());
    Ok(())
}

#[test]
fn a_read_of_the_local_after_its_matched_release_is_refused() {
    assert!(rc("local.get 0 call $alloc drop local.get 0 drop", "d0").unwrap_err().contains("local 0 read at @"));
    assert!(rc("local.get 0 call $alloc drop i32.const 1 if local.get 0 drop end", "d0").unwrap_err().contains("after its release"));
    assert!(rc("loop local.get 0 call $alloc drop i32.const 1 br_if 0 end", "d0").unwrap_err().contains("after its release"));
    assert!(rc("i32.const 8 local.tee 1 call $alloc drop local.get 1 drop", "d-").unwrap_err().contains("local 1 read at"));
}

#[test]
fn a_release_followed_by_a_rewrite_or_no_path_to_a_read_is_the_last_read() -> Result<(), String> {
    let r = rc("local.get 0 call $alloc drop i32.const 0 local.set 0 local.get 0 drop", "d0")?;
    assert_eq!(r.last_reads, 1);
    rc("block local.get 0 call $alloc drop br 0 local.get 0 drop end", "d0")?;
    rc("i32.const 1 if local.get 0 call $alloc drop else local.get 0 drop end", "d0")?;
    rc("loop i32.const 0 local.set 0 local.get 0 call $alloc drop i32.const 1 br_if 0 end", "d0")?;
    Ok(())
}

#[test]
fn an_if_on_a_local_the_path_set_takes_only_the_arm_its_value_selects() -> Result<(), String> {
    rc("local.get 0 call $alloc drop i32.const 1 local.set 1 local.get 1 if else local.get 0 drop end", "d0")?;
    rc("local.get 0 call $alloc drop i32.const 0 local.set 1 local.get 1 i32.eqz if else local.get 0 drop end", "d0")?;
    assert!(rc("local.get 0 call $alloc drop i32.const 0 local.set 1 local.get 1 if else local.get 0 drop end", "d0").is_err());
    assert!(rc("local.get 0 call $alloc drop local.get 1 if else local.get 0 drop end", "d0").is_err());
    Ok(())
}

fn replaced_through_a_global(between: &str) -> Result<RcReport, String> {
    let bytes = wat::parse_str(format!(
        r#"(module (memory 1)
             (global $g (mut i32) (i32.const 64))
             (func $alloc (param i32) (result i32) i32.const 64)
             (func $main (local i32 i32)
               global.get $g i32.load offset=12 call $alloc drop
               {between}
               global.get $g local.get 1 i32.store offset=12)
             (func $swap i32.const 128 global.set $g)
             (func $quiet nop))"#
    ))
    .expect("wat");
    let bodies = decode(&bytes)?;
    let releases = [0u32].into_iter().collect();
    let mut r = RcReport::default();
    check_rc(&bodies, 0, RcFns { inc: None, releases: &releases, sigs: &Default::default(), judges: &[], alloc: None, flat: None, free: None }, &[(1, "r-@0-2".into())], &[vec![], vec![]], &mut r).map(|()| r)
}

#[test]
fn a_replaced_occupant_of_a_global_container_is_matched() -> Result<(), String> {
    replaced_through_a_global("")?;
    replaced_through_a_global("call $quiet")?;
    Ok(())
}

#[test]
fn a_replaced_occupant_across_a_call_that_rebinds_the_global_is_refused() {
    let r = replaced_through_a_global("call $swap");
    assert!(r.is_err(), "accepted a slot replacement across a call that may rebind the container's global");
}
