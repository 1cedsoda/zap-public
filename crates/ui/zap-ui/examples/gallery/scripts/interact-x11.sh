#!/usr/bin/env bash
# Drives the gallery on X11 with xdotool and takes a screenshot after each scenario: dragging a tab into
# another pane and a separator, keyboard focus rings, a context menu, an open select, the command palette
# typed into, keyboard navigation in the tree. Coordinates fit the 1400x900 window at the screen origin.
# Each page runs under `timeout 40` and is stopped after its scenarios; the exit status counts the pages
# whose window did not appear and the screenshots that could not be taken (0: all written).
# Usage: interact-x11.sh <gallery binary> <out dir> [theme]
set -u
bin=$1 out=$2 theme=${3:-light}
mkdir -p "$out"
failed=0

start() { # page
  timeout 40 "$bin" --page "$1" --theme "$theme" >"$out/interact-$1-$theme.log" 2>&1 &
  pid=$!
  wid=""
  for _ in $(seq 1 60); do
    wid=$(xdotool search --name "zap-ui gallery" 2>/dev/null | head -1)
    [ -n "$wid" ] && break
    sleep 0.25
  done
  if [ -z "$wid" ]; then
    echo "page $1: no window" >&2
    failed=$((failed + 1))
  fi
  xdotool windowfocus "$wid" 2>/dev/null
  sleep 3
}
shot() { # name
  sleep 0.6
  if ffmpeg -loglevel error -y -f x11grab -video_size 1400x900 -i "$DISPLAY+0,0" -frames:v 1 "$out/native-$1-$theme.png"; then
    echo "native-$1-$theme"
  else
    echo "native-$1-$theme: no screenshot" >&2
    failed=$((failed + 1))
  fi
}
# Stopping the gallery ends it by SIGTERM; `wait` then reports 143, which is the expected end, not a
# failure (it was the script's exit status when it was the last command).
stop() {
  kill "$pid" 2>/dev/null
  wait "$pid" 2>/dev/null || true
}
drag() { # x0 y0 x1 y1
  xdotool mousemove "$1" "$2" mousedown 1
  for i in 1 2 3 4 5 6 7 8; do
    xdotool mousemove $(( $1 + ($3 - $1) * i / 8 )) $(( $2 + ($4 - $2) * i / 8 ))
    sleep 0.05
  done
  xdotool mouseup 1
}

# Layout: drag the "Nets" tab onto the bottom pane, widen the left dock, focus the tree and walk it.
start layout
drag 130 44 760 629
sleep 0.3
drag 300 300 360 300
xdotool mousemove 80 116 click 1
xdotool key Down Down Right Down
shot interact-layout
# Command palette from the keyboard, typed into.
xdotool key ctrl+shift+p
sleep 0.3
xdotool type --delay 40 "rou"
xdotool key Down
shot interact-palette
stop

# Inputs: keyboard focus ring on a button (Tab from the window), then an open select.
start inputs
xdotool key Escape
xdotool mousemove 700 700 click 1
xdotool key Tab Tab Tab Tab Tab Tab Tab Tab Tab
shot interact-focus
xdotool mousemove 880 325 click 1
xdotool key Down Down
shot interact-select
stop

# Overlays: a context menu by right-click.
start overlays
xdotool mousemove 700 190 click 3
xdotool key Down
shot interact-context-menu
stop

exit "$failed"
