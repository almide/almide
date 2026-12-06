FUZZ_NIGHT_BUDGET_PCT="${FUZZ_NIGHT_BUDGET_PCT:-75}"

fuzz_night_line() {
  local file="$1"
  grep -oE 'fuzz-night: .*' "$file" 2>/dev/null | tail -1 | tr -d '\r' || true
}

fuzz_night_field() {
  local line="$1" key="$2"
  printf '%s\n' "$line" | grep -oE "(^| )$key=[^ ]*" | head -1 | sed -E "s/^ ?$key=//" || true
}

fuzz_night_set_field() {
  local line="$1" key="$2" val="$3"
  printf '%s\n' "$line" | awk -v k="$key" -v v="$val" '{
    out = ""; seen = 0
    for (i = 1; i <= NF; i++) {
      tok = $i
      if (index(tok, k "=") == 1) { tok = k "=" v; seen = 1 }
      out = (out == "" ? tok : out " " tok)
    }
    if (!seen) out = out " " k "=" v
    print out
  }'
}

fuzz_shard_log() {
  local repo="$1" jobs="$2" n="$3" id
  if [ -n "${FUZZ_SHARD_LOG_DIR:-}" ]; then
    cat "$FUZZ_SHARD_LOG_DIR/shard-$n.log" 2>/dev/null
    return
  fi
  [ -n "$repo" ] || { echo "fuzz_shard_log: shard $n: no repository to read from" >&2; return 1; }
  [ -n "$jobs" ] || { echo "fuzz_shard_log: shard $n: this run's job list could not be fetched" >&2; return 1; }
  command -v gh >/dev/null 2>&1 || { echo "fuzz_shard_log: shard $n: no gh on PATH" >&2; return 1; }
  command -v jq >/dev/null 2>&1 || { echo "fuzz_shard_log: shard $n: no jq on PATH" >&2; return 1; }
  id=$(printf '%s' "$jobs" \
    | jq -r --arg n "$n" '[(.jobs // .)[] | select(.name | test("shard " + $n + "[,)]")) | .id][0] // empty' 2>/dev/null) || id=""
  [ -n "$id" ] || { echo "fuzz_shard_log: shard $n: no job named 'shard $n' in this run's job list" >&2; return 1; }
  local attempt err out esc=() help
  help=$(gh api --help 2>&1 || true)
  case "$help" in *--allow-escape-sequences*) esc=(--allow-escape-sequences) ;; esac
  err=$(mktemp)
  for attempt in 1 2 3; do
    if out=$(gh api "repos/$repo/actions/jobs/$id/logs" "${esc[@]}" 2>"$err"); then
      rm -f "$err"
      printf '%s\n' "$out"
      return 0
    fi
    [ "$attempt" -lt 3 ] && sleep $((attempt * 2))
  done
  echo "fuzz_shard_log: shard $n: job $id log fetch failed 3 times: $(tr '\n' ' ' <"$err" | cut -c1-300)" >&2
  rm -f "$err"
  return 1
}

fuzz_last_progress() {
  local last
  last=$(grep -oE '\[ *[0-9]+s\] generated=[0-9]+ clean=[0-9]+ rejects=[0-9]+ findings=[0-9]+' | tail -1) || true
  [ -n "$last" ] || return 0
  printf '%s %s %s\n' \
    "$(printf '%s' "$last" | sed -E 's/^\[ *([0-9]+)s\].*/\1/')" \
    "$(printf '%s' "$last" | sed -E 's/.* generated=([0-9]+) .*/\1/')" \
    "$(printf '%s' "$last" | sed -E 's/.* findings=([0-9]+).*/\1/')"
}

fuzz_night_recover() {
  local repo="$1" jobs="$2" line="$3" label="${4:-}"
  local missing n secs gen finds
  local recovered="" unreadable="" rec_findings=0 d g f pct budget
  [ -n "$line" ] || { printf '%s\n' "$line"; return 0; }
  missing=$(fuzz_night_field "$line" missing)
  case "$missing" in ""|none|unknown) printf '%s\n' "$line"; return 0 ;; esac
  d=$(fuzz_night_field "$line" minutes_delivered); d="${d:-0}"
  g=$(fuzz_night_field "$line" generated); g="${g:-0}"
  f=$(fuzz_night_field "$line" findings); f="${f:-0}"
  for n in ${missing//,/ }; do
    read -r secs gen finds <<<"$(fuzz_shard_log "$repo" "$jobs" "$n" | fuzz_last_progress)" || true
    if [ -z "${secs:-}" ]; then
      unreadable="${unreadable:+$unreadable,}$n"
      echo "could not read shard $n's log${label:+ ($label)} — its minutes and findings stay UNKNOWN, not zero" >&2
      continue
    fi
    recovered="${recovered:+$recovered,}$n@${secs}s"
    d=$(awk -v a="$d" -v s="$secs" 'BEGIN{printf "%.1f", a + s/60}')
    g=$((g + gen))
    f=$((f + finds))
    rec_findings=$((rec_findings + finds))
  done
  [ -n "$recovered" ] || { printf '%s\n' "$line"; return 0; }
  line=$(fuzz_night_set_field "$line" minutes_delivered "$d")
  line=$(fuzz_night_set_field "$line" generated "$g")
  line=$(fuzz_night_set_field "$line" findings "$f")
  line=$(fuzz_night_set_field "$line" findings_recovered "$rec_findings")
  line=$(fuzz_night_set_field "$line" recovered "$recovered")
  line=$(fuzz_night_set_field "$line" missing "${unreadable:-none}")
  pct=$(fuzz_night_delivered_pct "$line")
  if [ -n "$pct" ]; then
    line=$(fuzz_night_set_field "$line" delivered_pct "$pct")
    if [ "$pct" -ge "$FUZZ_NIGHT_BUDGET_PCT" ]; then budget=full; else budget=partial; fi
    line=$(fuzz_night_set_field "$line" budget "$budget")
  fi
  printf '%s\n' "$line"
}

