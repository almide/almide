#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.." || exit 2

. scripts/lib/readme-targets.sh
readme_fanout "$0" "$@"

README="${README_GEN_TARGET:-${README_TARGETS[0]}}"
ROOT_LINK="$(readme_root_prefix "$README")"
LEDGER="docs/contracts/contracts.toml"
BASELINE="docs/benchmarks/wasm-size.txt"
MODE="${1:-}"

STATS_START="<!-- stats:generated:start — derived from docs/stdlib/*.md, spec/, and docs/contracts/contracts.toml by scripts/gen-readme-stats.sh; DO NOT EDIT between the markers -->"
STATS_END="<!-- stats:generated:end -->"
SIZE_START="<!-- wasm-size:generated:start — rendered from docs/benchmarks/wasm-size.txt by scripts/gen-readme-stats.sh; DO NOT EDIT between the markers -->"
SIZE_END="<!-- wasm-size:generated:end -->"
RT_START="<!-- wasm-runtime:generated:start — rendered from docs/benchmarks/wasm-runtime.txt by scripts/gen-readme-stats.sh; DO NOT EDIT between the markers -->"
RT_END="<!-- wasm-runtime:generated:end -->"
RT_LEDGER="docs/benchmarks/wasm-runtime.txt"
VIC_START="<!-- native-victory:generated:start — rendered from docs/benchmarks/native-victory.txt by scripts/gen-readme-stats.sh; DO NOT EDIT between the markers -->"
VIC_END="<!-- native-victory:generated:end -->"
VIC_LEDGER="docs/benchmarks/native-victory.txt"
. scripts/lib/ledger-counts.sh
[ "$MODE" = "--counts" ] && counts_stamp

[ -f "$README" ] || { echo "::error::$README not found (run from repo root)"; exit 2; }
[ -f "$LEDGER" ] || { echo "::error::$LEDGER not found"; exit 2; }
for m in "$STATS_START" "$STATS_END" "$SIZE_START" "$SIZE_END" "$RT_START" "$RT_END" "$VIC_START" "$VIC_END"; do
  grep -qxF "$m" "$README" || { echo "::error::marker missing from $README: $m"; exit 2; }
done

almide_bin() {
  if [ -n "${ALMIDE_BIN:-}" ]; then echo "$ALMIDE_BIN"; return; fi
  if [ -x target/release/almide ]; then echo "target/release/almide"; return; fi
  command -v almide 2>/dev/null || true
}

measure_leg() {
  local bin="$1" dir out line
  dir="$(mktemp -d)"
  printf 'fn main() -> Unit = {\n  println("Hello, world!")\n}\n' > "$dir/hello.almd"
  out="$("$bin" build "$dir/hello.almd" --target wasm -o "$dir/hello.wasm" 2>&1 || true)"
  rm -rf "$dir"
  line="$(printf '%s\n' "$out" | grep -oE '\(([0-9]+) bytes, structural leg' || true)"
  [ -n "$line" ] || { echo "::error::could not read the Built line from the compiler; output was: $out" >&2; return 1; }
  printf '%s %s\n' "$(printf '%s' "$line" | grep -oE '[0-9]+' | head -1)" structural
}

kv() { grep -E "^$1[[:space:]]*=" "$BASELINE" | head -1 | sed -E 's/^[^=]*=[[:space:]]*//'; }

measure_both() {
  local bin s
  bin="$(almide_bin)"
  [ -n "$bin" ] || { echo "::error::no compiler binary — set ALMIDE_BIN or build target/release/almide"; return 2; }
  s="$(measure_leg "$bin")"
  S_BYTES="${s%% *}"
  BIN_VERSION="$("$bin" --version 2>/dev/null | head -1)"
}

describe_build() {
  local line="$1" num sha tag p
  num="$(printf '%s' "$line" | grep -oE '[0-9]+\.[0-9]+\.[0-9]+' | head -1)"
  case "$line" in
    *"(release"*) printf '%s' "$line"; return 0 ;;
    *"(dev"*) ;;
    *) echo "::error::'$line' names no build provenance (release/dev) — measure with a binary built by this tree's Makefile or the release workflow" >&2; return 1 ;;
  esac
  sha="$(printf '%s' "$line" | grep -oE '\(dev, [0-9a-f]+\)' | grep -oE '[0-9a-f]{7,}' || true)"
  [ -n "$sha" ] || sha="$(git rev-parse --short=9 HEAD)"
  tag="v$num"
  if git rev-parse -q --verify "refs/tags/$tag" >/dev/null; then
    for p in $(git rev-parse "$tag^{commit}") $(git rev-parse "$tag^{commit}^@"); do
      if git merge-base --is-ancestor "$p" "$sha" 2>/dev/null; then
        printf 'the develop build at %s, after the %s release' "$sha" "$tag"; return 0
      fi
    done
    printf 'a develop build at %s that does not contain the %s release' "$sha" "$tag"
  else
    printf 'the develop build at %s, before %s is tagged' "$sha" "$tag"
  fi
}

