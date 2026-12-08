#!/usr/bin/env bash
set -uo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."

BIN="${ALMIDE_BIN:-target/release/almide}"
case "$BIN" in /*) ;; *) BIN="$PWD/$BIN" ;; esac
FIXTURE_DIR="${1:-spec/wasm_host_js}"
WORK="$(mktemp -d)"; trap 'rm -rf "$WORK"' EXIT

if ! command -v node >/dev/null; then
  if [ "${CI:-}" = "true" ]; then
    echo "::error::js-host: node not found — in CI a missing tool is a failure (#985)"
    exit 1
  fi
  echo "::warning::node not found — skipping the JS host gate"
  exit 0
fi
"$BIN" --version >/dev/null || { echo "::error::js-host: $BIN does not run"; exit 2; }

cat > "$WORK/inspect.mjs" <<'JS'
import { readFileSync } from "node:fs";
const m = new WebAssembly.Module(readFileSync(process.argv[2]));
const imports = WebAssembly.Module.imports(m).filter(i => i.module === "wasi_snapshot_preview1").map(i => i.name).sort();
const exports = WebAssembly.Module.exports(m).map(e => e.name).sort();
console.log("imports " + imports.join(" "));
console.log("exports " + exports.join(" "));
JS

shims_of() { sed -n '/^const wasi = {$/,/^};$/p' "$1" | sed -n 's/^  \([a-z_][a-z_0-9]*\)(.*/\1/p' | sort | tr '\n' ' ' | sed 's/ $//'; }
imports_of() { node "$WORK/inspect.mjs" "$1" | sed -n 's/^imports //p'; }
exports_of() { node "$WORK/inspect.mjs" "$1" | sed -n 's/^exports //p'; }

CEILING="$FIXTURE_DIR/glue-ceiling.txt"
HAVE_WASM_OPT=0; command -v wasm-opt >/dev/null && HAVE_WASM_OPT=1
[ "$HAVE_WASM_OPT" -eq 1 ] || echo "::warning::js-host: wasm-opt not found — the --wasm-opt shim-set assertion is skipped"

cat > "$WORK/run.mjs" <<'JS'
import { pathToFileURL } from "node:url";
const [jsPath, hostPath] = process.argv.slice(2);
const mod = await import(pathToFileURL(jsPath).href);
const host = hostPath ? await import(pathToFileURL(hostPath).href) : {};
await mod.init(undefined, { ...(host.init ?? {}), js: host.js ?? {} });
// #5027: exports called between init() and run(); a module with no main has no run().
if (host.before) await host.before(mod);
if (mod.run) await mod.run();
if (host.after) await host.after(mod);
JS

HAVE_JSPI=0
node -e 'process.exit(typeof WebAssembly.Suspending === "function" && typeof WebAssembly.promising === "function" ? 0 : 1)' && HAVE_JSPI=1

