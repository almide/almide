#!/usr/bin/env bash
set -uo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.." || exit 2
root="$(pwd)"
require_pwsh=0
[ "${1:-}" = "--require-pwsh" ] && require_pwsh=1

tmp="$(mktemp -d)"; trap 'rm -rf "$tmp"' EXIT
fail=0
bad() { echo "FAIL: $*" >&2; fail=1; }

case "$(uname -s)" in Darwin) os=macos ;; Linux) os=linux ;; *) echo "unsupported host" >&2; exit 2 ;; esac
case "$(uname -m)" in x86_64|amd64) arch=x86_64 ;; aarch64|arm64) arch=aarch64 ;; *) echo "unsupported arch" >&2; exit 2 ;; esac

rel="$tmp/release"; mkdir -p "$rel/stage/almide-$os-$arch"
printf '#!/bin/sh\necho "almide 0.0.0 (stub)"\n' > "$rel/stage/almide-$os-$arch/almide"
printf '#!/bin/sh\necho "almide-verify 0.0.0 (stub)"\n' > "$rel/stage/almide-$os-$arch/almide-verify"
chmod +x "$rel/stage/almide-$os-$arch/almide" "$rel/stage/almide-$os-$arch/almide-verify"
(cd "$rel/stage" && tar czf "$rel/almide-$os-$arch.tar.gz" "almide-$os-$arch")
mkdir -p "$rel/stage/almide-windows-x86_64"
printf 'stub\n' > "$rel/stage/almide-windows-x86_64/almide.exe"
printf 'stub\n' > "$rel/stage/almide-windows-x86_64/almide-verify.exe"
sha() { if command -v sha256sum >/dev/null; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi; }

tools="$tmp/tools"; mkdir -p "$tools"
for t in sh uname mktemp rm awk cut tr tar gzip mkdir cp chmod basename cat sha256sum shasum dirname env unzip python3; do
  p="$(command -v "$t" 2>/dev/null)" && ln -s "$p" "$tools/$t"
done
cat > "$tools/curl" <<EOF
#!/bin/sh
# Serves https://…/<name> from $rel; honours -o.
out=""; url=""
while [ \$# -gt 0 ]; do
  case "\$1" in -o) out="\$2"; shift ;; https://*) url="\$1" ;; esac
  shift
done
src="$rel/\${url##*/}"
[ -f "\$src" ] || exit 22
if [ -n "\$out" ]; then cp "\$src" "\$out"; else cat "\$src"; fi
EOF
chmod +x "$tools/curl"

# The attestations API reply: two bundles, pretty-printed as the API sends it,
# with braces, escaped quotes and a "bundle" key inside strings.
attestation() {
  cat <<'EOF'
{
  "attestations": [
    {
      "bundle_url": "https://example.invalid/{a}",
      "bundle": {
        "note": "a } brace, a \"bundle\": { and a \\",
        "nested": { "n": [1, 2] }
      },
      "initiator": "user"
    },
    { "bundle": { "second": true } }
  ]
}
EOF
}

# The verifier the installers fetch, at the name each platform asks for. `pass`
# accepts only a call that names the repository and hands it both bundles whole.
gh_version="$(sed -n 's/^GH_VERSION="\(.*\)"$/\1/p' tools/install.sh)"
/usr/bin/grep -qF "\$GhVersion = \"$gh_version\"" tools/install.ps1 || bad "install.sh and install.ps1 pin different GitHub CLI versions"
case "$os-$arch" in
  macos-x86_64) gh_name="gh_${gh_version}_macOS_amd64" ;; macos-aarch64) gh_name="gh_${gh_version}_macOS_arm64" ;;
  linux-x86_64) gh_name="gh_${gh_version}_linux_amd64" ;; linux-aarch64) gh_name="gh_${gh_version}_linux_arm64" ;;
