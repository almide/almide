use almide_anchor_check::{check_runs, decode, Report};

const SWAP: &str = "local.get 0 local.get 1 i64.ge_u
  local.get 1 local.get 2 i32.load offset=4 i32.const 3 i32.shr_u i64.extend_i32_u i64.ge_u i32.or
  if i32.const 0 drop unreachable end
  local.get 2 local.get 1 i32.wrap_i64 i32.const 3 i32.shl i32.add local.set 4
  local.get 2 local.get 0 i32.wrap_i64 i32.const 3 i32.shl i32.add local.set 3
  loop
    local.get 3 i64.load offset=12 local.set 5
    local.get 3 local.get 4 i64.load offset=12 i64.store offset=12
    local.get 4 local.get 5 i64.store offset=12
    local.get 3 i32.const 8 i32.add local.tee 3
    local.get 4 i32.const 8 i32.sub local.tee 4
    i32.lt_u br_if 0
  end";

const FROM_ZERO: &str = "local.get 1 local.get 2 i32.load offset=4 i32.const 3 i32.shr_u i64.extend_i32_u i64.ge_u
  if i32.const 0 drop unreachable end
  local.get 2 local.get 1 i32.wrap_i64 i32.const 3 i32.shl i32.add local.set 4
  local.get 2 local.set 3
  loop
    local.get 3 i64.load offset=12 local.set 5
    local.get 3 local.get 4 i64.load offset=12 i64.store offset=12
    local.get 4 local.get 5 i64.store offset=12
    local.get 3 i32.const 8 i32.add local.tee 3
    local.get 4 i32.const 8 i32.sub local.tee 4
    i32.lt_u br_if 0
  end";

const SHIFT: &str = "local.get 0 i64.const 1 i64.ge_u
  local.get 0 local.get 2 i32.load offset=4 i32.const 3 i32.shr_u i64.extend_i32_u i64.lt_u i32.and
  if
    local.get 2 local.set 4
    local.get 2 local.get 0 i32.wrap_i64 i32.const 3 i32.shl i32.add local.set 6
    loop
      local.get 4 local.get 4 i64.load offset=20 i64.store offset=12
      local.get 4 i32.const 8 i32.add local.tee 4 local.get 6 i32.lt_u br_if 0
    end
  end";

const COPY: &str = "local.get 0 i64.const 2 i64.ge_u
  local.get 0 local.get 2 i32.load offset=4 i32.const 3 i32.shr_u i64.extend_i32_u i64.le_u i32.and
  local.get 0 local.get 3 i32.load offset=4 i32.const 3 i32.shr_u i64.extend_i32_u i64.le_u i32.and
  if
    local.get 2 local.set 4 local.get 3 local.set 6
    local.get 2 local.get 0 i32.wrap_i64 i32.const -2 i32.and i32.const 3 i32.shl i32.add local.set 7
    loop
      local.get 4 local.get 6 v128.load offset=12 v128.store offset=12
      local.get 6 i32.const 16 i32.add local.set 6
      local.get 4 i32.const 16 i32.add local.tee 4 local.get 7 i32.lt_u br_if 0
    end
  end";

fn judged(body: &str, anchors: &str) -> Result<Report, String> {
    let bytes = wat::parse_str(format!(
        "(module (memory 1) (func (param i64 i64 i32) (local i32 i32 i64 i32 i32) {body}))"
    ))
    .unwrap_or_else(|e| panic!("the case is not a module: {e}"));
    let mut r = Report::default();
    check_runs(&decode(&bytes)?, anchors, &mut r).map(|()| r)
}

fn swap(body: &str) -> Result<Report, String> {
    judged(body, "swaps 0:10\ncopies \n")
}

fn swap_from_zero(body: &str) -> Result<Report, String> {
    judged(body, "swaps 0:6\ncopies \n")
}

fn copy(body: &str) -> Result<Report, String> {
    judged(body, "swaps \ncopies 0:18\n")
}

fn shift(body: &str) -> Result<Report, String> {
    judged(body, "shifts 0:10\n")
}

