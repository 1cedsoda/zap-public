#!/usr/bin/env bash
# Screenshots of every gallery page in light and dark on X11 (Xvfb; Mesa lavapipe when there is no GPU).
# Usage: shots-x11.sh <gallery binary> <out dir> [pages...]
# Needs an X server on $DISPLAY (e.g. `Xvfb :91 -screen 0 1500x1000x24`), xdotool and ffmpeg.
# Writes <out>/native-<page>-<theme>.png and <out>/native-<page>-<theme>.log.
set -u
bin=$1 out=$2
shift 2
pages=${*:-layout data inputs overlays dialog palette display}
mkdir -p "$out"
status=0
for theme in light dark; do
  for page in $pages; do
    name="native-$page-$theme"
    timeout 30 "$bin" --page "$page" --theme "$theme" >"$out/$name.log" 2>&1 &
    pid=$!
    wid=""
    for _ in $(seq 1 60); do
      wid=$(xdotool search --name "zap-ui gallery" 2>/dev/null | head -1)
      [ -n "$wid" ] && break
      sleep 0.25
    done
    if [ -z "$wid" ]; then
      echo "$name: no window" | tee -a "$out/$name.log"
      status=1
      kill "$pid" 2>/dev/null
      wait "$pid" 2>/dev/null
      continue
    fi
    # Without a window manager nobody gives the window keyboard focus.
    xdotool windowfocus "$wid" 2>/dev/null
    sleep "${SETTLE:-4}"
    read -r x y w h < <(xdotool getwindowgeometry --shell "$wid" | awk -F= '/^X=/{x=$2}/^Y=/{y=$2}/^WIDTH=/{w=$2}/^HEIGHT=/{h=$2}END{print x, y, w, h}')
    ffmpeg -loglevel error -y -f x11grab -video_size "${w}x${h}" -i "$DISPLAY+$x,$y" -frames:v 1 "$out/$name.png"
    echo "$name: ${w}x${h}"
    kill "$pid" 2>/dev/null
    wait "$pid" 2>/dev/null
  done
done
exit $status
