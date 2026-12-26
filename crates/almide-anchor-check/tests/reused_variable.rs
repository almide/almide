use almide_anchor_check::{check_bounds, decode, Report};

mod common;

const TAKE: &str = "local.get 3 local.set 0";
const FRESH: &str = "i32.const 16 call $alloc local.set 3";
const STORE: &str = "local.get 3 i32.const 1 i32.store offset=4";

fn judged(before: &str, between: &str, after: &str) -> Result<Report, String> {
    let check = "local.get 1 local.get 0 i32.load offset=4 i32.const 8 i32.div_u i64.extend_i32_u i64.ge_u";
    let access = "local.get 0 local.get 1 i32.wrap_i64 i32.const 8 i32.mul i32.add i64.load offset=12";
    let body = format!("{before} {check} (if (then i32.const 0 drop unreachable)) {between} {access} drop {after}");
    let bytes = common::module("(local i32 i64 i64 i32 i64)", &body);
    let bodies = decode(&bytes)?;
    let at = |p: fn(&wasmparser::Operator<'_>) -> bool| bodies[1].ops.iter().position(p).expect("the body has it");
    let guard = at(|o| matches!(o, wasmparser::Operator::If { .. }));
    let read = at(|o| matches!(o, wasmparser::Operator::I64Load { .. }));
    let mut r = Report::default();
    check_bounds(&bodies, "c0 a0", &format!("1:{} 1:{read}", guard + 1), &[], &mut r).map(|()| r)
}

fn refused(r: Result<Report, String>) {
    let why = r.err().expect("accepted");
    assert!(why.contains("between the check and the access"), "{why}");
}

#[test]
fn a_block_made_later_in_the_lists_old_variable_is_another_block() -> Result<(), String> {
    let r = judged(TAKE, &format!("{FRESH} {STORE}"), "")?;
    assert_eq!((r.bounds_checks, r.bounds_accesses), (1, 1));
    Ok(())
}

#[test]
fn the_variable_the_list_was_read_from_still_holds_it() {
    refused(judged(TAKE, STORE, ""));
}

#[test]
fn a_block_made_before_the_list_was_read_is_the_list() {
    refused(judged(&format!("{FRESH} {TAKE}"), STORE, ""));
}

#[test]
fn a_block_that_comes_round_to_the_read_is_refused() {
    refused(judged(&format!("loop {TAKE}"), &format!("{FRESH} {STORE}"), "br 0 end"));
}

#[test]
fn an_alias_put_into_the_old_variable_is_refused() {
    refused(judged(TAKE, &format!("local.get 0 local.set 3 {STORE}"), ""));
}

#[test]
fn a_size_computed_into_the_old_variable_is_no_block() -> Result<(), String> {
    let sized = "local.get 1 i32.wrap_i64 i32.const 8 i32.mul local.set 3 local.get 3 call $alloc i32.const 1 i32.store offset=4";
    judged(TAKE, sized, "").map(|_| ())
}

#[test]
fn a_size_computed_from_the_list_is_refused() {
    refused(judged(TAKE, "local.get 0 i32.const 0 i32.add local.set 3 local.get 3 call $alloc i32.const 1 i32.store offset=4", ""));
}

#[test]
fn a_block_loaded_into_the_old_variable_may_be_the_list() {
    refused(judged(TAKE, &format!("i32.const 0 i32.load local.set 3 {STORE}"), ""));
}
