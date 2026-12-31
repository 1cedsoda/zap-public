#!/usr/bin/env bash
# Starts zap-desktop on a project with start-up options, waits, and takes a screenshot of its window.
# Usage: shot-x11.sh <zap-desktop binary> <project dir> <out png> [options...]
# Needs an X server on $DISPLAY (Xvfb, Mesa lavapipe when there is no GPU), xdotool and ffmpeg. The
# program keeps running for $HOLD seconds after the shot (default 0) so a caller can drive it; its log is
# <out png>.log. Prints the window id and the pid.
set -u
bin=$1 project=$2 out=$3
shift 3
"$bin" "$project" --listen 127.0.0.1:0 "$@" >"$out.log" 2>&1 &
pid=$!
wid=""
for _ in $(seq 1 80); do
  wid=$(xdotool search --name "ZapDesigner" 2>/dev/null | head -1)
  [ -n "$wid" ] && break
  sleep 0.25
done
if [ -z "$wid" ]; then
  echo "no window" | tee -a "$out.log"
  kill "$pid" 2>/dev/null
  exit 1
fi
# Without a window manager nobody gives the window keyboard focus.
xdotool windowfocus "$wid" 2>/dev/null
sleep "${SETTLE:-8}"
ffmpeg -loglevel error -y -f x11grab -video_size 1400x900 -i "$DISPLAY+0,0" -frames:v 1 "$out"
echo "wid=$wid pid=$pid"
if [ "${HOLD:-0}" = 0 ]; then
  kill "$pid" 2>/dev/null
  wait "$pid" 2>/dev/null
fi
