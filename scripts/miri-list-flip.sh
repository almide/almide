#!/usr/bin/env bash
# almide_list_flip (runtime/rs/src/list.rs) holds the one `unsafe` block that exchanges a
# list's two ends. What it reads and writes depends on the length of the run alone, and runs
# longer than ALMIDE_LIST_SHORT_RUN never reach the block, so Miri runs EVERY length that
# does, the lengths just past it, and ranges outside the list. A clean run counts only when two controls, each planted
# in a copy of the routine, are caught.
set -uo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."
SRC=runtime/rs/src/list.rs
MIRI_TOOLCHAIN="${MIRI_TOOLCHAIN:-nightly-2026-08-01}"
cargo "+$MIRI_TOOLCHAIN" miri --version >/dev/null 2>&1 || { echo "::error::miri-list-flip: no miri on $MIRI_TOOLCHAIN"; exit 2; }
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

cap="$(grep -E '^pub const ALMIDE_LIST_SHORT_RUN: usize = [0-9]+;$' "$SRC")"
routine="$(sed -n '/^pub fn almide_list_flip(/,/^}/p' "$SRC")"
[ -n "$cap" ] && [ "$(grep -c 'unsafe {' <<< "$routine")" = 1 ] || {
  echo "::error::miri-list-flip: $SRC no longer holds ALMIDE_LIST_SHORT_RUN and almide_list_flip with one unsafe block"; exit 2; }
# the block itself says so if a slice past the cap ever reaches it
guarded="${routine/unsafe \{/assert!(run.len() <= ALMIDE_LIST_SHORT_RUN, \"past the cap\"); unsafe \{}"

program() { # <dir> <routine>
  mkdir -p "$1/src"
  printf '[package]\nname = "flip"\nversion = "0.0.0"\nedition = "2021"\n[workspace]\n' > "$1/Cargo.toml"
  { printf '%s\n%s\n' "$cap" "$2"; cat <<'RS'; } > "$1/src/main.rs"
fn out() -> ! {
    panic!("out of range")
}
fn main() {
    let most = ALMIDE_LIST_SHORT_RUN + 8;
    for n in 1..=most {
        for lo in 0..n {
            let mut xs: Vec<i64> = (0..n as i64).collect::<Vec<_>>().into_boxed_slice().into_vec();
            let mut want = xs.clone();
            want[lo..].reverse();
            assert_eq!(almide_list_flip(&mut xs, lo as i64, n as i64 - 1, out), (n - lo) as i64 / 2, "length {}", n - lo);
            assert_eq!(xs, want, "length {} from {lo}", n - lo);
        }
        let mut xs: Vec<i64> = (0..most as i64 + 1).collect();
        let mut want = xs.clone();
        want[..n].reverse();
        almide_list_flip(&mut xs, 0, n as i64 - 1, out);
        assert_eq!(xs, want, "length {n} at the front of a longer list");
    }
    std::panic::set_hook(Box::new(|_| {}));
    for n in 0..=most as i64 {
        for (lo, hi) in [(0, n), (-1, n - 1), (n, n + 1), (0, i64::MAX), (i64::MIN, 0)] {
            let mut xs: Vec<i64> = (0..n).collect();
            assert!(std::panic::catch_unwind(move || almide_list_flip(&mut xs, lo, hi, out)).is_err(), "length {n}: {lo}..={hi} was let through");
        }
    }
    println!("lengths 0..={most}");
}
RS
}
run() { (cd "$1" && cargo "+$MIRI_TOOLCHAIN" miri run -q) > "$1/out" 2> "$1/err"; }

program "$WORK/clean" "$guarded"
program "$WORK/bound" "${guarded/saturating_sub(1)/saturating_sub(0)}"
program "$WORK/cap" "${guarded/min(ALMIDE_LIST_SHORT_RUN)/min(ALMIDE_LIST_SHORT_RUN + 1)}"
for c in bound cap; do
  cmp -s "$WORK/$c/src/main.rs" "$WORK/clean/src/main.rs" && { echo "::error::miri-list-flip: the $c control changed nothing"; exit 1; }
done

run "$WORK/clean" || { echo "::error::miri-list-flip: almide_list_flip fails"; grep -E 'Undefined Behavior|panicked|length|past the cap|^error' "$WORK/clean/err" | head -5; exit 1; }
run "$WORK/bound"
grep -q 'Undefined Behavior' "$WORK/bound/err" || { echo "::error::miri-list-flip: a bound one past the end was not reported as undefined behaviour — no verdict below would mean anything"; tail -n 5 "$WORK/bound/err"; exit 1; }
run "$WORK/cap"
grep -q 'past the cap' "$WORK/cap/err" || { echo "::error::miri-list-flip: a cap raised by one was not noticed — the lengths below would not be all of them"; tail -n 5 "$WORK/cap/err"; exit 1; }
echo "controls: a bound one past the end is undefined behaviour, a cap raised by one is caught"

echo "miri-list-flip: $(cat "$WORK/clean/out") of almide_list_flip, no undefined behaviour; the unsafe block runs for $(grep -oE '[0-9]+' <<< "$cap" | tail -1) elements or fewer"
