use super::line_form::flat_item;
use super::*;
use Ev::*;

fn cert(log: &[Ev], n: u32) -> String {
    render(log, n).expect("renders")
}

fn bind(local: u32, obj: u32) -> Ev {
    Bind { local, obj, owner: true }
}

#[test]
fn a_straight_line_renders_flat() {
    assert_eq!(cert(&[Birth(0), Op(0, 'i'), bind(3, 0), LOp(3, 'd')], 1), "id\n");
}

#[test]
fn a_param_shared_in_one_arm_renders_as_a_whole_line_branch() {
    let log = [Birth(0), Op(0, 'i'), bind(3, 0), Open, LOp(3, 'a'), LOp(3, 'm'), Arm, Close, LOp(3, 'd')];
    assert_eq!(cert(&log, 1), "{iamd|id}\n");
}

#[test]
fn a_local_bound_in_one_arm_is_released_at_the_epilogue_on_that_path_only() {
    let log = [Open, Birth(0), Op(0, 'i'), bind(4, 0), Arm, Close, LOp(4, 'd')];
    assert_eq!(cert(&log, 1), "{|id}\n");
}

#[test]
fn a_var_reassigned_in_one_arm_is_followed_across_the_join() {
    let log = [
        Birth(0), Op(0, 'i'), bind(3, 0),
        Open, LOp(3, 'd'), Birth(1), Op(1, 'i'), bind(3, 1), Arm, Close,
        LOp(3, 'd'),
    ];
    assert_eq!(cert(&log, 2), "id\n{|id}\n");
}

#[test]
fn an_abort_holding_a_prefix_of_a_returning_path_needs_no_arm() {
    let log = [Birth(0), Op(0, 'i'), bind(3, 0), Open, Abort, Arm, Close, LOp(3, 'd')];
    assert_eq!(cert(&log, 1), "id\n");
}

#[test]
fn an_abort_no_returning_path_extends_ends_in_the_terminal() {
    let log = [Open, Birth(0), Op(0, 'i'), Abort, Arm, Close];
    assert_eq!(cert(&log, 1), "{|it}\n");
    let log = [Birth(0), Op(0, 'i'), bind(3, 0), Open, LOp(3, 'a'), Abort, Arm, Close, LOp(3, 'd')];
    assert_eq!(cert(&log, 1), "{iat|id}\n");
}

#[test]
fn an_exit_ends_its_path() {
    let log = [Birth(0), Op(0, 'i'), bind(3, 0), Open, LOp(3, 'd'), Exit, Arm, Close, LOp(3, 'd')];
    assert_eq!(cert(&log, 1), "id\n");
    let leak = [Birth(0), Op(0, 'i'), bind(3, 0), Open, Exit, Arm, Close, LOp(3, 'd')];
    assert_eq!(cert(&leak, 1), "{i|id}\n");
}

#[test]
fn a_nested_exit_inside_an_exiting_arm_is_its_own_flat_item() {
    let (h, f) = hoist("i{dx|}a{amx|}d");
    assert_eq!(h, vec!["{idx|}".to_string(), "{iaamx|}".to_string()]);
    assert_eq!(f, "iad");
    assert_eq!(flat_exits("a{bx|}c", false), vec![("ab".to_string(), false), ("ac".to_string(), false)]);
    assert_eq!(flat_exits("a{bt|}c", true), vec![("ab".to_string(), true), ("ac".to_string(), true)]);
}

#[test]
fn more_than_two_whole_paths_are_terminal_items_and_a_tail() {
    let site = [Open, LOp(3, 'a'), LOp(3, 'm'), Arm, Close];
    let mut log = vec![Birth(0), Op(0, 'i'), bind(3, 0)];
    log.extend(site.clone());
    log.extend(site);
    log.push(LOp(3, 'd'));
    assert_eq!(cert(&log, 1), "{iamamdx|}{iamdx|}id\n");
}

#[test]
fn several_exits_fold_into_branch_return_items() {
    let site = |arm: &[Ev]| {
        let mut v = vec![Open];
        v.extend_from_slice(arm);
        v.extend([Exit, Arm, Close]);
        v
    };
    let share = [LOp(3, 'a'), LOp(3, 'm')];
    let run = |first: &[Ev]| {
        let mut log = vec![Birth(0), Op(0, 'i'), bind(3, 0)];
        log.extend(site(first));
        log.extend(share.clone());
        log.extend(site(&[LOp(3, 'd')]));
        log.extend(share.clone());
        log.push(LOp(3, 'd'));
        cert(&log, 1)
    };
    assert_eq!(run(&[LOp(3, 'd')]), "i{dx|}am{dx|}amd\n");
    assert_eq!(run(&[]), "i{x|}am{dx|}amd\n");
}

