#!/usr/bin/env bash
set -uo pipefail
bin="${1:?usage: check-release-switch-lock.sh <almide binary>}"
[ -x "$bin" ] || { echo "::error::not executable: $bin" >&2; exit 2; }
bin="$(cd "$(dirname "$bin")" && pwd)/$(basename "$bin")"

ver="$("$bin" --version 2>&1)"
case "$ver" in
  *"(release"*) ;;
  *) echo "::error::$bin is not a release build (\`--version\`: $ver) — this check needs the release workflow's artifact" >&2; exit 1 ;;
esac

d="$(mktemp -d)"; trap 'rm -rf "$d"' EXIT
mkdir -p "$d/src"
printf '[package]\nname = "pinned"\nalmide = "999.0.0"\n\n[permissions]\nallow = ["IO.stdout"]\n' > "$d/almide.toml"
printf 'effect fn main() -> Unit = {\n  println("pinned")\n}\n' > "$d/src/main.almd"
fail=0

clean_env() { env $(env | sed -n 's/^\(ALMIDE_[A-Z0-9_]*\)=.*/-u \1/p') "$@"; }

out="$(cd "$d" && clean_env "$bin" check src/main.almd 2>&1)"; rc=$?
if [ "$rc" = 0 ]; then echo "::error::the version pin did not hold with no switch at all:"$'\n'"$out" >&2; fail=1; fi

out="$(cd "$d" && clean_env ALMIDE_SKIP_VERSION_CHECK=1 "$bin" check src/main.almd 2>&1)"; rc=$?
if [ "$rc" = 0 ]; then
  echo "::error::a release binary honoured an inherited ALMIDE_SKIP_VERSION_CHECK with no --allow-switch — the lock is not engaged by default:"$'\n'"$out" >&2; fail=1
elif ! grep -qF "ALMIDE_SKIP_VERSION_CHECK is set but IGNORED" <<< "$out"; then
  echo "::error::the inherited switch was refused without the lock's IGNORED line:"$'\n'"$out" >&2; fail=1
fi

out="$(cd "$d" && clean_env ALMIDE_SKIP_VERSION_CHECK=1 "$bin" --allow-switch ALMIDE_SKIP_VERSION_CHECK check src/main.almd 2>&1)"; rc=$?
if [ "$rc" != 0 ]; then echo "::error::control: --allow-switch did not honour the switch, so the refusal above proves nothing:"$'\n'"$out" >&2; fail=1; fi

[ "$fail" = 0 ] && echo "release-switch-lock OK: $ver ignores an inherited build-changing switch by default and honours it only when --allow-switch names it"
exit "$fail"
