#!/usr/bin/env bash
in_main() {
  local bin="$1"; shift
  local out="$WORK/cg.$$.$RANDOM"
  timeout 900 valgrind --tool=callgrind --fair-sched=yes --collect-atstart=no --toggle-collect='almide_*::main' --toggle-collect='*thread_start*' \
    --toggle-collect='*almide_stack_guard_install' "$@" \
    --callgrind-out-file="$out" "$bin" </dev/null >/dev/null 2>&1
  [ -s "$out" ] || return 0
  local n
  n=$(callgrind_annotate --auto=no "$out" 2>/dev/null | awk '/PROGRAM TOTALS/ { gsub(",", "", $1); print $1 }')
  rm -f "$out"
  if ! [[ "$n" =~ ^[0-9]+$ ]] && command -v nm >/dev/null; then
    local addrs=()
    while read -r a _k _name; do
      addrs+=("--toggle-collect=$(printf '0x%016x' $((0x$a + 0x108000)))")
    done < <(nm -C "$bin" 2>/dev/null | grep -E ' almide_[A-Za-z0-9_]*::main$|thread_start$|::almide_stack_guard_install$')
    if [ "${#addrs[@]}" -gt 0 ]; then
      timeout 900 valgrind --tool=callgrind --fair-sched=yes --collect-atstart=no "${addrs[@]}" "$@" \
        --callgrind-out-file="$out" "$bin" </dev/null >/dev/null 2>&1
      [ -s "$out" ] && n=$(callgrind_annotate --auto=no "$out" 2>/dev/null | awk '/PROGRAM TOTALS/ { gsub(",", "", $1); print $1 }')
      rm -f "$out"
    fi
  fi
  echo "$n"
}

per_pass_work() {
  local bin="$1" glue="$2" sc="$3" reads="$4" empty="$5"
  local log="$WORK/tr.$$.$RANDOM" m c
  m=$(in_main "$bin" --trace-syscalls=yes --log-file="$log")
  c=$(grep -cE "\) sys_${sc}[ (]" "$log" 2>/dev/null); rm -f "$log"
  [[ "$m" =~ ^[0-9]+$ ]] || return 0
  awk -v m="$m" -v g="$glue" -v c="${c:-0}" -v e="$empty" -v r="$reads" 'BEGIN {
    p = (c - e) / r; w = m - g; if (w < 1) w = 1
    if (p < 1) { print "0 0 " w; exit }
    printf "%.3f %.1f %d\n", w / p, p, w }'
}

syscall_calls() {
  local log="$WORK/tr.$$.$RANDOM" c
  timeout 900 valgrind --tool=none --trace-syscalls=yes --log-file="$log" "$1" </dev/null >/dev/null 2>&1
  c=$(grep -cE "\) sys_${2}[ (]" "$log" 2>/dev/null); rm -f "$log"
  echo "${c:-0}"
}
