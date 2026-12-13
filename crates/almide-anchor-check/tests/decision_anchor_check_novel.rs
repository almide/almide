#[path = "../../../tests/support/novel.rs"]
mod novel;
mod common;

use common::module;

fn bundle(names: &[&str], drop: &[&str]) -> Vec<u8> {
    let mut b = String::from("almide-certificate-bundle 1\nproducer novel\nsource novel\n");
    for n in names {
        b.push_str(&format!("witness ownership 2 {n}\nid\n"));
    }
    for p in ["init", "bounds", "fields"] {
        if !drop.contains(&p) {
            b.push_str(&format!("witness {p} 0 (program)\n\n"));
        }
    }
    b.into_bytes()
}

fn anchors(frames: &str, names: Option<&str>, rc: bool) -> String {
    let mut a = String::from("almide-anchors 1\nalloc -\ninit \nbounds \nfields \njudges \nholds \n");
    if rc {
        a.push_str(&format!("rcfns - 0\nrc {frames}\nrcarms \nrcroutines \nrchelpers \n"));
    }
    a.push_str("proved - -\n");
    if let Some(n) = names {
        a.push_str(&format!("rcnames {n}\n"));
    }
    a
}

const BODY: &str = "local.get 0 call $alloc drop";

#[test]
fn novel_every_certified_function_needs_its_rc_frame_and_every_record_its_witness() {
    let wasm = module("(local i32 i32)", BODY);
    let f = novel::ident("certified");
    let g = novel::ident("stranger");
    let ok = |b: &[u8], a: &str| almide_anchor_check::check(&wasm, b, a);

    let r = ok(&bundle(&[&f], &[]), &anchors("1|d0", Some(&format!("1:{f}")), true)).expect("a covered frame is judged and holds");
    assert_eq!(r.rc.as_ref().map(|r| r.frames), Some(1));
    let r = ok(&bundle(&[&f], &[]), &anchors("", Some(&format!("-:{f}")), true)).expect("an unshipped body is named, not judged");
    assert_eq!(r.rc_unshipped, 1);

    let e = ok(&bundle(&[&f], &[]), &anchors("", Some(&format!("1:{f}")), true)).unwrap_err();
    assert!(e.contains("has no `rc` frame"), "{e}");
    let e = ok(&bundle(&[&f, &g], &[]), &anchors("1|d0", Some(&format!("1:{f}")), true)).unwrap_err();
    assert!(e.contains(&g) && e.contains("RC frame is missing"), "{e}");
    let e = ok(&bundle(&[&f], &[]), &anchors("1|d0", Some(&format!("1:{f} 1:{g}")), true)).unwrap_err();
    assert!(e.contains("does not certify"), "{e}");
    assert!(ok(&bundle(&[&f], &[]), &anchors("1|d0", None, true)).unwrap_err().contains("no `rcnames` line"));
    assert!(ok(&bundle(&[&f], &[]), &anchors("", None, false)).unwrap_err().contains("no `rc` lines"));

    for p in ["init", "bounds", "fields"] {
        let e = ok(&bundle(&[&f], &[p]), &anchors("1|d0", Some(&format!("1:{f}")), true)).unwrap_err();
        assert!(e.contains(&format!("no `{p}` record")), "{p}: {e}");
    }
}

const LOOP: &str = "(loop
    local.get 1 call $alloc drop
    i32.const 64 local.set 1
    local.get 0 i32.eqz br_if 0)
  local.get 1 call $alloc drop";

#[test]
fn novel_a_loop_back_release_is_held_to_the_rebind_that_performs_it() {
    let wasm = module("(local i32 i32)", LOOP);
    let f = novel::ident("looped");
    let run = |events: &str| almide_anchor_check::check(&wasm, &bundle(&[&f], &[]), &anchors(&format!("1|{events}"), Some(&format!("1:{f}")), true));
    let r = run("o1 D1 d1").expect("the loop-back holds the rebind's release, the epilogue its own");
    let rc = r.rc.expect("rc judged");
    assert_eq!((rc.frames, rc.calls, rc.rebind_unmatched), (1, 2, 1));
    run("o1 ( D1 | D1 ) d1").expect("exclusive loop-backs share the rebind's release");
    assert!(run("o1 D1 D1 d1").unwrap_err().contains("recorded events with no call [D1]"));
    let e = run("D1 d1").unwrap_err();
    assert!(e.contains("[D1]") && e.contains("calls with no recorded event [d@"), "{e}");
    assert!(run("o1 D1").unwrap_err().contains("calls with no recorded event [d@"));
}

#[test]
fn novel_a_droplayouts_line_changes_no_other_reading() {
    let wasm = module("(local i32 i32)", BODY);
    let f = novel::ident("certified");
    let plain = anchors("1|d0", Some(&format!("1:{f}")), true);
    let want = almide_anchor_check::check(&wasm, &bundle(&[&f], &[]), &plain).expect("the plain file holds");
    let at_end = format!("{plain}droplayouts 3:1,12,2 4:-\n");
    let in_front = plain.replacen("rcfns ", "droplayouts 3:3,4,1,0,2\nrcfns ", 1);
    assert_ne!(in_front, plain);
    for a in [at_end, in_front] {
        let got = almide_anchor_check::check(&wasm, &bundle(&[&f], &[]), &a).expect("a `droplayouts` line is skipped");
        assert_eq!(got.rc.as_ref().map(|r| r.frames), want.rc.as_ref().map(|r| r.frames));
        assert_eq!(got.rc.as_ref().map(|r| r.calls), want.rc.as_ref().map(|r| r.calls));
        assert_eq!(got.rc_unshipped, want.rc_unshipped);
    }
    let bad = format!("{}droplayouts 3:-\n", anchors("", Some(&format!("1:{f}")), true));
    let e = almide_anchor_check::check(&wasm, &bundle(&[&f], &[]), &bad).unwrap_err();
    assert!(e.contains("has no `rc` frame"), "{e}");
}
