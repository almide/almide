#!/bin/sh
# usage: sweep.sh <almide> <package-dir>   check every source file as an entry under `allow = []`, union the violations
A=$1; cd "$2" || exit 2
n=$(basename "$2")
: > ../$n.all
for f in $(find src -name '*.almd' | sort); do
  "$A" check "$f" </dev/null >> ../$n.all 2>&1
done
files=$(find src -name '*.almd' | wc -l | tr -d ' ')
fns=$(/usr/bin/grep -o -E 'capability violation in `[^`]+`' ../$n.all | sort -u | wc -l | tr -d ' ')
leaves=$(/usr/bin/awk '/capability violation in/{fn=$0} /^  [A-Za-z.]+ is not in \[permissions\]/{print fn "\t" $1}' ../$n.all | sort -u | cut -f2 | sort | uniq -c | sort -rn | /usr/bin/awk '{printf "%s(%s) ", $2, $1}')
errs=$(/usr/bin/grep -E '^error' ../$n.all | /usr/bin/grep -v 'capability violation' | cut -c1-70 | sort | uniq -c | sort -rn | /usr/bin/head -2 | tr '\n' ';')
echo "$n: files=$files functions=$fns leaves=[$leaves] other-errors=[$errs]"
