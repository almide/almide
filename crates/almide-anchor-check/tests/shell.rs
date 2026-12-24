use almide_anchor_check::{check_rc, decode, RcFns, RcReport};
use wasmparser::Operator as Op;

const RECORD: &str = "local.get 0 i32.load offset=12 call $flat local.get 0 i32.load offset=16 call $flat";
const CASES: &str = "local.get 0 i32.load offset=12 i32.const 1 i32.eq if local.get 0 i32.load offset=16 call $flat end
    local.get 0 i32.load offset=12 i32.const 2 i32.eq if local.get 0 i32.load offset=16 call $flat local.get 0 i32.load offset=20 call $flat end";

struct Site<'a> {
    routine: &'a str,
    test: &'a str,
    loads: &'a str,
    probe: &'a str,
    freed: &'a str,
    shared: &'a str,
    after: &'a str,
}

const SOUND: Site<'static> = Site {
    routine: RECORD,
    test: "i32.const 1",
    loads: "local.get 0 local.set 1 local.get 1 i32.load offset=12 local.set 2 local.get 1 i32.load offset=16 local.set 3",
    probe: "local.get 0 global.get 0 i32.ge_u local.get 0 i32.load i32.const 1 i32.eq i32.and",
    freed: "local.get 0 call $free",
    shared: "local.get 2 call $inc local.get 3 call $inc local.get 0 call $rel",
    after: "i32.const 0 local.set 0",
};

const CASE: Site<'static> = Site {
    routine: CASES,
    test: "local.get 0 i32.load offset=12 i32.const 2 i32.eq",
    loads: "local.get 0 i32.load offset=16 local.set 2 local.get 0 i32.load offset=20 local.set 3",
    ..SOUND
};

fn wasm(s: &Site<'_>) -> Vec<u8> {
    let Site { routine, test, loads, probe, freed, shared, after } = s;
    let main = format!(
        "(func $main (local i32 i32 i32 i32 i32)
             call $make local.set 0
             {test} if
               {loads}
               {probe} if {freed} else {shared} end {after}
               local.get 2 call $flat local.get 3 call $flat
             end
             local.get 0 call $rel)"
    );
    module(routine, &main)
}

fn module(routine: &str, main: &str) -> Vec<u8> {
    wat::parse_str(format!(
        "(module (memory 1) (global (mut i32) (i32.const 0))
           (func $flat (param i32) local.get 0 global.get 0 i32.lt_u (if (then return)))
           (func $inc (param i32))
           (func $rel (param i32) (local i32)
             local.get 0 global.get 0 i32.lt_u if return end
             local.get 0 i32.load i32.const 1 i32.sub local.set 1
             local.get 1 i32.const -1 i32.eq if unreachable end
             local.get 0 local.get 1 i32.store
             local.get 1 i32.eqz if {routine} local.get 0 call $free end)
           (func $make (result i32) i32.const 64)
           (func $free (param i32))
           {main})"
    ))
    .expect("wat")
}

fn judge(s: &Site<'_>, free: Option<u32>, events: impl Fn(&str, &str, &str, &str) -> String) -> Result<RcReport, String> {
    judge_wasm(&wasm(s), free, events)
}

fn judge_wasm(bytes: &[u8], free: Option<u32>, events: impl Fn(&str, &str, &str, &str) -> String) -> Result<RcReport, String> {
    let bodies = decode(bytes)?;
    let ops = &bodies[5].ops;
    let probe = ops.iter().position(|o| matches!(o, Op::GlobalGet { .. })).expect("probe") - 1;
    let test = (probe..ops.len()).find(|&k| matches!(ops[k], Op::If { .. })).expect("if");
    let other = (test..ops.len()).find(|&k| matches!(ops[k], Op::Else)).expect("else");
    let releases = [0u32, 2].into_iter().collect();
    let fns = RcFns { inc: Some(1), releases: &releases, sigs: &Default::default(), judges: &[], alloc: None, flat: Some(0), free };
    let line = events(
        &format!("@{probe}-{}", test - 1),
        &format!("@{}-{}", test + 1, other - 1),
        &format!("^@{test}-{test}"),
        &format!("^@{other}-{other}"),
    );
    let mut r = RcReport::default();
    check_rc(&bodies, 0, fns, &[(5, line)], &[vec![], vec![]], &mut r).map(|()| r)
}

fn recorded(probe: &str, take: &str, then: &str, other: &str) -> String {
    format!("u0{probe} ( {then} k2{take} k3{take} d0 | {other} a2 a3 d0 ) d2 d3 d0")
}

fn refused(s: Site<'_>, why: &str) {
    let e = judge(&s, Some(4), recorded).expect_err(why);
    assert!(e.contains(why), "expected `{why}`, got `{e}`");
}

#[test]
fn a_shell_whose_every_slot_is_taken_is_held() -> Result<(), String> {
    assert_eq!(judge(&SOUND, Some(4), recorded)?.takes, 2);
    assert_eq!(judge(&CASE, Some(4), recorded)?.takes, 2);
    Ok(())
}

#[test]
fn a_slot_left_in_the_freed_block_is_refused() {
    let routine = "local.get 0 i32.load offset=12 call $flat local.get 0 i32.load offset=16 call $flat local.get 0 i32.load offset=20 call $flat";
    refused(Site { routine, ..SOUND }, "its release hands on {12, 16, 20}");
}

#[test]
fn a_slot_the_release_does_not_hold_is_refused() {
    refused(Site { routine: "local.get 0 i32.load offset=12 call $flat", ..SOUND }, "its release hands on {12}");
    let loads = "local.get 0 i32.load offset=12 local.set 2 local.get 0 i32.load offset=12 local.set 3";
    refused(Site { loads, ..SOUND }, "takes its slot at 12 twice");
}

