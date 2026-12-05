#!/bin/sh
# usage: with_servers.sh <command...>   Two local HTTP servers for the "one host only" lines.
dir=$(cd "$(dirname "$0")" && pwd)
python3 -m http.server 18081 --bind 127.0.0.1 --directory "$dir" >/dev/null 2>&1 & p1=$!
python3 -m http.server 18082 --bind 127.0.0.1 --directory "$dir" >/dev/null 2>&1 & p2=$!
sleep 1
"$@"; rc=$?
kill $p1 $p2 2>/dev/null
exit $rc
