use almide_anchor_check::{check_bounds, decode, Report};

mod common;

fn judged(write: &str, n: usize) -> Result<Report, String> {
    let body = format!(
        "local.get 1
         local.get 0 i32.load offset=4 i32.const 8 i32.div_u i64.extend_i32_u
         i64.ge_u
         (if (then i32.const 0 drop unreachable))
         {write}
         local.get 0 local.get 1 i32.wrap_i64 i32.const 8 i32.mul i32.add i64.load offset=12 drop"
    );
    let bytes = common::module("(local i32 i64 i64 i32 i64)", &body);
    let bodies = decode(&bytes)?;
    let mut r = Report::default();
    check_bounds(&bodies, "c0 a0", &format!("1:8 1:{}", 18 + n), &[], &mut r).map(|()| r)
}

fn refused(r: Result<Report, String>) {
    if let Ok(r) = r {
        panic!("accepted: {} check(s), {} access(es)", r.bounds_checks, r.bounds_accesses);
    }
}

#[test]
fn a_store_beside_the_count_word_is_accepted() -> Result<(), String> {
    judged("local.get 0 i32.const 2 i32.store offset=0", 3)?;
    judged("local.get 0 i32.const 64 i32.store offset=8", 3)?;
    Ok(())
}

#[test]
fn a_store_into_the_payload_is_accepted() -> Result<(), String> {
    judged("local.get 0 i64.const 7 i64.store offset=12", 3).map(|_| ())
}

#[test]
fn a_store_of_the_count_word_is_refused() {
    refused(judged("local.get 0 i32.const 0 i32.store offset=4", 3));
    refused(judged("local.get 0 i32.const 4 i32.add i32.const 0 i32.store", 5));
}

#[test]
fn a_wide_store_over_the_count_word_is_refused() {
    refused(judged("local.get 0 i64.const 0 i64.store offset=0", 3));
}

#[test]
fn a_wide_store_from_the_count_word_is_refused() {
    refused(judged("local.get 0 i64.const 0 i64.store offset=4", 3));
}

#[test]
fn a_byte_store_into_the_count_word_is_refused() {
    refused(judged("local.get 0 i32.const 0 i32.store8 offset=5", 3));
}

#[test]
fn a_fill_from_the_count_word_is_refused() {
    refused(judged("local.get 0 i32.const 4 i32.add i32.const 0 i32.const 4 memory.fill", 6));
}

#[test]
fn a_copy_over_the_header_is_refused() {
    refused(judged("local.get 0 local.get 3 i32.const 8 memory.copy", 4));
}

#[test]
fn an_atomic_store_of_the_count_word_is_refused() {
    refused(judged("local.get 0 i32.const 0 i32.atomic.store offset=4", 3));
}
