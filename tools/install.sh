#!/bin/sh
# Almide installer — downloads a prebuilt binary from GitHub Releases.
#
# Usage:
#   curl --proto '=https' --tlsv1.2 -fsSL https://raw.githubusercontent.com/almide/almide/main/tools/install.sh | sh
#   curl --proto '=https' --tlsv1.2 -fsSL ... | sh -s -- v0.12.3          # specific version
#   curl --proto '=https' --tlsv1.2 -fsSL ... | sh -s -- --skip-attestation  # checksum only
#   ALMIDE_INSTALL=~/bin sh install.sh          # custom install dir
#
# Nothing has to be installed first. The release attestation is verified with
# the official GitHub CLI at a version and sha256 pinned below, fetched into a
# temporary directory and removed afterwards; no GitHub login is needed. If it
# cannot be verified the installer refuses (security row 16).
# `--skip-attestation` installs on the checksum alone, which proves the
# archive is the one the release lists, not who built it.

set -eu

REPO="almide/almide"
INSTALL_DIR="${ALMIDE_INSTALL:-${HOME}/.local/bin}"
VERSION="latest"
SKIP_ATTESTATION=0
for arg in "$@"; do
  case "$arg" in
    --skip-attestation) SKIP_ATTESTATION=1 ;;
    -*) echo "error: unknown option: $arg" >&2; exit 1 ;;
    *) VERSION="$arg" ;;
  esac
done

# The GitHub CLI that verifies the attestation: github.com/cli/cli release
# assets, by digest. Change the version and the four digests together, and the
# same version in install.ps1.
GH_VERSION="2.108.0"
GH_SHA256_macos_x86_64="6cbee34b495083414c5d24539741b1cd0628ac96f8ee1007ca205f1a4a3f50c4"
GH_SHA256_macos_aarch64="1d64e18a3b08c9c22109179b4c7e71efee59851afdcf36a67f0dbedbb77dc509"
GH_SHA256_linux_x86_64="09e70fd99387e52be0194131aafbac111d3404970ccc0a936f77654bba5f691e"
GH_SHA256_linux_aarch64="46bb1b078dc84ce817b6a14dc1eeb3e1d7c7e6c16f61a84b73ed8a2f4466df02"

# --- Detect platform ---

OS="$(uname -s)"
ARCH="$(uname -m)"

case "$OS" in
  Darwin) os="macos" ;;
  Linux)  os="linux" ;;
  *)
    echo "error: unsupported OS: $OS" >&2
    echo "       supported: macOS, Linux" >&2
    echo "       Windows users: use install.ps1 instead" >&2
    exit 1
    ;;
esac

case "$ARCH" in
  x86_64|amd64)   arch="x86_64" ;;
  aarch64|arm64)   arch="aarch64" ;;
  *)
    echo "error: unsupported architecture: $ARCH" >&2
    echo "       supported: x86_64, aarch64" >&2
    exit 1
    ;;
esac

libc=""
if [ "$os" = "linux" ]; then
  if ls /lib/ld-musl-* >/dev/null 2>&1 || ldd --version 2>&1 | grep -qi musl; then
    libc="-musl"
  fi
fi

ARCHIVE="almide-${os}-${arch}${libc}.tar.gz"

# --- Resolve download URLs ---

if [ "$VERSION" = "latest" ]; then
  BASE="https://github.com/${REPO}/releases/latest/download"
else
  BASE="https://github.com/${REPO}/releases/download/${VERSION}"
fi

URL="${BASE}/${ARCHIVE}"
CHECKSUM_URL="${BASE}/almide-checksums.sha256"

# --- Download ---

# Every download (#4181): ignore ~/.curlrc (-q, which must come first), https
# only, a redirect only to https, and TLS 1.2 or newer.
CURL="curl -q --proto =https --proto-redir =https --tlsv1.2 -fsSL"

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