#[test]
fn a_loop_body_is_an_activation_and_its_locals_live_one_iteration() {
    let log = [
        Birth(0), Op(0, 'i'), bind(3, 0),
        LoopOpen,
        DecOld(4), Birth(1), Op(1, 'i'), bind(4, 1),
        LOp(3, 'a'), LOp(3, 'm'),
        LoopClose,
        LOp(3, 'd'), LOp(4, 'd'),
    ];
    assert_eq!(cert(&log, 2), "id\nam\n\nid\n");
}

#[test]
fn a_rebind_in_the_same_iteration_releases_the_earlier_block() {
    let log = [
        LoopOpen,
        DecOld(4), Birth(0), Op(0, 'i'), bind(4, 0),
        DecOld(4), Birth(1), Op(1, 'i'), bind(4, 1),
        LoopClose,
        LOp(4, 'd'),
    ];
    assert_eq!(cert(&log, 2), "\nid\n\nid\n");
}

#[test]
fn a_break_ends_the_iteration() {
    let log = [LoopOpen, DecOld(4), Birth(0), Op(0, 'i'), bind(4, 0), Open, Jump, Arm, Close, LoopClose];
    assert_eq!(cert(&log, 1), "\nid\n");
}

#[test]
fn an_exit_inside_a_loop_body_is_a_path_of_the_holder_of_each_object() {
    let exit = |rel: &[Ev]| {
        let mut log = vec![Birth(0), Op(0, 'i'), bind(3, 0), LoopOpen, DecOld(4), Birth(1), Op(1, 'i'), bind(4, 1), Open];
        log.extend_from_slice(rel);
        log.extend([Exit, Arm, Close, LoopClose, LOp(3, 'd'), LOp(4, 'd')]);
        cert(&log, 2)
    };
    assert_eq!(exit(&[LOp(3, 'd'), LOp(4, 'd')]), "id\n\nid\n");
    assert_eq!(exit(&[LOp(4, 'd')]), "{i|id}\n\nid\n");
    assert_eq!(exit(&[LOp(3, 'd')]), "id\n\n{i|id}\n");
    let log = [Birth(0), Op(0, 'i'), bind(3, 0), LoopOpen, LOp(3, 'a'), Exit, LoopClose, LOp(3, 'd')];
    assert_eq!(cert(&log, 1), "{ia|id}\n");
}

#[test]
fn an_exit_from_a_nested_loop_is_lifted_level_by_level() {
    let log = [
        Birth(0), Op(0, 'i'), bind(3, 0),
        LoopOpen, LOp(3, 'a'), LOp(3, 'm'), DecOld(4), Birth(1), Op(1, 'i'), bind(4, 1),
        LoopOpen, Open, LOp(3, 'd'), LOp(4, 'd'), Exit, Arm, Close, LoopClose,
        LoopClose,
        LOp(3, 'd'), LOp(4, 'd'),
    ];
    assert_eq!(cert(&log, 2), "{iamd|id}\nam\n\nid\n");
}

#[test]
fn an_unbalanced_log_withdraws() {
    assert!(render(&[Open, Birth(0)], 1).is_err());
    assert!(render(&[LoopOpen, Birth(0)], 1).is_err());
}

#[test]
fn the_control_state_marks_dead_code_after_an_exit_and_a_jump() {
    let mut b = Branches::default();
    let mut log = Vec::new();
    b.open(&mut log);
    b.arm(&mut log);
    b.exit(&mut log);
    assert!(b.dead());
    b.arm(&mut log);
    assert!(!b.dead());
    b.exit(&mut log);
    b.close(&mut log);
    assert!(b.dead(), "every arm exited: the frame is dead after the join");
    let mut b = Branches::default();
    b.loop_open(&mut log);
    b.jump(&mut log);
    assert!(b.dead());
    b.loop_close(&mut log);
    assert!(!b.dead(), "the code after a loop is live");
    assert!(b.settled());
}

fn sequential_sites(n: usize, arms: impl Fn(usize) -> (Vec<Ev>, Vec<Ev>)) -> Vec<Ev> {
    let mut log = vec![Birth(0), Op(0, 'i'), bind(3, 0)];
    for k in 0..n {
        let (then, else_) = arms(k);
        log.push(Open);
        log.extend(then);
        log.push(Arm);
        log.extend(else_);
        log.push(Close);
    }
    log.push(LOp(3, 'd'));
    log
}

fn accepted(cert: &str) -> bool {
    almide_verify::check(almide_verify::Property::Ownership, cert.as_bytes())
}

fn share_or_read() -> (Vec<Ev>, Vec<Ev>) {
    (vec![LOp(3, 'a'), LOp(3, 'm')], vec![LOp(3, 'b')])
}

#[test]
fn sequential_branches_past_the_cap_join_at_each_site() {
    let c = cert(&sequential_sites(8, |_| share_or_read()), 1);
    assert_eq!(c, format!("i{}d\n", "{am|b}".repeat(8)));
    assert!(accepted(&c));
    assert_eq!(cert(&sequential_sites(1, |_| share_or_read()), 1), "{iamd|ibd}\n");
}