. "$(dirname "$0")/lib/incomplete-verification.sh"
fail=0; n=0
for f in "$FIXTURE_DIR"/*.almd; do
  [ -e "$f" ] || continue
  n=$((n + 1))
  stem="$(basename "$f" .almd)"
  dir="$(dirname "$f")"
  expected="$dir/$stem.expected"
  host="$dir/$stem.host.mjs"
  leg="$(sed -n 's|^// @leg: *||p' "$f" | head -1)"
  read -r -a hostflags <<< "$(sed -n 's|^// @host-flags: *||p' "$f" | head -1)"
  incomplete=$(incomplete_flag build "spec/wasm_host_js/$stem.almd")
  [ -n "$incomplete" ] && hostflags+=("$incomplete")
  if [ "$HAVE_JSPI" -eq 0 ] && grep -Eq '^@extern\(wasm, *"js",.*returns *[:=] *promise' "$f"; then
    if [ "${CI:-}" = "true" ]; then
      echo "FAIL $f: async imports need a node with JSPI (WebAssembly.Suspending), this one is $(node --version)"; fail=1; continue
    fi
    echo "::warning::js-host: $(node --version) has no JSPI — skipping $f"; n=$((n - 1)); continue
  fi
  if [ ! -f "$expected" ]; then
    echo "FAIL $f: no $stem.expected next to the fixture"; fail=1; continue
  fi
  if ! "$BIN" build "$f" --target wasm --host js ${hostflags[@]+"${hostflags[@]}"} -o "$WORK/$stem.wasm" > "$WORK/$stem.build" 2>&1; then
    echo "FAIL $f: build"; sed 's/^/    /' "$WORK/$stem.build"; fail=1; continue
  fi
  if [ -n "$leg" ] && ! grep -q "$leg" "$WORK/$stem.build"; then
    echo "FAIL $f: expected the $leg leg, build said:"; sed 's/^/    /' "$WORK/$stem.build"; fail=1; continue
  fi
  for out in js d.ts; do
    [ -s "$WORK/$stem.$out" ] || { echo "FAIL $f: $stem.$out not written"; fail=1; }
  done
  hostarg=""; [ -f "$host" ] && hostarg="$host"
  if ! node "$WORK/run.mjs" "$WORK/$stem.js" $hostarg > "$WORK/$stem.out" 2> "$WORK/$stem.err"; then
    echo "FAIL $f: node run"; sed 's/^/    /' "$WORK/$stem.err" | head -40; fail=1; continue
  fi
  if ! cmp -s "$WORK/$stem.out" "$expected"; then
    echo "FAIL $f: stdout differs from $stem.expected"; diff "$expected" "$WORK/$stem.out" | head -20; fail=1; continue
  fi
  if grep -q '^// @fan-sequential-twin' "$f"; then
    if ! ALMIDE_FAN_SEQUENTIAL=1 "$BIN" build "$f" --target wasm --host js ${hostflags[@]+"${hostflags[@]}"} -o "$WORK/${stem}_seq.wasm" > "$WORK/$stem.seq.build" 2>&1; then
      echo "FAIL $f: build with ALMIDE_FAN_SEQUENTIAL=1"; sed 's/^/    /' "$WORK/$stem.seq.build"; fail=1; continue
    fi
    if ! grep -q 'almide:fan' "$WORK/$stem.js" || grep -q 'almide:fan' "$WORK/${stem}_seq.js"; then
      echo "FAIL $f: the overlapped glue must serve the almide:fan protocol and the sequential twin's must not"; fail=1; continue
    fi
    if ! ALMIDE_FAN_SEQUENTIAL=1 node "$WORK/run.mjs" "$WORK/${stem}_seq.js" $hostarg > "$WORK/$stem.seq.out" 2> "$WORK/$stem.seq.err"; then
      echo "FAIL $f: node run of the sequential twin"; sed 's/^/    /' "$WORK/$stem.seq.err" | head -40; fail=1; continue
    fi
    if ! cmp -s "$WORK/$stem.seq.out" "$expected"; then
      echo "FAIL $f: the sequential twin's stdout differs from $stem.expected"; diff "$expected" "$WORK/$stem.seq.out" | head -20; fail=1; continue
    fi
  fi
  if ! grep -q '@extern(wasm' "$f" && grep -qE '^(effect )?fn main\b' "$f"; then
    ncwd="$PWD"
    if grep -q '^// @native-cwd: empty' "$f"; then ncwd="$WORK/$stem.cwd"; mkdir -p "$ncwd"; fi
    fabs="$(cd "$(dirname "$f")" && pwd)/$(basename "$f")"
    if ! (cd "$ncwd" && "$BIN" run "$fabs") > "$WORK/$stem.native" 2> "$WORK/$stem.native.err"; then
      echo "FAIL $f: native run"; sed 's/^/    /' "$WORK/$stem.native.err" | head -20; fail=1; continue
    fi
    lines=$(wc -l < "$WORK/$stem.native" | tr -d ' ')
    if ! cmp -s "$WORK/$stem.native" <(head -n "$lines" "$expected"); then
      echo "FAIL $f: native stdout differs from the host's"; diff "$WORK/$stem.native" <(head -n "$lines" "$expected") | head -20; fail=1; continue
    fi
  fi
  if ! "$BIN" build "$f" --target wasm ${incomplete:+"$incomplete"} -o "$WORK/$stem.plain.wasm" > "$WORK/$stem.plain.build" 2>&1; then
    echo "FAIL $f: build without --host js"; sed 's/^/    /' "$WORK/$stem.plain.build"; fail=1; continue
  fi
  if [ -n "$incomplete" ] && ! grep -q 'warning\[verification-incomplete\]' "$WORK/$stem.plain.build"; then
    echo "FAIL $f: listed in proofs/incomplete-verification.toml but its build is no longer INCOMPLETE — delete the row and lower the ceiling"; fail=1; continue
  fi
  extra="$(comm -13 <(exports_of "$WORK/$stem.plain.wasm" | tr ' ' '\n') <(exports_of "$WORK/$stem.wasm" | tr ' ' '\n') | tr '\n' ' ' | sed 's/ $//')"
  # #5027: a module with a top-level let also gets their initialiser, which init() calls.
  init_export=0
  case " $extra " in *" __almide_init "*) init_export=1; extra="$(printf '%s' " $extra " | sed 's/ __almide_init / /; s/^ //; s/ $//')" ;; esac
  if [ "$init_export" -eq 1 ] && ! grep -q 'instance.exports.__almide_init()' "$WORK/$stem.js"; then
    echo "FAIL $f: the module exports __almide_init but the glue's init() does not call it"; fail=1; continue
  fi
  if grep -q '^function allocString(' "$WORK/$stem.js"; then
    if [ "$extra" != "__alloc __release" ]; then
      echo "FAIL $f: the glue marshals a String, so the module must add exactly __alloc and __release; it adds: '$extra'"; fail=1; continue
    fi
  else
    if [ -n "$extra" ] || { [ "$init_export" -eq 0 ] && ! cmp -s "$WORK/$stem.plain.wasm" "$WORK/$stem.wasm"; }; then
      echo "FAIL $f: no String on the host surface, so --host js must leave the module byte-identical; extra exports: '$extra'"; fail=1; continue
    fi
  fi
  if [ "$(shims_of "$WORK/$stem.js")" != "$(imports_of "$WORK/$stem.wasm")" ]; then
    echo "FAIL $f: glue shims [$(shims_of "$WORK/$stem.js")] != module imports [$(imports_of "$WORK/$stem.wasm")]"; fail=1; continue
  fi
  if [ "$HAVE_WASM_OPT" -eq 1 ]; then
    if ! "$BIN" build "$f" --target wasm --host js ${hostflags[@]+"${hostflags[@]}"} --wasm-opt -o "$WORK/${stem}_opt.wasm" > "$WORK/$stem.opt.build" 2>&1; then
      echo "FAIL $f: build with --wasm-opt"; sed 's/^/    /' "$WORK/$stem.opt.build"; fail=1; continue
    fi
    if [ "$(shims_of "$WORK/${stem}_opt.js")" != "$(imports_of "$WORK/${stem}_opt.wasm")" ]; then
      echo "FAIL $f: after --wasm-opt, glue shims [$(shims_of "$WORK/${stem}_opt.js")] != module imports [$(imports_of "$WORK/${stem}_opt.wasm")]"; fail=1; continue
    fi
  fi
  ceiling="$(awk -v s="$stem" '$1 == s { print $2 }' "$CEILING" 2>/dev/null)"
  size="$(wc -c < "$WORK/$stem.js" | tr -d ' ')"
  if [ -z "$ceiling" ]; then
    echo "FAIL $f: no row for $stem in $CEILING (add '$stem $size')"; fail=1; continue
  fi
  if [ "$size" -gt "$ceiling" ]; then
    echo "FAIL $f: glue is $size bytes, over its ceiling of $ceiling in $CEILING — raise the row in the same change if the growth is meant"; fail=1; continue
  fi
  echo "ok   $f (${leg:-any} leg; glue $size/$ceiling B; shims: $(shims_of "$WORK/$stem.js"))"
done

if [ "$n" -eq 0 ]; then echo "::error::js-host: no fixtures under $FIXTURE_DIR"; exit 1; fi
if [ "$fail" -ne 0 ]; then echo "js-host: FAILED"; exit 1; fi
echo "js-host OK: $n fixture(s) built with --host js, ran under node, matched their expected output, shipped only their surface"