echo "Downloading ${ARCHIVE}..."
if ! $CURL "$URL" -o "${TMP}/${ARCHIVE}"; then
  echo "error: download failed" >&2
  echo "       check that the version exists: https://github.com/${REPO}/releases" >&2
  exit 1
fi

$CURL "$CHECKSUM_URL" -o "${TMP}/checksums.sha256"

# --- Verify checksum ---

echo "Verifying checksum..."
cd "$TMP"
# Match the file-name field exactly (an optional leading `*` is the binary
# marker), never a substring: a `.sig` / `.sbom` line for the same archive
# must not supply the hash (#4127).
EXPECTED="$(awk -v a="$ARCHIVE" '{ n = $2; sub(/^\*/, "", n) } NF == 2 && n == a { print tolower($1); exit }' checksums.sha256)"
if [ -z "$EXPECTED" ]; then
  echo "error: no checksum listed for ${ARCHIVE}" >&2
  exit 1
fi

# Fail closed (#4127): no hash tool means no install. This used to warn and
# install the archive unverified.
if ! command -v sha256sum >/dev/null 2>&1 && ! command -v shasum >/dev/null 2>&1; then
  echo "error: could not verify checksum (sha256sum/shasum not found); refusing to install" >&2
  exit 1
fi
sha256_of() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | cut -d' ' -f1 | tr 'A-F' 'a-f'
  else
    shasum -a 256 "$1" | cut -d' ' -f1 | tr 'A-F' 'a-f'
  fi
}
ACTUAL="$(sha256_of "$ARCHIVE")"

if [ "$EXPECTED" != "$ACTUAL" ]; then
  echo "error: checksum mismatch" >&2
  echo "       expected: $EXPECTED" >&2
  echo "       got:      $ACTUAL" >&2
  exit 1
fi

# --- Verify origin ---
# The checksum came from the same place as the archive: integrity, not origin
# (#4127). Every release asset carries a Sigstore attestation (#1534). Fail
# closed (security row 16): whatever stops the verification stops the install,
# unless the command line says `--skip-attestation`.

refuse_origin() {
  echo "error: $1; refusing to install" >&2
  echo "       --skip-attestation (sh -s -- --skip-attestation) installs on the checksum alone" >&2
  exit 1
}