esac
write_gh() {
  local d="$tmp/gh-stage"; rm -rf "$d"; mkdir -p "$d/$gh_name/bin" "$d/bin"
  if [ "$1" = fail ]; then
    printf '#!/bin/sh\necho "verification failed" >&2\nexit 1\n' > "$d/bin/gh.exe"
  else
    cat > "$d/bin/gh.exe" <<'EOF'
#!/bin/sh
[ -z "${GH_TOKEN:-}" ] || { echo "the user's token leaked in" >&2; exit 1; }
[ "$1 $2 $4 $5 $6" = "attestation verify -R almide/almide --bundle" ] && [ -f "$3" ] || { echo "bad call: $*" >&2; exit 1; }
python3 - "$7" <<'CHECK'
import json, sys
got = [json.loads(line) for line in open(sys.argv[1])]
want = [{"note": 'a } brace, a "bundle": { and a \\', "nested": {"n": [1, 2]}}, {"second": True}]
sys.exit(0 if got == want else "bad bundle: %r" % got)
CHECK
EOF
  fi
  chmod +x "$d/bin/gh.exe"; cp "$d/bin/gh.exe" "$d/$gh_name/bin/gh"
  rm -f "$rel"/gh_*
  if [ "$os" = macos ]; then (cd "$d" && zip -qr "$rel/$gh_name.zip" "$gh_name"); gh_file="$rel/$gh_name.zip"
  else (cd "$d" && tar czf "$rel/$gh_name.tar.gz" "$gh_name"); gh_file="$rel/$gh_name.tar.gz"; fi
  gh_zip="$rel/gh_${gh_version}_windows_amd64.zip"; (cd "$d" && zip -qr "$gh_zip" bin)
}

# The installer under test. The stub verifier is not the pinned one, so every
# case but `unpinned` runs a copy whose pin is the stub's digest.
installer() {
  local src="$root/tools/$1" gh="$2" out="$tmp/under-test-$1"
  if [ "$gh" = unpinned ]; then cp "$src" "$out"
  elif [ "$1" = install.sh ]; then sed "s/^GH_SHA256_${os}_${arch}=.*/GH_SHA256_${os}_${arch}=\"$(sha "$gh_file")\"/" "$src" > "$out"
  else sed "s/^\\\$GhSha256 = .*/\$GhSha256 = \"$(sha "$gh_zip")\"/" "$src" > "$out"; fi
  echo "$out"
}

write_checksums() {
  local a="almide-$os-$arch.tar.gz" z="almide-windows-x86_64.zip" h hz
  rm -f "$rel"/sha256:*
  h="$(sha "$rel/$a")"
  [ "$2" = none ] || attestation > "$rel/sha256:$h"
  hz="$( [ -f "$rel/$z" ] && sha "$rel/$z" || printf '%064d' 1)"
  [ "$2" = none ] || attestation > "$rel/sha256:$hz"
  if [ "$1" = bad ]; then h="$(printf '%064d' 0)"; hz="$h"; fi
  { echo "$h  $a"; echo "$hz  $z"; } > "$rel/almide-checksums.sha256"
}

run_sh() {
  local label="$1" gh="$2" sums="$3" expect="$4" want="$5"; shift 5
  local dest="$tmp/dest-sh-$label"; rm -rf "$dest"
  write_gh "$gh"; write_checksums "$sums" "$gh"
  local out rc script; script="$(installer install.sh "$gh")"
  out="$(cd "$tmp" && env -i HOME="$tmp" PATH="$tools" GH_TOKEN=leak ALMIDE_INSTALL="$dest" sh "$script" "$@" 2>&1)"; rc=$?
  case "$expect" in
    installed) { [ "$rc" = 0 ] && [ -x "$dest/almide" ]; } || bad "install.sh [$label]: expected an install, got exit $rc"$'\n'"$out" ;;
    refused)   { [ "$rc" != 0 ] && [ ! -e "$dest/almide" ]; } || bad "install.sh [$label]: expected a refusal, got exit $rc"$'\n'"$out" ;;
  esac
  /usr/bin/grep -qF -- "$want" <<< "$out" || bad "install.sh [$label]: the output does not say '$want'"$'\n'"$out"
  echo "install.sh [$label]: exit $rc ($expect)"
}