fuzz_night_delivered_pct() {
  local line="$1" planned delivered
  planned=$(fuzz_night_field "$line" minutes_planned)
  delivered=$(fuzz_night_field "$line" minutes_delivered)
  if [ -z "$planned" ] || [ -z "$delivered" ] || [ "$planned" = "0" ]; then
    return 0
  fi
  awk -v p="$planned" -v d="$delivered" 'BEGIN{printf "%d", (100*d)/p}'
}

fuzz_night_budget() {
  local line="$1" pct planned reporting shards missing
  if [ -z "$line" ]; then
    echo "unknown ? ? unknown"
    return 0
  fi
  pct=$(fuzz_night_delivered_pct "$line")
  shards=$(fuzz_night_field "$line" shards)
  planned="${shards#*/}"
  reporting=$(fuzz_night_field "$line" reporting)
  missing=$(fuzz_night_field "$line" missing)
  [ -n "$missing" ] || missing="unknown"
  if [ -z "$reporting" ]; then
    reporting="${shards%/*}"
  fi
  local reported="${reporting:-?}/${planned:-?}"
  if [ -z "$pct" ]; then
    echo "unknown ? $reported $missing"
  elif [ "$pct" -ge "$FUZZ_NIGHT_BUDGET_PCT" ]; then
    echo "full $pct $reported $missing"
  else
    echo "partial $pct $reported $missing"
  fi
}

fuzz_night_score() {
  local vjob="$1" line="$2"
  local budget pct reported missing coverage text full=0 green=0 qual=""
  local recovered rec_findings rec_dirty=0
  read -r budget pct reported missing <<<"$(fuzz_night_budget "$line")"
  if [ "$budget" = "unknown" ]; then coverage="?"; else coverage="$reported ${pct}%"; fi
  case "$missing" in
    none|unknown|"") ;;
    *) qual=" (shard(s) ${missing//,/, } did not report: findings unknown, not zero)" ;;
  esac
  recovered=$(fuzz_night_field "$line" recovered)
  rec_findings=$(fuzz_night_field "$line" findings_recovered)
  case "$rec_findings" in ""|0) ;; *) rec_dirty=1 ;; esac
  case "$recovered" in
    none|unknown|"") ;;
    *) qual="$qual (shard(s) ${recovered//,/, } recovered from their job logs: counted only up to the second named)" ;;
  esac
  case "$vjob" in
    success) text="GREEN" ;;
    failure) text="FINDINGS (verdict delivered, red on findings)" ;;
    *)
      printf '0\t0\t%s\t%s\n' "$coverage" "NO VERDICT (verdict job: $vjob)"
      return 0
      ;;
  esac
  if [ "$rec_dirty" -eq 1 ]; then
    if [ "$vjob" = "success" ]; then
      text="NOT GREEN (the shards that uploaded were clean, but ${rec_findings} finding(s) came back in a reclaimed shard's log, class unknown, counted only to the second named)"
    else
      qual="$qual [${rec_findings} of them recovered from a reclaimed shard's log, class unknown]"
    fi
  fi
  case "$budget" in
    full)
      full=1
      [ "$vjob" = "success" ] && [ "$rec_dirty" -eq 0 ] && green=1
      text="$text$qual"
      ;;
    partial)
      text="PARTIAL ${pct}% of planned fuzz-minutes — $text$qual; below the ${FUZZ_NIGHT_BUDGET_PCT}% line, not a streak night"
      ;;
    unknown)
      text="NO RECORD (verdict job wrote no fuzz-night: line) — $text; coverage unknown, not a streak night"
      ;;
  esac
  printf '%s\t%s\t%s\t%s\n' "$full" "$green" "$coverage" "$text"
}
