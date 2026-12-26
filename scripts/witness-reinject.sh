#!/usr/bin/env bash
set -uo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."
ROOT="$PWD"
PROP="${1:-}"
case "$PROP" in
  bounds) ISSUE=4005 ;;
  init) ISSUE=4013 ;;
  fields) ISSUE=4279 ;;
  native) ISSUE=4006 ;;
  native-calls) ISSUE=4006 ;;
  native-bounds) ISSUE=4006 ;;
  anchors) ISSUE=4011 ;;
  rc) ISSUE=4277 ;;
  *) echo "usage: scripts/witness-reinject.sh <bounds|init|fields|native|native-calls|native-bounds|anchors|rc> [name ...]" >&2; exit 2 ;;
esac
shift
DIR="$ROOT/proofs/fixtures/$PROP-witness/reinject"
TARGET="${REINJECT_TARGET_DIR:-$ROOT/target/witness-reinject}"

if [ "$#" -gt 0 ]; then names=("$@"); else
  names=(); for p in "$DIR"/*.patch; do names+=("$(basename "$p" .patch)"); done
fi
[ "${#names[@]}" -gt 0 ] || { echo "$PROP-reinject: no patches in $DIR" >&2; exit 1; }

wt=$(mktemp -d)
trap 'git -C "$ROOT" worktree remove --force "$wt" >/dev/null 2>&1; rm -rf "$wt"' EXIT
git -C "$ROOT" worktree add --detach -q "$wt" HEAD || exit 2

if [ "$PROP" = native ] || [ "$PROP" = native-calls ] || [ "$PROP" = native-bounds ]; then
  build() { (cd "$wt" && CARGO_TARGET_DIR="$TARGET" cargo build -q -p almide-mir --example emit_native_bundle && CARGO_TARGET_DIR="$TARGET" cargo build -q -p almide-verify); }
elif [ "$PROP" = anchors ] || [ "$PROP" = rc ]; then
  build() { (cd "$wt" && CARGO_TARGET_DIR="$TARGET" cargo build -q -p almide-wasm --example emit_structural_bundle && CARGO_TARGET_DIR="$TARGET" cargo build -q -p almide-verify -p almide-anchor-check); }
else
  build() { (cd "$wt" && CARGO_TARGET_DIR="$TARGET" cargo build -q -p almide-wasm --example emit_structural_bundle && CARGO_TARGET_DIR="$TARGET" cargo build -q -p almide-verify); }
fi
main_witness() {
  python3 -c '
import sys
b = open(sys.argv[1], "rb").read()
i = b.index(b"\n") + 1
while i < len(b):
    j = b.index(b"\n", i)
    line = b[i:j].decode()
    i = j + 1
    if line.startswith("witness "):
        _, prop, n, fn = line.split(" ", 3)
        want = {"native-calls": ("native-calls", "program"), "bounds": ("bounds", "main")}.get(sys.argv[2] if len(sys.argv) > 2 else "", ("ownership", sys.argv[3] if len(sys.argv) > 3 else "main"))
        if (prop, fn) == want:
            sys.stdout.write(b[i:i + int(n)].decode())
        i += int(n) + 1
' "$@"
}
verdict() {
  if [ "$PROP" = native-bounds ]; then
    if ! "$TARGET/debug/examples/emit_native_bundle" "$DIR/$1.almd" "$wt/native.rs" > "$wt/native.bundle" 2> "$wt/producer.err"; then
      echo "producer-failed"; return
    fi
    main_witness "$wt/native.bundle" bounds > "$wt/witness.w"
    "$TARGET/debug/almide-verify" bounds "$wt/witness.w" > /dev/null 2>&1
    echo "$?"
    return
  fi
  if [ "$PROP" = native-calls ]; then
    if ! "$TARGET/debug/examples/emit_native_bundle" "$DIR/$1.almd" "$wt/native.rs" > "$wt/native.bundle" 2> "$wt/producer.err"; then
      echo "producer-failed"; return
    fi
    main_witness "$wt/native.bundle" native-calls > "$wt/witness.w"
    "$TARGET/debug/almide-verify" native-calls "$wt/witness.w" > /dev/null 2>&1
    echo "$?"
    return
  fi
  if [ "$PROP" = native ]; then
    if ! "$TARGET/debug/examples/emit_native_bundle" "$DIR/$1.almd" "$wt/native.rs" > "$wt/native.bundle" 2> "$wt/producer.err"; then
      echo "producer-failed"; return
    fi
    main_witness "$wt/native.bundle" ownership "$(cat "$DIR/$1.fn" 2>/dev/null || echo main)" > "$wt/witness.w"
    "$TARGET/debug/almide-verify" ownership "$wt/witness.w" > /dev/null 2>&1
    echo "$?"
    return
  fi
  if [ "$PROP" = rc ]; then
    if ! "$TARGET/debug/examples/emit_structural_bundle" "$DIR/$1.almd" --anchors "$wt/a.anchors" > "$wt/a.bundle" 2> "$wt/producer.err"; then
      echo "producer-failed"; return
    fi
    "$TARGET/debug/almide-verify" bundle "$wt/a.bundle" > "$wt/verify.out" 2>&1
    case $? in
      0|3) ;;
      *)
        if [ -f "$DIR/$1.sig" ] && grep -E '^REJECT +rc-sig ' "$wt/verify.out" > "$wt/witness.w"; then
          echo 1; return
        fi
        if [ -f "$DIR/$1.own" ] && grep -E '^REJECT +ownership ' "$wt/verify.out" > "$wt/witness.w"; then
          echo 1; return
        fi
        echo "bundle-rejected"; return ;;
    esac
    "$TARGET/debug/almide-anchor-check" "$wt/a.anchors.wasm" "$wt/a.bundle" "$wt/a.anchors" > "$wt/witness.w" 2>&1
    echo "$?"
    return
  fi
  if [ "$PROP" = anchors ]; then
    if ! "$TARGET/debug/examples/emit_structural_bundle" "$DIR/$1.almd" --anchors "$wt/a.anchors" > "$wt/a.bundle" 2> "$wt/producer.err"; then
      echo "producer-failed"; return
    fi
    for p in bounds init fields; do
      "$TARGET/debug/examples/emit_structural_bundle" "$DIR/$1.almd" --only "$p" '(program)' > "$wt/$p.w" 2>/dev/null || { echo "producer-failed"; return; }
      "$TARGET/debug/almide-verify" "$p" "$wt/$p.w" > /dev/null 2>&1 || { echo "$p-witness-rejected"; return; }
    done
    "$TARGET/debug/almide-anchor-check" "$wt/a.anchors.wasm" "$wt/a.bundle" "$wt/a.anchors" > "$wt/witness.w" 2>&1
    echo "$?"
    return
  fi
  if ! "$TARGET/debug/examples/emit_structural_bundle" "$DIR/$1.almd" --only "$PROP" '(program)' > "$wt/witness.w" 2> "$wt/producer.err"; then
    echo "producer-failed"; return
  fi
  "$TARGET/debug/almide-verify" "$PROP" "$wt/witness.w" > /dev/null 2>&1
  echo "$?"
}

build || { echo "FAIL: the unpatched tree does not build"; exit 2; }
fail=0
for name in "${names[@]}"; do
  v=$(verdict "$name")
  cp "$wt/witness.w" "$wt/control.w" 2>/dev/null
  if [ "$v" != 0 ]; then
    echo "FAIL $name: CONTROL — unpatched, the $PROP witness is not accepted (verdict $v): $(head -c 200 "$wt/witness.w" 2>/dev/null) $(head -3 "$wt/producer.err")"
    fail=1; continue
  fi
  git -C "$wt" checkout -q -- .
  if ! git -C "$wt" apply "$DIR/$name.patch"; then
    echo "FAIL $name: the patch no longer applies — regenerate it from the current emitter"; fail=1; continue
  fi
  if ! build; then
    echo "FAIL $name: the re-injected emitter does not build"; fail=1; git -C "$wt" checkout -q -- .; continue
  fi
  v=$(verdict "$name")
  if [ "$PROP" = rc ] && [ -f "$DIR/$name.count" ]; then
    read -r cls delta < "$DIR/$name.count"
    got=$(python3 -c '
import re, sys
keys = ["rebind", "judge", "signed"]
def counts(p):
    t = open(p).read()
    m = re.search(r"(\d+) rebind\(s\) with no instruction, (\d+) judge\(s\) with no rebind, (\d+) signed", t)
    return dict(zip(keys, map(int, m.groups()))) if m else None
a, b = counts(sys.argv[1]), counts(sys.argv[2])
if a is None or b is None:
    print("no-rc-ok"); sys.exit()
d = {k: b[k] - a[k] for k in keys}
want = dict.fromkeys(keys, 0); want[sys.argv[3]] = int(sys.argv[4])
print("ok" if d == want else "moved " + " ".join(f"{k}{v:+d}" for k, v in d.items() if v))
' "$wt/control.w" "$wt/witness.w" "$cls" "$delta")
    if [ "$v" = 0 ] && [ "$got" = ok ]; then
      echo "ok   $name: control accepted; re-injected, still accepted with $cls $delta and every other count unchanged"
    else
      echo "FAIL $name: a count drill wants acceptance with $cls $delta only (verdict $v, $got): $(head -c 200 "$wt/witness.w")"
      fail=1
    fi
    git -C "$wt" checkout -q -- .
    build >/dev/null 2>&1
    continue
  fi
  pinned="$ROOT/proofs/poisoned-certs/$PROP/$ISSUE-$name.cert"
  [ "$PROP" = anchors ] && pinned="$ROOT/proofs/fixtures/anchors-witness/reinject/$name.reject"
  [ "$PROP" = rc ] && pinned="$ROOT/proofs/fixtures/rc-witness/reinject/$name.reject"
  if [ "$v" = 1 ] && [ "${REINJECT_UPDATE:-0}" = 1 ]; then cp "$wt/witness.w" "$pinned"; fi
  if [ "$v" = 1 ] && ! cmp -s "$wt/witness.w" "$pinned"; then
    echo "FAIL $name: rejected, but the witness is not the pinned poisoned certificate ${pinned#"$ROOT"/} (REINJECT_UPDATE=1 rewrites it): $(head -c 200 "$wt/witness.w")"
    fail=1
  elif [ "$v" = 1 ]; then
    echo "ok   $name: control accepted (exit 0); re-injected, rejected (exit 1), pinned: $(head -c 120 "$wt/witness.w")"
  else
    echo "FAIL $name: with the bug re-injected the $PROP witness was not rejected (verdict $v): $(head -c 200 "$wt/witness.w")"
    fail=1
  fi
  git -C "$wt" checkout -q -- .
  build >/dev/null 2>&1
done
[ "$fail" -eq 0 ] && echo "$PROP-reinject: every re-injected bug is rejected by the $PROP witness's checker"
exit "$fail"
