#!/usr/bin/env bash
# The schedit evidence (crates/ui/zap-ui/evidence/schedit-*): an RC low-pass from an empty project, only
# through the UI (keys and clicks). Run from the repository root after
# `cargo build -p zap-desktop -p zap`, with Xvfb on :97 (1400x900x24), xdotool and ffmpeg; the project
# is created in tmp/rc, the pictures go to tmp/shots. What is clicked comes from the desktop's probe lines, and
# every step is checked in the source it writes; the exit code is 0 when all of them were right.
set -u
cd "$(dirname "$0")/../../../.."; mkdir -p tmp/shots
[ -d tmp/rc ] && rm -r tmp/rc
mkdir -p tmp/rc/src
. crates/ui/zap-ui/scripts/schedit-lib.sh
printf '[package]\nname = "rc"\n' > tmp/rc/zap.toml
printf 'use std::units::*\n\nboard Main() {\n}\n' > tmp/rc/src/main.zap
failed=0
main=tmp/rc/src/main.zap sch=tmp/rc/src/main.sch.zap
# `wrote WHAT FILE PATTERN`: the pattern shows up in the file; `gone` the opposite.
wrote(){ for _ in $(seq 1 40); do grep -qE -- "$3" "$2" 2>/dev/null && { echo "ok   $1"; return; }; sleep 0.25; done; echo "FAIL $1: no /$3/ in $2"; cat "$2"; failed=1; }
gone(){ for _ in $(seq 1 40); do grep -qE -- "$3" "$2" || { echo "ok   $1"; return; }; sleep 0.25; done; echo "FAIL $1: /$3/ in $2"; cat "$2"; failed=1; }
anchor(){ PROBE_LOG=tmp/desk-run.log PROBE_VIEW=schematic python3 crates/ui/zap-ui/scripts/layout-probe.py anchor "$1"; }
fit(){ xdotool key alt+0; sleep 1.5; }
click(){ xdotool mousemove $(anchor "$1") click 1; sleep "${2:-0.8}"; }
palette(){ xdotool key ctrl+shift+p; sleep 0.8; xdotool type --delay 30 "$1"; sleep 0.4; xdotool key Return; sleep 1; }
prompt(){ xdotool key ctrl+a; xdotool type --delay 40 "$1"; sleep 0.3; xdotool key Return; sleep 2; }
# The wire tool from one end to another; a third argument takes a picture before the second click.
wire(){
  xdotool key w; sleep 0.3; click "$1" 0.5
  xdotool mousemove $(anchor "$2"); sleep 0.6
  [ $# -gt 2 ] && g "$3"
  xdotool click 1; sleep 2; xdotool key Escape; sleep 0.3; fit
}
start
g schedit-01-empty
# Parts: a resistor and a capacitor from the insert dialog.
clickat 15 -12
xdotool key a; sleep 1.5; xdotool type --delay 40 resistor; xdotool key Return; sleep 0.8
xdotool type --delay 40 1k; sleep 0.5; g schedit-02-insert
xdotool key ctrl+Return; sleep 0.8; clickat -10 5 3; g schedit-03-placed-r1
wrote "a resistor is put down" $main 'let r1 = Resistor\(value: 1kΩ\)'
insert capacitor 100n; clickat 5 0 3
wrote "a capacitor is put down" $main 'let c1 = Capacitor\(value: 100nF\)'
# Turn the capacitor upright and drag it down.
fit; click c1; xdotool key r; sleep 2; g schedit-04-rotated
wrote "it is turned" $sch 'place\(c1, .*rot: (90|270)deg\)'
fit; before=$(grep 'place(c1' $sch); read -r x y <<<"$(anchor c1)"
xdotool mousemove "$x" "$y"; sleep 0.3; xdotool mousedown 1
for i in 1 2 3 4 5 6 7 8 9 10; do xdotool mousemove "$x" $((y + i * 6)); sleep 0.08; done
sleep 0.5; g schedit-05-dragging; xdotool mouseup 1; sleep 2; g schedit-06-moved
if [ "$(grep 'place(c1' $sch)" != "$before" ]; then echo "ok   it is moved"; else echo "FAIL it is moved: $before"; failed=1; fi
# Wires: the middle of the filter, then its ends to ports.
xdotool key Escape; fit
wire r1.b c1.a schedit-07-wiring; g schedit-08-wired
wrote "a wire connects the two" $main 'connect r1\.b, c1\.a|connect c1\.a, r1\.b'
for port in vin gnd; do palette "add port"; prompt $port; wrote "port $port" $main "port $port: Net"; done
fit; wire vin r1.a; wrote "vin is wired" $main 'connect (vin, r1\.a|r1\.a, vin)'
wire c1.b gnd; g schedit-09-ports; wrote "gnd is wired" $main 'connect (c1\.b, gnd|gnd, c1\.b)'
# Name the net in the middle (named after its first pin until then), then label it.
xdotool key Escape; fit
xdotool mousemove $(PROBE_KIND=net anchor c1.a) click 1; sleep 0.8; palette "name net"; prompt vout; g schedit-10-named
wrote "the net has a name" $main 'net vout'
fit; xdotool mousemove $(PROBE_KIND=net anchor vout) click 1; sleep 0.8; palette "label net"; prompt output; g schedit-11-labelled
wrote "the net has a label" $sch 'label\(vout,'
# Rename r1 (palette; F2 on the canvas), then undo; delete c1, then undo.
xdotool key Escape; fit; click r1; palette "rename selection"; prompt r_in; g schedit-12-renamed
wrote "r1 is renamed" $main 'let r_in = Resistor'
xdotool key ctrl+z; sleep 2; g schedit-13-rename-undone; wrote "undone" $main 'let r1 = Resistor'
xdotool key Escape; fit; click c1; xdotool key Delete; sleep 2; g schedit-14-deleted; gone "c1 is deleted" $main 'let c1 ='
xdotool key ctrl+z; sleep 2; g schedit-15-delete-undone; wrote "undone as well" $main 'let c1 = Capacitor'
systemctl --user stop agent-schedit-app
exit $failed
