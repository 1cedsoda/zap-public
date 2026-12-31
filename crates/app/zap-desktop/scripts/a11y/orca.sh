#!/usr/bin/env bash
# What Orca says while the app is used by keyboard: runs the Orca screen reader next to the app and keeps the
# speech lines of its debug log. No speech synthesizer is needed.
# Run inside session.sh:  session.sh <work dir> orca.sh <app binary> <project dir> <output dir>
# Writes <output dir>/orca.txt.
set -eu
binary=$1 project=$2 out=$(mkdir -p "$3" && cd "$3" && pwd)
home=$out/orca-home
rm -rf "$home" "$out/orca-project" "$out/orca-debug.log"
mkdir -p "$home"
cp -r "$project" "$out/orca-project"
pids=()
finish() {
  for p in "${pids[@]}"; do kill "$p" 2>/dev/null || true; done
  wait 2>/dev/null || true
  rm -rf "$home" "$out/orca-project"
}
trap finish EXIT

"$binary" "$out/orca-project" --listen 127.0.0.1:0 --select r_cc1 >"$out/orca-app.log" 2>&1 &
pids+=($!)
for _ in $(seq 1 100); do xdotool search --name "— ZapDesigner" >/dev/null 2>&1 && break; sleep 0.2; done
xdotool windowfocus "$(xdotool search --name ZapDesigner | head -1)"
sleep 4

# Its own settings, so that the user's are neither read nor written; settings in memory, without dconf.
HOME=$home XDG_CONFIG_HOME=$home/config XDG_DATA_HOME=$home/data XDG_CACHE_HOME=$home/cache \
  GSETTINGS_BACKEND=memory orca --replace --debug-file="$out/orca-debug.log" >"$out/orca-run.log" 2>&1 &
pids+=($!)
# On a loaded machine it takes longer to start than any fixed pause.
for _ in $(seq 1 300); do grep -qa "Screen reader on" "$out/orca-debug.log" 2>/dev/null && break; sleep 0.2; done
sleep 4

: >"$out/orca.txt"
step() { # what is pressed, keys
  local from=0
  [ -f "$out/orca-debug.log" ] && from=$(wc -l <"$out/orca-debug.log")
  echo "# $1" >>"$out/orca.txt"
  shift
  xdotool key "$@"
  sleep 2.5
  tail -n +"$((from + 1))" "$out/orca-debug.log" | grep -a "SPEECH OUTPUT" | sed "s/^.*SPEECH OUTPUT: */  /; s/{'established.*//" >>"$out/orca.txt" || true
}
# F6 by its keycode: xdotool finds the F-keys on a level that adds Alt.
step "F6: the inspector" 72
step "Down" Down
step "Down" Down
step "F6: the status bar" 72
step "F6: the tools" 72
step "Right" Right
step "Tab" Tab
step "F6: the project" 72
step "Down" Down
step "F6: the canvas" 72
step "]: the first part" bracketright
step "space: selects it" space
kill -0 "${pids[0]}" 2>/dev/null || { echo "the app ended, see $out/orca-app.log" >&2; exit 1; }
# Orca leaves out the name of the tree a row is in; walk.py checks that one.
for said in "landmark Inspector" "Path: r_cc1" "part bar" "selected bar"; do
  grep -q "$said" "$out/orca.txt" || { echo "Orca did not say: $said" >&2; exit 1; }
done
cat "$out/orca.txt"