if [ "$MODE" = "--measure" ]; then
  measure_both
  BUILD_DESC="$(describe_build "$BIN_VERSION")" || exit 2
  if [ -n "${README_RELEASE_BIN:-}" ]; then
    R_VERSION="$("$README_RELEASE_BIN" --version 2>/dev/null | head -1)"
    case "$R_VERSION" in *"(release"*) ;; *) echo "::error::README_RELEASE_BIN is '$R_VERSION', not a release build"; exit 2 ;; esac
    r="$(measure_leg "$README_RELEASE_BIN")"; R_BYTES="${r%% *}"; R_DATE="$(date +%F)"
    R_TAG="${README_RELEASE_TAG:-}"
  else
    R_VERSION="$(kv release_version 2>/dev/null || true)"; R_BYTES="$(kv release_bytes 2>/dev/null || true)"; R_DATE="$(kv release_date 2>/dev/null || true)"
    R_TAG="$(kv release_tag 2>/dev/null || true)"
  fi
  cat > "$BASELINE" <<EOF
# Hello, world wasm size — the SOURCE for docs/benchmarks/README.md's wasm-size block.
# Regenerate: bash scripts/gen-readme-stats.sh --measure
#             (README_RELEASE_BIN=<binary from a release asset> also restamps
#             the released row, README_RELEASE_TAG names its tag when the
#             version line cannot, e.g. an rc; without it the row is carried over)
# Checked:    bash scripts/gen-readme-stats.sh --check rebuilds Hello, world and
#             demands these exact bytes — a changed preamble is re-stamped HERE,
#             never edited by hand on the page. The bytes are machine-independent:
#             the emitters are pure Rust and the structural leg's build artifact is
#             the #1588 WASI form.
# build is derived from the binary's \`almide --version\` line (#2384): a develop
# build is named by its sha and the release it follows, never by the bare
# version number it carries.
version          = $BIN_VERSION
build            = $BUILD_DESC
date             = $(date +%F)
program          = fn main() -> Unit = { println("Hello, world!") }
structural_bytes = $S_BYTES
release_version  = $R_VERSION
release_bytes    = $R_BYTES
release_date     = $R_DATE
EOF
  [ -z "$R_TAG" ] || echo "release_tag      = $R_TAG" >> "$BASELINE"
  echo "wasm-size: baseline restamped in $BASELINE (structural $S_BYTES B, $BUILD_DESC)"
fi

[ -f "$BASELINE" ] || { echo "::error::$BASELINE not found — run: bash scripts/gen-readme-stats.sh --measure"; exit 2; }

thousands() { printf '%s' "$1" | awk '{ n=$1; s=""; while (length(n) > 3) { s="," substr(n, length(n)-2) s; n=substr(n, 1, length(n)-3) } print n s }'; }

stdlib_fns="$(counts_get stdlib_functions)"
stdlib_mods="$(counts_get stdlib_modules)"
test_files="$(counts_get spec_test_files)"
contracts="$(counts_get contracts)"
size_version="$(kv version)"; size_date="$(kv date)"
size_struct="$(thousands "$(kv structural_bytes)")"

stats_body="$(mktemp)"; size_body="$(mktemp)"; rt_body="$(mktemp)"; rendered="$(mktemp)"
trap 'rm -f "$stats_body" "$size_body" "$rt_body" "$rendered"' EXIT

counts_render_stats > "$stats_body"

size_build="$(kv build || true)"
[ -n "$size_build" ] || { echo "::error::$BASELINE has no 'build' line — restamp with: bash scripts/gen-readme-stats.sh --measure"; exit 2; }
rel_version="$(kv release_version || true)"; rel_bytes="$(kv release_bytes || true)"; rel_date="$(kv release_date || true)"
if [ -n "$rel_bytes" ]; then
  rel_tag="$(kv release_tag 2>/dev/null || true)"
  [ -n "$rel_tag" ] || rel_tag="v$(printf '%s' "$rel_version" | grep -oE '[0-9]+\.[0-9]+\.[0-9]+' | head -1)"
  rel_head=" released ${rel_tag} |"; rel_rule="---:|"; rel_cell=" **$(thousands "$rel_bytes") B** |"
  rel_line=" The released column is the compiler from the ${rel_tag} release asset (\`${rel_version}\`, \`gh release download ${rel_tag} -R almide/almide\`), measured ${rel_date}."
