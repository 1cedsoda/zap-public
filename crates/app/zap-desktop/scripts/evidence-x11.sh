#!/usr/bin/env bash
# The evidence of zap-desktop on X11: every view, a part dragged on the board
# (the source diff is written next to the pictures), and a text edit that changes the findings.
# Usage: evidence-x11.sh <zap-desktop binary> <copy of examples/sensor-node> <out dir>
# Needs Xvfb on $DISPLAY, xdotool and ffmpeg. The project copy is changed (moves are written into it).
set -u
bin=$1 project=$2 out=$3
here=$(dirname "$0")
mkdir -p "$out"
grab() { ffmpeg -loglevel error -y -f x11grab -video_size 1400x900 -i "$DISPLAY+0,0" -frames:v 1 "$out/$1.png"; echo "$1"; }
hold() { # name options... ; leaves $pid running
  HOLD=1 "$here/shot-x11.sh" "$bin" "$project" "$out/$1.png" "${@:2}" >"$out/$1.hold"
  cat "$out/$1.hold"
  pid=$(sed -n 's/.*pid=//p' "$out/$1.hold")
  rm -f "$out/$1.hold" "$out/$1.png.log"
}
# The program is a child of shot-x11.sh, so `wait` does not know it.
stop() { kill "$pid" 2>/dev/null; tail --pid="$pid" -f /dev/null; }

# Views.
hold schematic --view schematic
for _ in 1 2 3 4 5 6; do xdotool mousemove 700 330 click 4; sleep 0.15; done
sleep 1; grab schematic-zoomed; stop
hold board --view board; stop
hold board-3d --view 3d
xdotool mousemove 680 330 mousedown 1 mousemove 720 300 mousemove 760 280 mouseup 1; sleep 1; grab board-3d-orbited; stop
hold inspector --view board --select mcu; stop
hold findings --view board --panel findings --select esd; stop
hold code --open src/main.zap:110 --panel findings; stop
hold palette --view board --palette "vie"; stop
hold board-light --view board --theme light --select ldo; stop

# A drag: the part under (671, 499) moved by (64, 24) pixels; the move is in the file at once.
cp "$project/src/main.pcb.zap" "$out/drag-before.pcb.zap"
hold drag-before --view board
xdotool mousemove 671 499; sleep 0.5; xdotool mousedown 1
for i in 1 2 3 4 5 6 7 8; do xdotool mousemove $((671 + i * 8)) $((499 + i * 3)); sleep 0.1; done
sleep 0.5; grab drag-during
xdotool mouseup 1; sleep 3; grab drag-after; stop
diff -u "$out/drag-before.pcb.zap" "$project/src/main.pcb.zap" >"$out/drag-saved.diff"
rm -f "$out/drag-before.pcb.zap"

# A text edit: an unknown name typed into main.zap shows up as an error finding.
hold text-before --open src/main.zap:114 --panel findings
xdotool key End Return; xdotool type --delay 30 "let oops = NoSuchPart()"
sleep 4; grab text-after; stop
