export DISPLAY=:97
OUT=${OUT:-tmp/shots}
g(){ ffmpeg -loglevel error -y -f x11grab -video_size 1400x900 -i :97+0,0 -frames:v 1 "$OUT/$1.png"; echo "shot $1"; }
# Screen pixel of a sheet point in mm (the empty sheet's camera: origin at the canvas centre, 20 px/mm).
CX=684; CY=336
sx(){ python3 -c "print(round($CX + $1 * 20))"; }
sy(){ python3 -c "print(round($CY - $1 * 20))"; }
at(){ xdotool mousemove "$(sx "$1")" "$(sy "$2")"; sleep 0.3; }
clickat(){ at "$1" "$2"; xdotool click 1; sleep "${3:-0.6}"; }
start(){
  systemd-run --user --unit=agent-schedit-app -p RuntimeMaxSec=24h --setenv=PATH="$PATH" --setenv=HOME="$HOME" --setenv=ZAP_DESKTOP="${ZAP_DESKTOP:-target/debug/zap-desktop}" --setenv=XDG_CONFIG_HOME="$PWD/tmp/xdg" "$PWD/crates/ui/zap-ui/scripts/schedit-start.sh" >/dev/null
  for _ in $(seq 1 60); do wid=$(xdotool search --name ZapDesigner 2>/dev/null | head -1); [ -n "$wid" ] && break; sleep 0.25; done
  xdotool windowfocus "$wid"; sleep 8
}
insert(){ # search value
  xdotool key a; sleep 1.5; xdotool type --delay 40 "$1"; xdotool key Return; sleep 0.8
  xdotool type --delay 40 "$2"; sleep 0.3; xdotool key ctrl+Return; sleep 0.8
}