else
  rel_head=""; rel_rule=""; rel_cell=""; rel_line=""
fi
cat > "$size_body" <<EOF
| Program (\`almide build --target wasm\`, as shipped) | develop |${rel_head}
|---|---:|${rel_rule}
| Hello, world | **${size_struct} B** |${rel_cell}

The develop column is ${size_build} (\`almide --version\`: \`${size_version}\`), measured ${size_date}; CI rebuilds it on every push and fails if the bytes move without a restamp of \`docs/benchmarks/wasm-size.txt\`.${rel_line} No post-hoc optimizer touches the shipped bytes (\`--wasm-opt\` is opt-in and its output is not the renderer's own module).
EOF

say_version() {
  local num
  num="$(printf '%s' "$1" | grep -oE '[0-9]+\.[0-9]+\.[0-9]+' | head -1)"
  case "$1" in
    *"(dev"*) printf 'a develop build carrying version %s, not the %s release' "$num" "$num" ;;
    *) printf '%s' "$1" ;;
  esac
}

rt_version="$(grep -E '^version' "$RT_LEDGER" | head -1 | sed -E 's/^[^=]*=[[:space:]]*//')"
rt_date="$(grep -E '^date' "$RT_LEDGER" | head -1 | sed -E 's/^[^=]*=[[:space:]]*//')"
rt_machine="$(grep -E '^machine' "$RT_LEDGER" | head -1 | sed -E 's/^[^=]*=[[:space:]]*//')"
{
  echo '| Benchmark (`almide bench`, verify-then-time, min of 2×5 interleaved) | wasm/native, `main` only | cold start (spawn vs compile + instantiate) |'
  echo "|---|---:|---:|"
  grep -E '^[a-z].*\| measured' "$RT_LEDGER" | while IFS='|' read -r n _ _ _ r _ _ cr; do
    printf '| %s | **%s×** | %s× |\n' "$(echo "$n" | xargs)" "$(echo "$r" | xargs | cut -d' ' -f1)" "$(echo "$cr" | xargs | cut -d' ' -f1)"
  done
  walled=$(grep -cE '^[a-z].*\| walled' "$RT_LEDGER" || true)
  oom=$(grep -cE '^[a-z].*\| oom-embedded' "$RT_LEDGER" || true)
  echo
  printf '%s%s%s\n' \
    'Embedded wasm host (Perceus RC in linear memory) against the native binary, same machine, same run. The ratio times the program'"'"'s own `main`, entry to return, on both legs (native in-process, wasm around the host call): process spawn and module compile/instantiate are outside it, and the cold-start column shows them (#2980). Small workloads run at a ledger-fixed size (`args=`) so `main` is long enough to time. Cross-engine ratios do NOT cancel hardware (a 2-core CI runner measures nbody ~10x worse), so the stamped ratio verdict runs on the stamping machine class; CI gates the STATUS taxonomy below and judges the wasm leg by a same-runner A/B against the latest release binary (interleaved, min-of-runs, `ab_band` in the ledger — #2143) (`scripts/check-wasm-runtime-ratio.sh`). Of these rows only fannkuchredux runs its `fan` in parallel: native on threads (#2044), the embedded wasm host on separate instances of the module (#3003, ADR-0011 §D2a; every other wasm host runs it sequentially, byte-identical); binarytrees'"'"' and mandelbrot'"'"'s `fan.map` callbacks run sequentially on both legs (user time equals wall time on both, measured 2026-10-03). The unmeasured corpus cells stay honest instead of estimated: ' \
    "${walled} wall on the wasm build path, ${oom} exhaust the embedded heap (#1729)" \
    ' — each re-measured every gate run, so a cell that starts benching fails the gate until its row is promoted. Ledger: `docs/benchmarks/wasm-runtime.txt` ('"$(say_version "${rt_version}"), ${rt_date}, measured on ${rt_machine}"').' 
} > "$rt_body"

vic_kv() { grep -E "^$1[[:space:]]*=" "$VIC_LEDGER" | head -1 | sed -E 's/^[^=]*=[[:space:]]*//'; }
vic_version="$(vic_kv version)"; vic_binary="$(vic_kv binary)"; vic_date="$(vic_kv date)"
vic_x86="$(vic_kv x86)"; vic_arm="$(vic_kv arm)"; vic_rustc="$(vic_kv rustc)"
for k in vic_version vic_binary vic_date vic_x86 vic_arm vic_rustc; do
  [ -n "${!k}" ] || { echo "::error::$VIC_LEDGER has no '${k#vic_}' stamp — every number names its binary, machine and date"; exit 2; }
done
vic_body=$(mktemp -t readme-vic.XXXXXX)
{
  echo '| Workload (`bench.py` method, median of 9, interleaved) | optimization | Almide / ordinary Rust, x86 | Almide / ordinary Rust, arm | without it (`ALMIDE_REGION_OFF=1` / `ALMIDE_FAN_SEQUENTIAL=1`), x86 / arm |'
  echo "|---|---|---:|---:|---:|"
  grep -E '^[a-z][a-z_-]* *\|' "$VIC_LEDGER" | while IFS='|' read -r n opt xs xl as al ax aa; do
    printf '| %s | %s | **%s** / **%s** | **%s** / **%s** | %s / %s |\n' "$(echo "$n" | xargs)" "$(echo "$opt" | xargs)" \
      "$(echo "$xs" | xargs)" "$(echo "$xl" | xargs)" "$(echo "$as" | xargs)" "$(echo "$al" | xargs)" "$(echo "$ax" | xargs)" "$(echo "$aa" | xargs)"
  done
  echo
  printf '%s\n' \
    'Measured '"${vic_date}"' with '"${vic_binary}"' (`'"${vic_version}"'`) on x86 = '"${vic_x86}"' and arm = '"${vic_arm}"'; the reference: '"${vic_rustc}"'. Two ratios per cell are the two input sizes (the size is in each cell); the Rust side is the ordinary program a person writes for it — a `Box` per node, one thread, no arena, no `unsafe`, no SIMD — compiled with the same `rustc` flags as the Almide side, and the "without it" column is the same Almide source with that one optimization turned off, at the larger size. The `perf-ratchet` job fails if a row reaches 1.0 or the ablation stops paying. Declaration and methodology: [docs/project/BENCHMARKS.md]('"${ROOT_LINK}"'/docs/project/BENCHMARKS.md#faster-than-ordinary-rust-1330). Ledger: `docs/benchmarks/native-victory.txt`.'
} > "$vic_body"

splice() {
  awk -v S="$1" -v E="$2" -v B="$3" '
    $0 == S { print; while ((getline l < B) > 0) print l; close(B); skip = 1; next }
    $0 == E { skip = 0 }
    !skip { print }'
}
splice "$STATS_START" "$STATS_END" "$stats_body" < "$README" | splice "$SIZE_START" "$SIZE_END" "$size_body" | splice "$RT_START" "$RT_END" "$rt_body" | splice "$VIC_START" "$VIC_END" "$vic_body" > "$rendered"

if [ "$MODE" = "--check" ]; then
  if ! cmp -s "$rendered" "$README"; then
    echo "::error::$README stats blocks are stale — run: bash scripts/gen-readme-stats.sh"
    diff -u "$README" "$rendered" | head -40 || true
    exit 1
  fi
  echo "readme-stats: blocks are fresh (stdlib ${stdlib_fns}/${stdlib_mods}, tests ${test_files}, contracts ${contracts} — as stamped $(counts_date))."
  if [ -n "$(almide_bin)" ]; then
    measure_both
    if [ "$S_BYTES" != "$(kv structural_bytes)" ]; then
      echo "::error::Hello, world no longer matches $BASELINE (structural $S_BYTES vs $(kv structural_bytes)) — run: bash scripts/gen-readme-stats.sh --measure"
      exit 1
    fi
    echo "readme-stats: Hello, world rebuilt, bytes match the baseline."
  else
    echo "::warning::no compiler binary — Hello, world not rebuilt; the baseline's bytes were not re-verified."
  fi
  exit 0
fi

if cmp -s "$rendered" "$README"; then
  echo "readme-stats: blocks already fresh."
else
  cp "$rendered" "$README"
  echo "readme-stats: $README rewritten (stdlib ${stdlib_fns}/${stdlib_mods}, tests ${test_files}, contracts ${contracts}, Hello, world ${size_struct} B)."
fi
