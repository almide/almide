//! #5004 — `!` over a top-level `let` in the structural witness. The global
//! took its block once in main's prelude and no statement writes that global
//! again, so the carrier is no credit of the reading frame's and outlives it:
//!
//! - in `main` the site aborts on err, and the payload is a view its
//!   consumer shares (`am`);
//! - in an effect fn the err arm propagates the global's own block: the
//!   route's `$inc` is a view's share and that share leaves (`am`), and the
//!   exit releases nothing for the carrier;
//! - the payload read on the ok path is a view of the carrier's slot, as it
//!   is under a carrier a local holds.
//!
//! A module-level `var` is not this. A writer releases the block it held, so
//! a reader that still holds the payload would read freed memory: the frame
//! DECLINES (`unwrap:borrowed-temp`). Before #5004 the propagating route
//! poisoned there instead, a hook disagreement the corpus never reached.
//!
//! No new event letter.

const PROGRAM: &str = r#"fn mk(s: String) -> Result[String, String] = if s == "" then err("empty")
else ok(s + "!")

fn inc() -> Result[(Int) -> Int, String] = ok((x) => x + 1)

fn call(f: (Int) -> Int) -> Int = f(1)

let word = mk("a")

let step = inc()

var slot = mk("b")

effect fn shout() -> String = word!

effect fn bound() -> Int = {
  let f = step!
  f(1)
}

effect fn passed() -> Int = call(step!)

effect fn from_var() -> String = slot!

effect fn main() -> Unit = {
  println(word!)
  println("${call(step!)}")
  println(shout()!)
  println("${bound()!} ${passed()!}")
  slot = mk("c")
  println(from_var()!)
}
"#;

fn witnesses() -> std::collections::BTreeMap<String, String> {
    let ir = almide_spine::s5::lower_to_ir("unwrap_top_let.almd", PROGRAM).expect("front");
    almide_wasm::witness::start_collecting();
    let _ = almide_wasm::emit_program(&ir).expect("the structural leg lowers the probe");
    almide_wasm::witness::take().into_iter().collect()
}

fn accepted(cert: &str) -> bool {
    almide_verify::check(almide_verify::Property::Ownership, cert.as_bytes())
}

#[test]
fn a_top_level_let_under_bang_is_read_as_a_view() {
    // ONE test: the witness sink is process-global.
    let w = witnesses();
    let pinned = [
        // The err arm shares the global's block and that share leaves
        // (`am`); on the ok path the payload is shared into the ok carrier's
        // slot (`am`), and the carrier is born and leaves (`im`).
        ("shout", "{|am}\n{|am}\n{|im}\n"),
        // The payload bound to a local: the bind's share, released with the
        // frame (`ad`).
        ("bound", "{|am}\n{|ad}\n{|im}\n"),
        // The payload handed to a callee that keeps it (`am`).
        ("passed", "{|am}\n{|am}\n{|im}\n"),
    ];
    for (name, want) in pinned {
        let cert = w.get(name).unwrap_or_else(|| panic!("{name} is witnessed: {w:?}"));
        assert!(!cert.starts_with('!'), "{name} no longer certifies a `!` over a top-level let: {cert:?}");
        assert!(accepted(cert), "{name}: the portable checker must accept {cert:?}");
        assert_eq!(cert, want, "{name}");
    }
    // `main` aborts where the others propagate: no carrier leaves, and each
    // payload is a view its consumer takes a credit of.
    let main = &w["main"];
    assert!(!main.starts_with('!'), "main no longer certifies a `!` over a top-level let: {main:?}");
    assert!(accepted(main), "main: the portable checker must accept {main:?}");

    // The same site over a module-level `var` withdraws the frame and says
    // why. It is a decline, never the poison sentinel: the frame's later
    // hooks have nothing to disagree with.
    assert_eq!(w["from_var"], "!decline:unwrap:borrowed-temp\n");

    // The view's line is checked like any block's: a share that never
    // leaves, or one that leaves twice, is refused.
    for (bad, what) in [("{|a}\n{|am}\n{|im}\n", "share left over"), ("{|amm}\n{|am}\n{|im}\n", "left twice")] {
        assert!(!accepted(bad), "{what}: the checker must refuse {bad:?}");
    }
}
