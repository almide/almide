#!/usr/bin/env bash
set -uo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."
ROOT="$PWD"
ALMIDE_BIN="${ALMIDE_BIN:-$ROOT/target/release/almide}"
MIRI_TOOLCHAIN="${MIRI_TOOLCHAIN:-nightly-2026-08-01}"
MIRI_SEEDS="${MIRI_SEEDS:-0..8}"
[ -x "$ALMIDE_BIN" ] || { echo "::error::miri-fan-gate: $ALMIDE_BIN is not executable (cargo build --release)"; exit 2; }
cargo "+$MIRI_TOOLCHAIN" miri --version >/dev/null 2>&1 || { echo "::error::miri-fan-gate: no miri on $MIRI_TOOLCHAIN"; exit 2; }

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
MIRI_PREEMPTION_RATES="${MIRI_PREEMPTION_RATES:-0.01 0.2}"

CHURN='fn churn(x: Int, k: Int) -> Int = {
  var acc = x
  var i = 0
  while i < k {
    acc = (acc * 31 + i) % 1000003
    i = i + 1
  }
  acc
}
'

mkdir -p "$WORK/gate" "$WORK/par_filter" "$WORK/fold"
{ echo "$CHURN"; cat <<'EOF'; } > "$WORK/gate/main.almd"
effect fn inner(x: Int) -> Int = {
  let ys = fan.map(list.range(0, 4), (y) => ok(churn(x + y, 20)))!
  list.fold(ys, 0, (a, b) => a + b)
}

effect fn main() -> Unit = {
  let xs = fan.map(list.range(0, 16), (x) => ok(churn(x, 40)))!
  println("flat=" + int.to_string(list.fold(xs, 0, (a, b) => a + b)))
  let r = fan.map(list.range(0, 8), (x) => if x == 5 then err("bad 5") else ok(churn(x, 10)))
  match r {
    ok(v) => println("unexpected ok " + int.to_string(list.len(v))),
    err(e) => println("err=" + e),
  }
  let (a, b) = fan { inner(1)!, inner(2)! }
  println("nested=" + int.to_string(a + b))
}
EOF
{ echo "$CHURN"; cat <<'EOF'; } > "$WORK/par_filter/main.almd"
effect fn main() -> Unit = {
  let (kept, hit) = fan {
    list.filter(list.range(0, 16), (x) => churn(x, 30) % 2 == 0),
    list.any(list.range(0, 16), (x) => churn(x, 20) % 7 == 3),
  }
  println("kept=" + int.to_string(list.len(kept)) + " any=" + (if hit then "yes" else "no"))
}
EOF
for form in block map; do
  case $form in
    block) inner='  let (a, b) = fan { list.filter(list.range(0, 12), (y) => churn(x + y, 20) % 2 == 0), list.filter(list.range(0, 12), (y) => y > x) }
  list.len(a) + list.len(b)' ;;
    map) inner='  let ys = fan.map(list.range(0, 12), (y) => ok(churn(x + y, 20))) ?? []
  list.len(ys)' ;;
  esac
  mkdir -p "$WORK/min_bounded_$form"
  { echo "$CHURN"; printf 'fn inner(x: Int) -> Int = {\n%s\n}\n\n' "$inner"; cat <<'EOF'; } > "$WORK/min_bounded_$form/main.almd"
effect fn main() -> Unit = {
  let w = fan.min(compute.ms(50)) { inner(1), inner(2) } ?? -1
  let r = fan.bounded(compute.ms(50)) { inner(3) } ?? -1
  println("min=" + int.to_string(w) + " bounded=" + int.to_string(r))
}
EOF
  if (cd "$WORK/min_bounded_$form" && "$ALMIDE_BIN" check main.almd) >"$WORK/min_bounded_$form/check.log" 2>&1 \
    || ! grep -q 'can only be used inside an effect fn' "$WORK/min_bounded_$form/check.log"; then
    echo "::error::miri-fan-gate: a fan offer ($form form) inside a fan.min / fan.bounded body is no longer refused (\"can only be used inside an effect fn\") — those shapes may reach the fan gate and must join the Miri programs"
    cat "$WORK/min_bounded_$form/check.log"
    exit 1
  fi
  echo "min_bounded ($form): refused, \"$(grep -m1 -o '[^:]*can only be used inside an effect fn' "$WORK/min_bounded_$form/check.log")\" — fan.min / fan.bounded start no thread"
done
cat > "$WORK/fold/main.almd" <<'EOF'
import fs

effect fn main() -> Unit = {
  let parts = fs.fold_lines_chunked("fold.txt", 4, 0, (acc, line) => acc + string.len(line))!
  println("parts=" + int.to_string(list.len(parts)) + " total=" + int.to_string(list.fold(parts, 0, (a, b) => a + b)))
}
EOF

