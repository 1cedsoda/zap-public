#!/usr/bin/env bash
# The layout evidence (crates/ui/zap-ui/evidence/layout-*): on a copy of examples/divider, only through the
# UI (keys, clicks, the palette): drag a part, align two parts (a constraint), set the outline, route a
# track through two vias with the interactive router, draw a ground zone, undo and redo it, look at the
# selection in 3D. Run from the repository root after `cargo build -p zap-desktop -p zap`, with
# Xvfb on :97 (1400x900x24), xdotool and ffmpeg. Positions come from the desktop's probe lines.
set -u
cd "$(dirname "$0")/../../../.."
export DISPLAY=:97
OUT=${OUT:-tmp/shots}; mkdir -p "$OUT"
rm -rf tmp/lay; cp -r examples/divider tmp/lay; rm -rf tmp/lay/ops
g(){ ffmpeg -loglevel error -y -f x11grab -video_size 1400x900 -i :97+0,0 -frames:v 1 "$OUT/$1.png"; echo "shot $1"; }
anchor(){ python3 crates/ui/zap-ui/scripts/layout-probe.py anchor "$1"; }
point(){ python3 crates/ui/zap-ui/scripts/layout-probe.py point "$1" "$2"; }
move(){ xdotool mousemove $1; sleep 0.4; }
click(){ xdotool mousemove $1 click 1; sleep "${2:-0.8}"; }
palette(){ xdotool key ctrl+shift+p; sleep 0.8; xdotool type --delay 30 "$1"; sleep 0.4; xdotool key Return; sleep 1; }
prompt(){ xdotool key ctrl+a; xdotool type --delay 40 "$1"; sleep 0.3; xdotool key Return; sleep 3; }

systemd-run --user --unit=agent-layoutedit-app -p RuntimeMaxSec=24h --setenv=PATH="$PATH" --setenv=HOME="$HOME" \
  --setenv=ZAP_DESKTOP="${ZAP_DESKTOP:-target/debug/zap-desktop}" --setenv=XDG_CONFIG_HOME="$PWD/tmp/xdg" "$PWD/crates/ui/zap-ui/scripts/layout-start.sh" >/dev/null
for _ in $(seq 1 60); do wid=$(xdotool search --name ZapDesigner 2>/dev/null | head -1); [ -n "$wid" ] && break; sleep 0.25; done
xdotool windowmove "$wid" 0 0; xdotool windowfocus "$wid"; sleep 8
g layout-01-board

# Place: drag r_bottom 3 mm up (the board grid is 0.1 mm), then align both parts (align_y).
read -r x y <<<"$(anchor r_bottom)"; read -r tx ty <<<"$(point 10 3)"; read -r ox oy <<<"$(point 10 0)"
xdotool mousemove "$x" "$y"; sleep 0.3; xdotool mousedown 1
for i in 1 2 3 4 5 6 7 8; do xdotool mousemove $((x + (tx - ox) * i / 8)) $((y + (ty - oy) * i / 8)); sleep 0.08; done
sleep 0.4; xdotool mouseup 1; sleep 3; g layout-02-dragged
click "$(anchor r_top)" 0.6; xdotool keydown shift; click "$(anchor r_bottom)" 0.6; xdotool keyup shift
xdotool key shift+y; sleep 4; g layout-03-aligned
# The board outline: 24 x 12 mm, 1 mm corners, around the parts.
palette "set outline"; prompt "24mm 12mm 1mm"
# The whole of it in sight, as the points below are.
xdotool key alt+0; sleep 1.5; g layout-04-outline

# Route: a track from r_top.b to r_bottom.a through two vias (down to the bottom and back up).
xdotool key Escape; sleep 0.3; xdotool key t; sleep 0.3
click "$(anchor r_top.b)" 0.6
move "$(point 2 3)"; sleep 1.5; click "$(point 2 3)" 0.6
move "$(point 4 3)"; sleep 1.5; xdotool key v; sleep 1.5
move "$(point 7 3)"; sleep 1.5; g layout-05-routing
xdotool key v; sleep 1.5
read -r px py <<<"$(anchor r_bottom.a)"; move "$px $py"; sleep 2; g layout-06-to-pad
click "$px $py" 4; xdotool key Escape; sleep 0.5; g layout-07-routed

# Constrain: a ground zone on the top copper, dragged as a rectangle over the board.
xdotool key z; sleep 0.3
read -r zx zy <<<"$(point -6 -2.4)"; read -r zx2 zy2 <<<"$(point 16 8.4)"
xdotool mousemove "$zx" "$zy"; sleep 0.3; xdotool mousedown 1
for i in 1 2 3 4 5 6; do xdotool mousemove $((zx + (zx2 - zx) * i / 6)) $((zy + (zy2 - zy) * i / 6)); sleep 0.08; done
sleep 0.3; xdotool mouseup 1; sleep 1; prompt gnd; sleep 3; xdotool key Escape; sleep 0.3; g layout-08-zone

# Undo and redo the zone; then the selection in 3D.
xdotool key ctrl+z; sleep 4; g layout-09-undone
xdotool key ctrl+shift+z; sleep 4; g layout-10-redone
click "$(anchor r_top)" 0.6; xdotool key alt+3; sleep 5; g layout-11-3d-selected; xdotool key alt+3; sleep 2
systemctl --user stop agent-layoutedit-app
# What all of it wrote.
failed=0
for fact in 'place\(r_bottom, at: \(10mm, 3mm\)' 'align\(' 'board_outline\(rect\(.*w: 24mm, h: 12mm' 'track\(\[r_top\.b, r_bottom\.a\].*via\(.*via\(' 'gnd'; do
  if grep -qE -- "$fact" tmp/lay/src/main.pcb.zap; then echo "ok   $fact"; else echo "FAIL $fact"; failed=1; fi
done
exit $failed