#[test]
fn a_joined_arm_that_faults_is_still_refused() {
    let log = sequential_sites(8, |k| if k == 5 { (vec![LOp(3, 'd'), LOp(3, 'd'), LOp(3, 'a'), LOp(3, 'a')], vec![LOp(3, 'b')]) } else { share_or_read() });
    let c = cert(&log, 1);
    assert!(c.contains("{b|ddaa}"), "{c}");
    assert!(!accepted(&c), "{c}");
}

#[test]
fn an_unbalanced_arm_is_never_joined() {
    let log = sequential_sites(8, |k| if k == 5 { (vec![LOp(3, 'a')], vec![LOp(3, 'b')]) } else { share_or_read() });
    let c = cert(&log, 1);
    assert!(!accepted(&c), "{c}");
    let c = cert(&sequential_sites(1, |_| (vec![LOp(3, 'a')], vec![LOp(3, 'b')])), 1);
    assert!(!accepted(&c), "{c}");
}

fn select_lanes(lanes: usize, leak_at: Option<usize>) -> Vec<Ev> {
    let alias = |src| Alias { local: 4, src, owner: true };
    let mut log = vec![Birth(0), Op(0, 'i'), bind(0, 0)];
    for k in 0..lanes {
        log.push(Open);
        log.push(LOp(0, 'a'));
        if leak_at != Some(k) {
            log.push(DecOld(4));
        } else {
            log.push(Bind { local: 9, obj: 7, owner: false });
        }
        log.extend([alias(0), Arm, DecOld(4), alias(1), Close, LOp(4, 'b')]);
    }
    log.extend([LOp(4, 'd'), LOp(0, 'd')]);
    log
}

#[test]
fn paths_that_reconverge_in_one_state_merge_into_a_nested_branch() {
    let c = cert(&select_lanes(8, None), 1);
    assert!(c.contains("{{"), "nested: {c}");
    assert!(accepted(&c), "{c}");
    match render(&select_lanes(8, Some(3)), 1) {
        Ok(c) => assert!(!accepted(&c), "a leaking lane certified: {c}"),
        Err(e) => assert!(e.starts_with("branch-paths"), "{e}"),
    }
}

#[test]
fn an_abort_past_a_joined_branch_is_one_item_per_run() {
    let log = |fault: bool| {
        let mut log = sequential_sites(1, |_| share_or_read());
        let release = log.pop().expect("the last release");
        log.extend([Open, LOp(3, 'a')]);
        log.extend((0..if fault { 3 } else { 0 }).map(|_| LOp(3, 'd')));
        log.extend([Abort, Arm, Close]);
        for _ in 0..7 {
            let (share, read) = share_or_read();
            log.push(Open);
            log.extend(share);
            log.push(Arm);
            log.extend(read);
            log.push(Close);
        }
        log.push(release);
        log
    };
    let c = cert(&log(false), 1);
    assert!(accepted(&c), "{c}");
    let c = cert(&log(true), 1);
    assert!(!accepted(&c), "an abort that frees past zero certified: {c}");
    assert_eq!(flat_runs("ib{am|b}d", 64), Some(vec!["ibamd".into(), "ibbd".into()]));
    assert_eq!(flat_runs("i{{b|}a|m}", 64), Some(vec!["iba".into(), "ia".into(), "im".into()]));
    let path = |events: &str, aborted: bool| Path { events: events.into(), aborted, ..Path::default() };
    let c = line(&[path("ia{m|d}", true), path("id", false), path("im", false)], Exits::Join).expect("flat items");
    assert_eq!(c, "{iadt|}{iamt|}{id|im}");
    assert!(accepted(&c), "{c}");
    let c = line(&[path("i{m|dd}", true), path("id", false), path("im", false)], Exits::Join).expect("flat items");
    assert!(!accepted(&c), "{c}");
    assert_eq!(flat_item("{i{am|b}dx|}"), Some(vec!["{iamdx|}".into(), "{ibdx|}".into()]));
    assert_eq!(flat_runs("i{dx|}d", 64), None);
    assert_eq!(flat_runs(&"{a|b}".repeat(7), 64), None);
}

#[test]
fn a_loop_entered_twice_in_the_same_state_is_queued_once() {
    let mut log = vec![Birth(0), Op(0, 'i'), bind(3, 0), Open, LOp(3, 'b'), Arm, Close];
    for _ in 0..40 {
        log.extend([LoopOpen, LOp(3, 'a'), LOp(3, 'd'), LoopClose]);
    }
    log.push(LOp(3, 'd'));
    let c = cert(&log, 1);
    assert_eq!(c, format!("{{ibd|id}}\n{}", "ad\n".repeat(40)));
    assert!(accepted(&c));
}
