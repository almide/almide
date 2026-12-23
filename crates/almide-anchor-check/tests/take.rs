use almide_anchor_check::{check_rc, decode, RcFns, RcReport};
use wasmparser::Operator as Op;

const PROBE: &str = "local.get 0 global.get 0 i32.ge_u local.get 0 i32.load i32.const 1 i32.eq i32.and local.set 1";
const ELEMENT: &str = "local.get 0 local.get 2 i32.const 4 i32.mul i32.add i32.load offset=12 local.set 3";
const EMPTY: &str = "local.get 0 local.get 2 i32.const 4 i32.mul i32.add i32.const 0 i32.store offset=12";
const RETAIN: &str = "local.get 3 call $inc";
const USE: &str = "local.get 3 call $rel";
const RELEASE: &str = "local.get 0 call $rel";

struct Site<'a> {
    probe: &'a str,
    before: &'a str,
    element: &'a str,
    take: &'a str,
    retain: &'a str,
    body: &'a str,
    after: &'a str,
}

const SOUND: Site<'static> = Site { probe: PROBE, before: "", element: ELEMENT, take: EMPTY, retain: RETAIN, body: USE, after: RELEASE };

fn wasm(s: &Site<'_>) -> Vec<u8> {
    let Site { probe, before, element, take, retain, body, after } = s;
    wat::parse_str(format!(
        "(module (memory 1) (global (mut i32) (i32.const 0))
           (func $flat (param i32) local.get 0 global.get 0 i32.lt_u (if (then return)))
           (func $inc (param i32))
           (func $rel (param i32))
           (func $make (result i32) i32.const 64)
           (func $main (local i32 i32 i32 i32 i32)
             call $make local.set 0
             {probe} {before}
             block loop
               local.get 2 local.get 4 i32.ge_u br_if 1
               {element}
               local.get 1 if {take} else {retain} end
               {body}
               local.get 2 i32.const 1 i32.add local.set 2 br 0
             end end
             {after}))"
    ))
    .expect("wat")
}