#[test]
fn a_case_taken_under_another_case_s_test_or_none_is_refused() {
    refused(Site { test: "local.get 0 i32.load offset=12 i32.const 1 i32.eq", ..CASE }, "its release hands on {16}");
    refused(Site { test: "i32.const 1", ..CASE }, "is taken under no test of its case");
    refused(Site { test: "local.get 4 i32.load offset=12 i32.const 2 i32.eq", ..CASE }, "is taken under no test of its case");
}

#[test]
fn a_release_routine_that_is_not_read_off_its_body_is_refused() {
    refused(Site { routine: "nop local.get 0 i32.load offset=12 call $flat local.get 0 i32.load offset=16 call $flat", ..SOUND }, "whose slots are not read off its body");
    refused(Site { routine: "local.get 0 i32.load offset=12 call $inc local.get 0 i32.load offset=16 call $flat", ..SOUND }, "whose slots are not read off its body");
}

#[test]
fn a_probe_that_is_not_the_uniqueness_test_is_refused() {
    refused(Site { probe: "local.get 0 global.get 0 i32.ge_u local.get 0 i32.load i32.const 2 i32.eq i32.and", ..SOUND }, "is not the uniqueness probe");
    refused(Site { probe: "local.get 0 global.get 0 i32.ge_u local.get 4 i32.load i32.const 1 i32.eq i32.and", ..SOUND }, "is not the uniqueness probe");
}

#[test]
fn another_block_or_another_routine_on_the_unique_arm_is_refused() {
    refused(Site { freed: "local.get 4 call $free", ..SOUND }, "");
    refused(Site { freed: "local.get 0 call $rel", ..SOUND }, "does not hand the probed block to the free routine");
    assert!(judge(&SOUND, None, recorded).is_err());
}

#[test]
fn a_shared_arm_that_does_not_retain_every_slot_or_release_the_block_is_refused() {
    refused(Site { shared: "local.get 2 call $inc local.get 0 call $rel", ..SOUND }, "");
    refused(Site { shared: "local.get 2 call $inc local.get 2 call $inc local.get 0 call $rel", ..SOUND }, "");
    refused(Site { shared: "local.get 2 call $inc local.get 3 call $inc", ..SOUND }, "");
    refused(Site { shared: "local.get 2 call $inc local.get 3 call $inc local.get 0 call $flat", ..SOUND }, "whose slots are not read off its body");
}

#[test]
fn a_block_read_after_it_is_freed_is_refused() {
    refused(Site { after: "i32.const 0 local.set 0 local.get 1 i32.load offset=12 drop", ..SOUND }, "through local 1 after it is freed");
    refused(Site { after: "nop", ..SOUND }, "empty its local");
}

#[test]
fn a_slot_loaded_from_another_block_or_before_a_write_is_refused() {
    let loads = "local.get 0 i32.load offset=12 local.set 2 local.get 4 i32.load offset=16 local.set 3";
    refused(Site { loads, ..SOUND }, "loaded from another block");
    let loads = "local.get 0 i32.load offset=12 local.set 2 local.get 0 i32.const 0 i32.store offset=12 local.get 0 i32.load offset=16 local.set 3";
    refused(Site { loads, ..SOUND }, "does more than read slots");
}

#[test]
fn a_take_recorded_in_the_shared_arm_or_without_its_probe_is_refused() {
    let swapped = judge(&SOUND, Some(4), |p, k, t, e| format!("u0{p} ( {t} a2 a3 d0 | {e} k2{k} k3{k} d0 ) d2 d3 d0"));
    assert!(swapped.is_err());
    let no_probe = judge(&SOUND, Some(4), |_, k, t, e| format!("( {t} k2{k} k3{k} d0 | {e} a2 a3 d0 ) d2 d3 d0")).expect_err("no probe");
    assert!(no_probe.contains("follows no probe"), "{no_probe}");
    let one = judge(&SOUND, Some(4), |p, k, t, e| format!("u0{p} ( {t} k2{k} d0 | {e} a2 a3 d0 ) d2 d3 d0")).expect_err("one take");
    assert!(one.contains("the shell of local 0"), "{one}");
}

fn in_the_second_arm(before: &str, first: &str, (open, close): (&str, &str)) -> Result<RcReport, String> {
    let Site { routine, probe, freed, shared, after, .. } = SOUND;
    let loads = "local.get 1 i32.load offset=12 local.set 2 local.get 1 i32.load offset=16 local.set 3";
    let main = format!(
        "(func $main (param i32) (local i32 i32 i32 i32)
           local.get 0 local.set 1 {before}
           {open} local.get 4 if {first} else
             {loads}
             {probe} if {freed} else {shared} end {after}
             local.get 2 call $flat local.get 3 call $flat
           end {close}
           local.get 0 call $rel)"
    );
    judge_wasm(&module(routine, &main), Some(4), recorded)
}

#[test]
fn a_parameter_emptied_in_the_other_arm_still_names_its_block() -> Result<(), String> {
    let empty = "i32.const 0 local.set 0";
    assert_eq!(in_the_second_arm("", "nop", ("", ""))?.takes, 2);
    assert_eq!(in_the_second_arm("", empty, ("", ""))?.takes, 2);
    let earlier = in_the_second_arm(empty, "nop", ("", "")).expect_err("emptied before the arms");
    assert!(earlier.contains("loaded from another block"), "{earlier}");
    let looped = in_the_second_arm("", empty, ("loop", "local.get 4 br_if 0 end")).expect_err("emptied on the round before");
    assert!(looped.contains("loaded from another block"), "{looped}");
    Ok(())
}