# Prints each `"bundle": {…}` object of the attestations API reply on its own
# line. Splitting on the quote alternates text outside and inside JSON strings,
# so a brace or a key name inside a string is never read as structure.
extract_bundles() {
  awk '
    BEGIN { RS = "\"" }
    !in_string {
      text = $0
      gsub(/[ \t\r\n]/, "", text)
      if (!depth && key == "bundle" && text ~ /^:\{/) { text = substr(text, 2); taking = 1 }
      if (taking) {
        for (i = 1; i <= length(text); i++) {
          c = substr(text, i, 1)
          printf "%s", c
          if (c == "{") depth++
          if (c == "}" && --depth == 0) { printf "\n"; taking = 0; break }
        }
      }
      if (taking) printf "\""
      key = ""; in_string = 1
      next
    }
    {
      text = $0; slashes = 0
      while (text ~ /\\$/) { slashes++; text = substr(text, 1, length(text) - 1) }
      key = key $0
      if (taking) printf "%s\"", $0
      if (slashes % 2) key = key "\""; else in_string = 0
    }
  ' "$1"
}

verify_origin() {
  $CURL "https://api.github.com/repos/${REPO}/attestations/sha256:${ACTUAL}" -o attestations.json \
    || refuse_origin "could not fetch the release attestation"
  extract_bundles attestations.json > bundle.jsonl
  [ -s bundle.jsonl ] || refuse_origin "the release has no attestation for ${ARCHIVE}"

  case "${os}-${arch}" in
    macos-x86_64)  gh_name="gh_${GH_VERSION}_macOS_amd64"; gh_ext="zip";    gh_sha="$GH_SHA256_macos_x86_64" ;;
    macos-aarch64) gh_name="gh_${GH_VERSION}_macOS_arm64"; gh_ext="zip";    gh_sha="$GH_SHA256_macos_aarch64" ;;
    linux-x86_64)  gh_name="gh_${GH_VERSION}_linux_amd64"; gh_ext="tar.gz"; gh_sha="$GH_SHA256_linux_x86_64" ;;
    linux-aarch64) gh_name="gh_${GH_VERSION}_linux_arm64"; gh_ext="tar.gz"; gh_sha="$GH_SHA256_linux_aarch64" ;;
  esac
  $CURL "https://github.com/cli/cli/releases/download/v${GH_VERSION}/${gh_name}.${gh_ext}" -o "gh.${gh_ext}" \
    || refuse_origin "could not fetch the verifier (GitHub CLI ${GH_VERSION})"
  [ "$(sha256_of "gh.${gh_ext}")" = "$gh_sha" ] \
    || refuse_origin "the verifier (GitHub CLI ${GH_VERSION}) does not match its pinned checksum"
  if [ "$gh_ext" = "zip" ]; then
    unzip -q "gh.zip" || refuse_origin "could not unpack the verifier"
  else
    tar xzf "gh.tar.gz" || refuse_origin "could not unpack the verifier"
  fi

  # The user's own `gh` settings and token play no part: the bundle is public.
  if ! env -u GH_TOKEN -u GITHUB_TOKEN -u GH_HOST GH_CONFIG_DIR="${TMP}/gh-config" GH_NO_UPDATE_NOTIFIER=1 \
      "./${gh_name}/bin/gh" attestation verify "$ARCHIVE" -R "$REPO" --bundle bundle.jsonl >/dev/null; then
    refuse_origin "the release attestation did not verify"
  fi
}

if [ "$SKIP_ATTESTATION" = 1 ]; then
  echo "warning: --skip-attestation: installing without verifying the release attestation (the checksum proves integrity, not origin)" >&2
else
  echo "Verifying the release attestation..."
  verify_origin
fi

# --- Install ---

tar xzf "$ARCHIVE"
mkdir -p "$INSTALL_DIR"
cp "almide-${os}-${arch}${libc}/almide" "${INSTALL_DIR}/almide"
chmod +x "${INSTALL_DIR}/almide"

# The independent certificate verifier (#2152) goes NEXT TO almide:
# `almide verify` execs it from there and has no built-in fallback. Archives
# older than the verifier do not carry it; say so instead of failing.
if [ -f "almide-${os}-${arch}${libc}/almide-verify" ]; then
  cp "almide-${os}-${arch}${libc}/almide-verify" "${INSTALL_DIR}/almide-verify"
  chmod +x "${INSTALL_DIR}/almide-verify"
else
  echo "note: this release predates almide-verify; \`almide verify\` will report it missing" >&2
fi

echo ""
echo "Installed almide to ${INSTALL_DIR}/almide"
"${INSTALL_DIR}/almide" --version
if [ -x "${INSTALL_DIR}/almide-verify" ]; then
  "${INSTALL_DIR}/almide-verify" --version
fi

# --- PATH check ---

case ":${PATH}:" in
  *":${INSTALL_DIR}:"*) ;;
  *)
    echo ""
    SHELL_NAME="$(basename "${SHELL:-/bin/sh}")"
    case "$SHELL_NAME" in
      zsh)  RC="~/.zshrc" ;;
      bash) RC="~/.bashrc" ;;
      fish) RC="~/.config/fish/config.fish" ;;
      *)    RC="your shell config" ;;
    esac
    echo "To add almide to your PATH, add this to ${RC}:"
    echo ""
    if [ "$SHELL_NAME" = "fish" ]; then
      echo "  set -gx PATH \"${INSTALL_DIR}\" \$PATH"
    else
      echo "  export PATH=\"${INSTALL_DIR}:\$PATH\""
    fi
    echo ""
    ;;
esac