fn judge(s: &Site<'_>, events: impl Fn(&str, &str, &str, &str) -> String) -> Result<RcReport, String> {
    let bytes = wasm(s);
    let bodies = decode(&bytes)?;
    let ops = &bodies[4].ops;
    let at = |f: &dyn Fn(&Op<'_>) -> bool| ops.iter().position(f).expect("instruction");
    let probe = at(&|o| matches!(o, Op::GlobalGet { .. })) - 1;
    let (test, other) = (at(&|o| matches!(o, Op::If { .. })), at(&|o| matches!(o, Op::Else)));
    let releases = [2u32].into_iter().collect();
    let fns = RcFns { inc: Some(1), releases: &releases, sigs: &Default::default(), judges: &[], alloc: None, flat: Some(0), free: None };
    let line = events(
        &format!("@{probe}-{}", probe + 8),
        &format!("@{}-{}", test + 1, other - 1),
        &format!("^@{test}-{test}"),
        &format!("^@{other}-{other}"),
    );
    let mut r = RcReport::default();
    check_rc(&bodies, 0, fns, &[(4, line)], &[vec![], vec![]], &mut r).map(|()| r)
}

fn recorded(probe: &str, take: &str, then: &str, other: &str) -> String {
    format!("d0 u0{probe} ( {then} k3{take} | {other} a3 ) d3")
}

fn refused(s: Site<'_>, why: &str) {
    let e = judge(&s, recorded).expect_err(why);
    assert!(e.contains(why), "expected `{why}`, got `{e}`");
}

#[test]
fn a_take_under_its_probe_is_held() -> Result<(), String> {
    assert_eq!(judge(&SOUND, recorded)?.takes, 1);
    Ok(())
}

#[test]
fn a_probe_that_is_not_the_uniqueness_test_is_refused() {
    refused(Site { probe: "local.get 0 global.get 0 i32.ge_u local.get 0 i32.load i32.const 2 i32.eq i32.and local.set 1", ..SOUND }, "is not the uniqueness probe");
    refused(Site { probe: "local.get 0 global.get 0 i32.ge_u local.get 4 i32.load i32.const 1 i32.eq i32.and local.set 1", ..SOUND }, "is not the uniqueness probe");
    refused(Site { probe: "local.get 0 global.get 0 i32.ge_u local.get 0 i32.load i32.const 1 i32.eq i32.or local.set 1", ..SOUND }, "is not the uniqueness probe");
}

#[test]
fn a_flag_written_after_its_probe_is_refused() {
    refused(Site { before: "i32.const 1 local.set 1", ..SOUND }, "tests a flag its probe did not set");
    refused(Site { body: "local.get 3 call $rel i32.const 1 local.set 1", ..SOUND }, "tests a flag its probe did not set");
}

#[test]
fn a_slot_left_full_or_another_slot_emptied_is_refused() {
    refused(Site { take: "local.get 0 local.get 2 i32.const 4 i32.mul i32.add local.get 3 i32.store offset=12", ..SOUND }, "stores something else than an empty slot");
    refused(Site { take: "local.get 0 local.get 2 i32.const 4 i32.mul i32.add i32.const 0 i32.store offset=16", ..SOUND }, "empties another slot");
    refused(Site { take: "local.get 0 local.get 4 i32.const 4 i32.mul i32.add i32.const 0 i32.store offset=12", ..SOUND }, "empties another slot");
    refused(Site { take: "nop", ..SOUND }, "ends in no store");
}

#[test]
fn a_take_from_a_block_that_was_not_probed_is_refused() {
    let element = "local.get 4 local.get 2 i32.const 4 i32.mul i32.add i32.load offset=12 local.set 3";
    let take = "local.get 4 local.get 2 i32.const 4 i32.mul i32.add i32.const 0 i32.store offset=12";
    refused(Site { element, take, ..SOUND }, "takes from another block than the probed one");
}

#[test]
fn a_shared_arm_that_does_not_retain_the_element_is_refused() {
    refused(Site { retain: "local.get 4 call $inc", ..SOUND }, "");
    refused(Site { retain: "nop local.get 3 call $inc", ..SOUND }, "does not retain the element on the shared arm");
}

#[test]
fn a_read_of_the_probed_block_beside_its_take_is_refused() {
    refused(Site { body: "local.get 0 i32.load offset=4 drop local.get 3 call $rel", ..SOUND }, "is read at");
    refused(Site { body: "local.get 0 local.set 4 local.get 3 call $rel", ..SOUND }, "is read at");
    refused(Site { after: "local.get 0 i32.load offset=12 drop local.get 0 call $rel", ..SOUND }, "is read at");
}

#[test]
fn a_probed_block_released_on_one_path_or_never_is_refused() {
    refused(Site { after: "local.get 2 if local.get 0 call $rel end", ..SOUND }, "is released on one path only");
    refused(Site { body: "local.get 3 call $rel local.get 2 if return end", ..SOUND }, "may not reach its release");
}

#[test]
fn a_probe_with_no_take_and_a_take_with_no_probe_are_refused() {
    let no_take = judge(&SOUND, |p, _, t, e| format!("d0 u0{p} ( {t} | {e} a3 ) d3")).expect_err("no take");
    assert!(no_take.contains("guards no take"), "{no_take}");
    let no_probe = judge(&SOUND, |_, k, t, e| format!("d0 ( {t} k3{k} | {e} a3 ) d3")).expect_err("no probe");
    assert!(no_probe.contains("follows no probe"), "{no_probe}");
    let wrong_arm = judge(&SOUND, |p, k, t, e| format!("d0 u0{p} ( {t} a3 | {e} k3{k} ) d3")).expect_err("wrong arm");
    assert!(!wrong_arm.is_empty());
}