declare -A NEEDS=(
  [gate]='almide_rt_fan_map_par(|fn almide_fan_deal|fn almide_fan_steal'
  [par_filter]='almide_rt_list_par_filter(|almide_rt_list_par_any(|fn almide_fan_deal'
  [fold]='almide_rt_fs_fold_lines_chunked_str_lent(|fn almide_fan_spawn'
)
declare -A CONTROL=([gate]=wait [par_filter]=wait [fold]=race)
SHAPES="${MIRI_SHAPES:-gate par_filter fold}"

miri() {
  (cd "$1" && ALMIDE_FAN_COST_OFF=1 \
    MIRIFLAGS="-Zmiri-disable-isolation -Zmiri-num-cpus=4 -Zmiri-ignore-leaks -Zmiri-many-seeds=$MIRI_SEEDS -Zmiri-preemption-rate=$2" \
    cargo "+$MIRI_TOOLCHAIN" miri run -q </dev/null >"$1/out" 2>"$1/err")
}

break_crate() {
  python3 - "$1" "$2" <<'EOF'
import sys
p, kind = sys.argv[1], sys.argv[2]
s = open(p).read()
if kind == "wait":
    anchor = "            if gate.inside.load(Ordering::SeqCst) == 0 {\n                return true;"
    repl = "            if true {\n                return true;"
else:
    anchor = "almide_stack_guard_register();\n                    ranges.iter()"
    repl = "{ static mut ALMIDE_MIRI_RACE: u64 = 0; unsafe { *(&raw mut ALMIDE_MIRI_RACE) += 1; } }\n                    almide_stack_guard_register();\n                    ranges.iter()"
if s.count(anchor) != 1:
    sys.exit(1)
open(p, "w").write(s.replace(anchor, repl))
EOF
}

for shape in $SHAPES; do
  d="$WORK/$shape/crate"
  mkdir -p "$d"
  (cd "$WORK/$shape" && ALMIDE_NO_RTLIB=1 ALMIDE_RUN_PROJECT_DIR="$d" "$ALMIDE_BIN" build main.almd -o "$d/bin") >"$WORK/$shape/build.log" 2>&1 \
    || { echo "::error::miri-fan-gate: the $shape program does not build"; cat "$WORK/$shape/build.log"; exit 1; }
  [ "$shape" = fold ] && for i in $(seq 0 39); do echo "line $i"; done > "$d/fold.txt"
  IFS='|' read -r -a syms <<<"${NEEDS[$shape]}"
  for sym in "${syms[@]}"; do
    grep -qF "$sym" "$d/src/main.rs" || { echo "::error::miri-fan-gate: the $shape crate has no \`$sym\` — the program no longer reaches the path this shape judges"; exit 1; }
  done
  expected="$(cd "$d" && ALMIDE_FAN_COST_OFF=1 ./bin | sort -u)"
  [ -n "$expected" ] || { echo "::error::miri-fan-gate: the native $shape run printed nothing"; exit 1; }

  c="$WORK/$shape/control"
  mkdir -p "$c"
  cp -R "$d/Cargo.toml" "$d/src" "$c/"
  [ -f "$d/Cargo.lock" ] && cp "$d/Cargo.lock" "$c/"
  [ -f "$d/fold.txt" ] && cp "$d/fold.txt" "$c/"
  break_crate "$c/src/main.rs" "${CONTROL[$shape]}" \
    || { echo "::error::miri-fan-gate: the $shape control's anchor (${CONTROL[$shape]}) is gone from the generated crate — update the control"; exit 1; }
  miri "$c" 0.01
  if ! grep -q 'Undefined Behavior' "$c/err"; then
    echo "::error::miri-fan-gate: the $shape control (${CONTROL[$shape]}) came back without UB — Miri did not see this shape cross threads, so the run below would prove nothing"
    hew "$c/err" --tail 20
    exit 1
  fi
  echo "control $shape (${CONTROL[$shape]}): UB under Miri, as it must be — $(grep -m1 -o 'Undefined Behavior: [^`]*' "$c/err" | head -c 120)"

  for rate in $MIRI_PREEMPTION_RATES; do
    miri "$d" "$rate"
    code=$?
    if grep -q 'Undefined Behavior' "$d/err"; then
      echo "::error::miri-fan-gate: undefined behaviour in the $shape shape (preemption rate $rate)"
      sed -n '/Undefined Behavior/,/^$/p' "$d/err" | head -30
      exit 1
    fi
    if [ "$code" != 0 ]; then
      echo "::error::miri-fan-gate: Miri exited $code on the $shape shape (preemption rate $rate)"
      hew grep '^error' "$d/err" | head -10
      exit 1
    fi
    got="$(sort -u "$d/out")"
    if [ "$got" != "$expected" ]; then
      echo "::error::miri-fan-gate: the $shape output under Miri (preemption rate $rate) differs from the native run"
      diff <(echo "$expected") <(echo "$got")
      exit 1
    fi
    echo "miri-fan-gate: $shape, seeds $MIRI_SEEDS, preemption rate $rate, four CPUs — no undefined behaviour, output as native"
  done
done