fn every_change_is_refused(whole: &str, run: fn(&str) -> Result<Report, String>, changes: &[(&str, &str)]) {
    for (from, to) in changes {
        assert!(whole.contains(from), "the list has no `{from}`");
        let changed = whole.replacen(from, to, 1);
        assert!(run(&changed).is_err(), "accepted with `{from}` read as `{to}`");
    }
}

#[test]
fn the_swap_run_is_accepted() -> Result<(), String> {
    let r = swap(SWAP)?;
    assert_eq!((r.swap_runs, r.copy_runs), (1, 0));
    Ok(())
}

#[test]
fn the_copy_run_is_accepted() -> Result<(), String> {
    let r = copy(COPY)?;
    assert_eq!((r.swap_runs, r.copy_runs), (0, 1));
    Ok(())
}

#[test]
fn a_changed_swap_run_is_refused() {
    every_change_is_refused(
        SWAP,
        swap,
        &[
            ("local.get 0 local.get 1 i64.ge_u", "local.get 0 local.get 1 i64.gt_u"),
            ("local.get 0 local.get 1 i64.ge_u", "local.get 0 local.get 1 i64.ge_s"),
            ("i64.extend_i32_u i64.ge_u", "i64.extend_i32_u i64.gt_u"),
            ("i64.extend_i32_u i64.ge_u", "i64.extend_i32_u i64.ge_s"),
            ("i32.or", "i32.and"),
            ("i32.load offset=4", "i32.load offset=0"),
            ("i32.const 3 i32.shr_u", "i32.const 2 i32.shr_u"),
            ("drop unreachable end", "drop end"),
            ("drop unreachable end", "drop unreachable else end"),
            ("drop unreachable end", "drop unreachable end nop"),
            ("local.get 2 local.get 1 i32.wrap_i64", "local.get 3 local.get 1 i32.wrap_i64"),
            ("i32.const 3 i32.shl", "i32.const 4 i32.shl"),
            ("i64.load offset=12 local.set 5", "i64.load offset=20 local.set 5"),
            ("i64.store offset=12", "i64.store offset=20"),
            ("i32.const 8 i32.add local.tee 3", "i32.const 16 i32.add local.tee 3"),
            ("i32.const 8 i32.sub", "i32.const 4 i32.sub"),
            ("i32.lt_u br_if 0", "i32.le_u br_if 0"),
            ("local.tee 4\n    i32.lt_u", "local.tee 6\n    i32.lt_u"),
        ],
    );
}

#[test]
fn the_swap_run_from_slot_zero_is_accepted() -> Result<(), String> {
    let r = swap_from_zero(FROM_ZERO)?;
    assert_eq!((r.swap_runs, r.copy_runs), (1, 0));
    Ok(())
}

#[test]
fn a_changed_swap_run_from_slot_zero_is_refused() {
    every_change_is_refused(
        FROM_ZERO,
        swap_from_zero,
        &[
            ("i64.extend_i32_u i64.ge_u", "i64.extend_i32_u i64.gt_u"),
            ("i64.extend_i32_u i64.ge_u", "i64.extend_i32_u i64.ge_s"),
            ("i32.load offset=4", "i32.load offset=0"),
            ("i32.const 3 i32.shr_u", "i32.const 2 i32.shr_u"),
            ("drop unreachable end", "drop end"),
            ("local.get 2 local.get 1 i32.wrap_i64", "local.get 2 local.get 0 i32.wrap_i64"),
            ("local.get 2 local.set 3", "local.get 4 local.set 3"),
            ("i32.const 3 i32.shl", "i32.const 4 i32.shl"),
            ("i64.load offset=12 local.set 5", "i64.load offset=20 local.set 5"),
            ("i32.const 8 i32.add local.tee 3", "i32.const 16 i32.add local.tee 3"),
            ("i32.const 8 i32.sub", "i32.const 4 i32.sub"),
            ("i32.lt_u br_if 0", "i32.le_u br_if 0"),
        ],
    );
}

