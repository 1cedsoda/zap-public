#!/usr/bin/env bash
# Pictures of the desktop on a repository in which Git changes files and stops at a
# merge conflict, which is then settled by keyboard in the conflict view.
# Usage: git-conflict.sh <zap-desktop binary> <examples/divider> <scratch dir> <out dir>
# Needs Xvfb (1400x900) on $DISPLAY, xdotool and ffmpeg. Whatever is in the scratch directory is replaced.
set -eu
bin=$(realpath "$1") example=$(realpath "$2") dir=$3 out=$(realpath "$4")
export GIT_CONFIG_GLOBAL=/dev/null GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@example.com
export GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@example.com
rm -rf "$dir"
cp -r "$example" "$dir"
cd "$dir"

# `diverge <value of r_bottom> <value of r_load> <place of r_bottom> <stock>` on the current branch.
diverge() {
  sed -i "s/r_bottom = Resistor(value: 10kΩ/r_bottom = Resistor(value: $1/" src/main.zap
  sed -i "s|^  // Wiring|  let r_load = Resistor(value: $2)\n\n&|" src/main.zap
  sed -i "s/r_bottom, at: (10mm, 0mm)/r_bottom, at: $3/" src/main.pcb.zap
  sed -i "s/R1,3/R1,$4/" stock.csv
  git commit -qam "$2"
}
printf '// Spare parts.\nuse std::electrical::Net\n\nmodule Spare() {\n  port a: Net\n}\n' >src/spare.zap
printf 'part,quantity\nR1,3\n' >stock.csv
printf '/.zap\n' >.gitignore
git init -q -b main
git add -A
git commit -qm start
git checkout -q -b side
diverge 12kΩ '1MΩ ± 1%' '(14mm, 0mm)' 5
git checkout -q main
diverge 11kΩ '100kΩ ± 5%' '(8mm, 2mm)' 4

pid=
grab() { ffmpeg -loglevel error -y -f x11grab -video_size 1400x900 -i "$DISPLAY+0,0" -frames:v 1 "$out/w78-$1.png"; }
stop() { kill "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true; }
trap stop EXIT
open() {
  "$bin" . --listen 127.0.0.1:0 --view board "$@" >"$out/w78.log" 2>&1 &
  pid=$!
  sleep "${SETTLE:-10}"
  xdotool windowfocus "$(xdotool search --name ZapDesigner | head -1)"
}

open --panel project
printf 'use std::electrical::Net\n\nmodule Extra() {\n  port a: Net\n}\n' >src/extra.zap
sed -i 's/r_top, at: (0mm, 0mm)/r_top, at: (0mm, 3mm)/' src/main.pcb.zap
git mv src/spare.zap src/spares.zap
rm README.md
sleep 3
grab marks
git stash -qu
git merge side || true
sleep 3
grab merge
xdotool key ctrl+shift+p
sleep 1
xdotool type --delay 40 'merge conflicts'
sleep 0.5
xdotool key Return
sleep 2
grab conflicts
keys() { for key; do xdotool key "$key"; sleep 0.4; done; }
keys o Down t Down e End
xdotool key ctrl+a
xdotool type --delay 40 'let r_load = Resistor(value: 470kΩ ± 1%)'
keys Escape Down b
sleep 1
grab decided
stop
open --panel project,conflicts --theme light
grab light
keys t Down o Down t Down b
# "Resolve and stage".
xdotool mousemove 1045 79 click 1
sleep 3
grab resolved
{
  echo '$ git status --short'
  git status --short
  echo '$ git ls-files --unmerged'
  git ls-files --unmerged
  echo '$ git diff --cached'
  git diff --cached
} >"$out/w78-resolved.txt"
rm -f "$out/w78.log"