run_sh verifies       pass     good installed "Verifying the release attestation"
run_sh forged         fail     good refused   "did not verify"
run_sh no-attestation none     good refused   "could not fetch the release attestation"
run_sh wrong-verifier unpinned good refused   "does not match its pinned checksum"
run_sh bad-checksum   pass     bad  refused   "checksum mismatch"
run_sh skip           none     good installed "--skip-attestation: installing without verifying"  --skip-attestation

if command -v pwsh >/dev/null 2>&1; then
  pw="$(command -v pwsh)"
  (cd "$rel/stage" && "$pw" -NoProfile -Command "Compress-Archive -Path almide-windows-x86_64 -DestinationPath '$rel/almide-windows-x86_64.zip' -Force" >/dev/null)
  run_ps1() {
    local label="$1" gh="$2" sums="$3" expect="$4" want="$5"; shift 5
    local dest="$tmp/dest-ps1-$label"; rm -rf "$dest"
    write_gh "$gh"; write_checksums "$sums" "$gh"
    local stub="$tmp/stub-$label.ps1"
    {
      echo "function Invoke-WebRequest { param([string]\$Uri, [string]\$OutFile, [switch]\$UseBasicParsing)"
      echo "  \$src = Join-Path '$rel' ([System.IO.Path]::GetFileName(\$Uri)); if (-not (Test-Path \$src)) { throw 'not found' }"
      echo "  Copy-Item \$src (\$OutFile -replace '\\\\','/') }"
      echo "\$env:PATH = '$tools'; \$env:GH_TOKEN = 'leak'"
      echo "\$env:ALMIDE_INSTALL = '$dest'"
      echo "& '$(installer install.ps1 "$gh")' $*"
      echo "exit \$LASTEXITCODE"
    } > "$stub"
    local out rc
    out="$("$pw" -NoProfile -NonInteractive -File "$stub" 2>&1)"; rc=$?
    case "$expect" in
      installed) /usr/bin/grep -qF "Installed almide to" <<< "$out" && ls "$dest" 2>/dev/null | /usr/bin/grep -q 'almide.exe' \
                   || bad "install.ps1 [$label]: expected an install, got exit $rc"$'\n'"$out" ;;
      refused)   { [ "$rc" != 0 ] && ! ls "$dest" 2>/dev/null | /usr/bin/grep -q 'almide.exe'; } \
                   || bad "install.ps1 [$label]: expected a refusal, got exit $rc"$'\n'"$out" ;;
    esac
    /usr/bin/grep -qF -- "$want" <<< "$out" || bad "install.ps1 [$label]: the output does not say '$want'"$'\n'"$out"
    echo "install.ps1 [$label]: exit $rc ($expect)"
  }
  run_ps1 verifies       pass     good installed "Verifying the release attestation"
  run_ps1 forged         fail     good refused   "did not verify"
  run_ps1 no-attestation none     good refused   "could not fetch the release attestation"
  run_ps1 wrong-verifier unpinned good refused   "does not match its pinned checksum"
  run_ps1 bad-checksum   pass     bad  refused   "checksum mismatch"
  run_ps1 skip           none     good installed "--skip-attestation: installing without verifying"  --skip-attestation
elif [ "$require_pwsh" = 1 ]; then
  bad "pwsh not found, and --require-pwsh was given: install.ps1 went unchecked"
else
  echo "note: pwsh not found — install.ps1 not exercised (CI passes --require-pwsh)"
fi

if [ "$fail" = 0 ]; then
  echo "installer-attestation OK: both installers refuse without a verified attestation unless --skip-attestation is given"
fi
exit "$fail"