#[test]
fn a_front_pointer_away_from_slot_zero_needs_its_own_test() {
    let scaled = "local.get 2 local.get 0 i32.wrap_i64 i32.const 3 i32.shl i32.add local.set 3";
    assert!(swap_from_zero(&FROM_ZERO.replace("local.get 2 local.set 3", scaled)).is_err());
    assert!(swap(&SWAP.replace(scaled, "local.get 2 local.set 3")).is_err());
}

#[test]
fn a_changed_copy_run_is_refused() {
    every_change_is_refused(
        COPY,
        copy,
        &[
            ("i64.const 2 i64.ge_u", "i64.const 1 i64.ge_u"),
            ("i64.const 2 i64.ge_u", "i64.const 2 i64.ge_s"),
            ("i64.le_u i32.and\n  local.get 0 local.get 3", "i64.le_s i32.and\n  local.get 0 local.get 3"),
            ("local.get 0 local.get 3 i32.load", "local.get 0 local.get 2 i32.load"),
            ("i32.const -2 i32.and", "i32.const -1 i32.and"),
            ("i32.const 3 i32.shl", "i32.const 4 i32.shl"),
            ("v128.load offset=12", "v128.load offset=28"),
            ("v128.store offset=12", "v128.store offset=28"),
            ("i32.const 16 i32.add local.set 6", "i32.const 32 i32.add local.set 6"),
            ("i32.lt_u br_if 0", "i32.le_u br_if 0"),
            ("i32.and\n  if", "i32.or\n  if"),
        ],
    );
}

#[test]
fn a_run_whose_pointers_share_a_local_is_refused() {
    let one = SWAP.replace("local.set 4", "local.set 3").replace("local.tee 4", "local.tee 3").replace("local.get 4", "local.get 3");
    assert!(swap(&one).is_err_and(|e| e.contains("not distinct")));
    let block = COPY.replace("local.set 4", "local.set 2").replace("local.tee 4", "local.tee 2").replace("local.get 4", "local.get 2");
    assert!(copy(&block).is_err_and(|e| e.contains("not distinct")));
}

#[test]
fn a_site_that_is_not_there_or_not_located_is_refused() {
    assert!(judged(SWAP, "swaps 0:9\n").is_err());
    assert!(judged(SWAP, "swaps 3:10\n").is_err());
    assert!(judged(SWAP, "copies 0:10\n").is_err());
    assert!(judged(SWAP, "swaps -\n").is_err());
    assert!(judged(SWAP, "swaps 0:10\nswaps 0:10\n").is_err());
}

#[test]
fn the_shift_run_is_accepted() -> Result<(), String> {
    let r = shift(SHIFT)?;
    assert_eq!((r.swap_runs, r.copy_runs, r.shift_runs), (0, 0, 1));
    Ok(())
}

#[test]
fn a_changed_shift_run_is_refused() {
    every_change_is_refused(
        SHIFT,
        shift,
        &[
            ("i64.const 1 i64.ge_u", "i64.const 0 i64.ge_u"),
            ("i64.const 1 i64.ge_u", "i64.const 1 i64.ge_s"),
            ("i64.lt_u i32.and", "i64.le_u i32.and"),
            ("i64.lt_u i32.and", "i64.lt_s i32.and"),
            ("i64.lt_u i32.and", "i64.lt_u i32.or"),
            ("i32.load offset=4", "i32.load offset=0"),
            ("i32.const 3 i32.shr_u", "i32.const 2 i32.shr_u"),
            ("local.get 2 local.set 4", "local.get 3 local.set 4"),
            ("local.set 6", "local.set 4"),
            ("i32.const 3 i32.shl", "i32.const 4 i32.shl"),
            ("i64.load offset=20", "i64.load offset=28"),
            ("i64.store offset=12", "i64.store offset=20"),
            ("i32.const 8 i32.add", "i32.const 16 i32.add"),
            ("i32.lt_u br_if 0", "i32.le_u br_if 0"),
        ],
    );
}
