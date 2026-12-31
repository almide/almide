use almide_anchor_check::{check_rc, decode, RcFns, RcReport};

mod common;

const RELEASE: &str = "local.get 0 call $alloc drop";

fn one_of_two() -> String {
    format!("i32.const 64 local.set 0 local.get 1 (if (then {RELEASE}) (else {RELEASE}))")
}

fn judged(steps: &[String]) -> Result<usize, String> {
    let mut windows = Vec::new();
    let mut events = String::new();
    for n in 1..=steps.len() {
        let prefix = common::module("(local i32 i32)", &steps[..n].join(" "));
        let end = decode(&prefix)?[1].ops.len() - 2;
        windows.push((1, 0, end));
        if n <= 3 {
            events.push_str(&format!("h0@0-{end} "));
        }
    }
    let bytes = common::module("(local i32 i32)", &steps.join(" "));
    let bodies = decode(&bytes)?;
    let releases = [0u32].into_iter().collect();
    let fns = RcFns { inc: None, releases: &releases, sigs: &Default::default(), judges: &[], alloc: None, flat: None, free: None };
    let mut r = RcReport::default();
    check_rc(&bodies, 0, fns, &[(1, events.trim_end().to_string())], &[windows, vec![]], &mut r).map(|()| r.calls)
}

#[test]
fn nested_moves_through_one_variable_are_each_released_once_per_path() -> Result<(), String> {
    assert_eq!(judged(&[one_of_two(), one_of_two(), one_of_two()])?, 6);
    Ok(())
}

#[test]
fn one_release_more_than_the_moves_is_refused_wherever_it_stands() {
    for at in 0..=3 {
        let mut steps = vec![one_of_two(), one_of_two(), one_of_two()];
        steps.insert(at, RELEASE.to_string());
        assert!(judged(&steps).unwrap_err().contains("calls with no recorded event"), "extra release at {at}");
    }
}

#[test]
fn a_second_release_on_one_path_is_refused() {
    let twice = format!("local.get 1 (if (then {RELEASE} {RELEASE}) (else {RELEASE}))");
    assert!(judged(&[one_of_two(), twice, one_of_two()]).unwrap_err().contains("calls with no recorded event"));
}
