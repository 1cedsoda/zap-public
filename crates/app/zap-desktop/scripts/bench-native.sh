#!/usr/bin/env bash
# Edit to screen natively: zap-desktop on a copy of a project, the board shown, the probe on,
# and the `bench` start-up option moving INSTANCE N times (each move sent after the previous one reached the
# screen). Prints the summary line as JSON (`{"client":"desktop",...}`) and appends it to RESULTS when set.
# Usage: bench-native.sh <zap-desktop binary> <project dir> <instance:N> [name]
# Needs an X server on $DISPLAY (Xvfb; Mesa lavapipe without a GPU). The project is copied first.
set -u
bin=$1 project=$2 bench=$3 name=${4:-$(basename "$2")}
work=$(mktemp -d "${TMPDIR:-$PWD/tmp}/bench-native.XXXXXX")
cp -r "$project/." "$work/"
log="$work.log"
timeout "${TIMEOUT:-600}" "$bin" "$work" --no-listen --view board --probe --bench "$bench" >"$log" 2>&1 &
pid=$!
line=""
for _ in $(seq 1 "${TIMEOUT:-600}"); do
  line=$(sed -n 's/^\[zap-probe\] {"bench":\(.*\)}$/\1/p' "$log" | tail -1)
  [ -n "$line" ] && break
  kill -0 "$pid" 2>/dev/null || break
  sleep 1
done
kill "$pid" 2>/dev/null
wait "$pid" 2>/dev/null
if [ -z "$line" ]; then
  echo "no bench result; log: $log" >&2
  exit 1
fi
result="{\"client\":\"desktop\",\"project\":\"$name\",${line#\{}"
echo "$result"
[ -n "${RESULTS:-}" ] && echo "$result" >>"$RESULTS"
rm -rf "$work" "$log"
