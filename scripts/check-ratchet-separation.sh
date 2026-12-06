#!/usr/bin/env bash
set -u
export LC_ALL=C

classify() {
    local files ratchet="" impl="" f
    files="$(git diff --name-only "$@")"
    [ -n "$files" ] || return 0
    while IFS= read -r f; do
        case "$f" in
            proofs/*-baseline.txt|scripts/*-baseline.txt|crates/almide-interp/interp-abstain-ledger.txt)
                ratchet="$ratchet $f" ;;
            crates/almide-spine/tests/golden/*|crates/almide-syntax/tests/golden/*|crates/almide-wasm/tests/golden/*)
                ratchet="$ratchet $f" ;;
            proofs/gate-verification.toml|scripts/lib/*.txt|proofs/runtime-unsafe-allowlist.toml)
                ratchet="$ratchet $f" ;;
            scripts/check-ratchet-separation.sh|proofs/ratchet-dispositions.txt)
                ratchet="$ratchet $f" ;;
            crates/almide-mir/tests/*.rs|crates/almide-mir/src/lower/tests*.rs|crates/almide-mir/src/render_wasm/tests*.rs|tests/*.rs|crates/almide-spine/tests/*.rs|crates/almide-syntax/tests/*.rs|crates/almide-wasm/tests/*.rs)
                if git diff -U0 "$@" -- "$f" | grep -qE '^\+.*((expect_err)|(KnownBroken)|(BASELINE[: ])|(GENUINE_SKIPS)|(MAX_[A-Z_]+ *=)|([A-Z_]+_FLOOR *=))'; then
                    ratchet="$ratchet $f"
                fi
                ;;
            crates/*/src/*.rs|src/*.rs|src/cli/*.rs|stdlib/*.almd|runtime/*) impl="$impl $f" ;;
        esac
    done <<< "$files"

    if [ -n "$ratchet" ] && [ -n "$impl" ]; then
        echo "::error::ratchet-separation: this commit mixes IMPLEMENTATION changes with"
        echo "  VERIFICATION-ARTIFACT changes. Split it: land the implementation first,"
        echo "  then move the baseline/expectation in its own commit whose message cites"
        echo "  the evidence (solo-run record) that the move is not a regression."
        echo "  ratchet:$ratchet"
        echo "  impl:$(echo $impl | tr ' ' '\n' | head -5 | tr '\n' ' ')..."
        return 1
    fi
    return 0
}

if [ $# -eq 0 ]; then
    classify --cached
    exit $?
fi
[ $# -eq 2 ] || { echo "usage: $0 [<base> <head>]" >&2; exit 2; }
base="$1"; head="$2"
git cat-file -e "$base^{commit}" 2>/dev/null || { echo "::error::ratchet-separation: base $base is not a commit here (fetch-depth?)"; exit 2; }
git cat-file -e "$head^{commit}" 2>/dev/null || { echo "::error::ratchet-separation: head $head is not a commit here"; exit 2; }

GATE="scripts/check-ratchet-separation.sh"
DISPOSITIONS="$(git rev-parse --show-toplevel)/proofs/ratchet-dispositions.txt"
PROTECTED="${RATCHET_PROTECTED:-}"
if [ -n "$PROTECTED" ] && ! git cat-file -e "$PROTECTED^{commit}" 2>/dev/null; then
    echo "::error::ratchet-separation: RATCHET_PROTECTED=$PROTECTED is not a commit here"
    exit 2
fi
TRUSTED="${PROTECTED:-$base}"
if [ -z "$PROTECTED" ] && [ -z "$(git rev-parse -q --verify "$base:$GATE")" ]; then
    TRUSTED="$head"
fi

REPLAY_SHIM='git() {
    local a cached=0 seen=0 opts=() paths=()
    if [ "${1:-}" != diff ]; then command git "$@"; return; fi
    shift
    for a in "$@"; do
        if [ "$seen" = 1 ]; then paths+=("$a")
        elif [ "$a" = -- ]; then seen=1
        elif [ "$a" = --cached ]; then cached=1
        else opts+=("$a"); fi
    done
    if [ "$cached" = 0 ]; then command git diff "$@"; return; fi
    if [ -n "$RATCHET_MERGE" ]; then
        command git show --remerge-diff --format= ${opts[@]+"${opts[@]}"} "$RATCHET_REPLAY" -- ${paths[@]+"${paths[@]}"}
    else
        command git diff ${opts[@]+"${opts[@]}"} "$RATCHET_REPLAY^" "$RATCHET_REPLAY" -- ${paths[@]+"${paths[@]}"}
    fi
}
'

judge_under() {
    local law merge="" parents
    law="$(git show "$1:$GATE" 2>/dev/null)" || return 3
    parents=$(( $(git rev-list --parents -n1 "$2" | wc -w) - 1 ))
    if [ "$parents" -gt 2 ]; then
        echo "::error::ratchet-separation: an octopus merge ($parents parents) cannot be judged by its own edits — merge one branch at a time"
        return 1
    fi
    [ "$parents" -eq 2 ] && merge=1
    RATCHET_REPLAY="$2" RATCHET_MERGE="$merge" bash -c "$REPLAY_SHIM$law"
}

identity() {
    local lower
    lower="$(printf '%s' "$1" | tr '[:upper:]' '[:lower:]')"
    printf '%s' "$1" | grep -qE '^[A-Za-z0-9._-]+$' || return 1
    case "$lower" in *author*|*reviewer*|tbd|todo|pending|none|unknown|nobody|-|.|_) return 1 ;; esac
    return 0
}

dispositioned() {
    local c="$1" out="$2" full flagged sha files author reviewer evidence hits=0 found=""
    [ -n "$PROTECTED" ] && [ -f "$DISPOSITIONS" ] || return 1
    git merge-base --is-ancestor "$c" "$PROTECTED" 2>/dev/null || return 1
    full="$(git rev-parse "$c")"
    flagged="$(printf '%s\n' "$out" | sed -n 's/^ *ratchet://p' | tr ' ' '\n' | grep . | sort -u | tr '\n' ' ')"
    [ -n "$flagged" ] || return 1
    while read -r sha files author reviewer evidence || [ -n "$sha" ]; do
        case "$sha" in ''|'#'*) continue ;; esac
        [ "$sha" = "$full" ] || continue
        hits=$((hits + 1))
        found="$files|$author|$reviewer|$evidence"
    done < <(tr -d '\r' < "$DISPOSITIONS")
    if [ "$hits" -gt 1 ]; then echo "::error::ratchet-separation: $hits disposition records name $full — one record per commit"; return 1; fi
    [ "$hits" -eq 1 ] || return 1
    IFS='|' read -r files author reviewer evidence <<< "$found"
    if ! identity "$author" || ! identity "$reviewer" || [ -z "$evidence" ] \
        || [ "$(printf '%s' "$author" | tr '[:upper:]' '[:lower:]')" = "$(printf '%s' "$reviewer" | tr '[:upper:]' '[:lower:]')" ]; then
        echo "::error::ratchet-separation: the disposition for $full needs a real author, a different real reviewer and evidence"
        return 1
    fi
    [ "$(printf '%s\n' "$files" | tr ',' '\n' | grep . | sort -u | tr '\n' ' ')" = "$flagged" ] || return 1
    echo "  dispositioned: $(git log -1 --format='%h %s' "$c")"
    echo "    ratchet: $flagged(author $author, reviewer $reviewer) — $evidence"
    return 0
}

rc=0
n=0
unbound=0
closed=0
for c in $(git rev-list --reverse "$base..$head"); do
    n=$((n + 1))
    on_line=""
    [ -n "$PROTECTED" ] && git merge-base --is-ancestor "$c" "$PROTECTED" 2>/dev/null && on_line=1
    laws=""
    blobs=" "
    candidates="$(git rev-list --parents -n1 "$c" | cut -d' ' -f2-)"
    [ -z "$on_line" ] && candidates="$candidates $TRUSTED"
    for law in $candidates; do
        blob="$(git rev-parse -q --verify "$law:$GATE" || echo "none-$law")"
        case "$blobs" in *" $blob "*) continue ;; esac
        blobs="$blobs$blob "
        laws="$laws $law"
    done
    bound="" offence="" by=""
    for law in $laws; do
        out="$(judge_under "$law" "$c")"
        case $? in
            0) bound=1 ;;
            3) ;;
            *) bound=1; offence="$offence$out"$'\n'; by="$by $(git rev-parse --short "$law:$GATE")" ;;
        esac
    done
    [ -n "$bound" ] || { unbound=$((unbound + 1)); continue; }
    [ -n "$offence" ] || continue
    if [ -n "$on_line" ] && dispositioned "$c" "$offence"; then
        closed=$((closed + 1))
        continue
    fi
    printf '%s' "$offence"
    echo "  in commit $(git log -1 --format='%h %s' "$c") ($([ -n "$on_line" ] && echo "on the protected line" || echo "in the change set"); judged by gate$by)"
    rc=1
done
if [ "$n" -eq 0 ]; then
    echo "::error::ratchet-separation: $base..$head holds no commit — nothing was judged, which is not a pass"
    exit 2
fi
[ "$rc" -eq 0 ] && echo "ratchet-separation OK: $n commit(s) in $base..$head each keep implementation and verification artifacts apart ($closed closed by a disposition; $unbound predate the gate)"
exit "$rc"
