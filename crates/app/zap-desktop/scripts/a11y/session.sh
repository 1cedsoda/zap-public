#!/usr/bin/env bash
# Runs a command in a private accessibility session: its own Xvfb, D-Bus session bus and AT-SPI bus with the
# registry, so that nothing of the user's desktop or systemd session is touched.
# Usage: session.sh <work dir> <command> [args...]
# Needs Xvfb, at-spi2-core and a dbus-daemon ($DBUS_DAEMON; where only dbus-broker is installed, unpack the
# distribution's dbus-daemon package: `apt-get download dbus-daemon && dpkg -x dbus-daemon_*.deb root`).
set -eu
work=$(mkdir -p "$1" && cd "$1" && pwd)
shift
here=$(cd "$(dirname "$0")" && pwd)
daemon=${DBUS_DAEMON:-$(command -v dbus-daemon || true)}
[ -x "$daemon" ] || { echo "no dbus-daemon; set DBUS_DAEMON" >&2; exit 1; }

# Unix socket paths are limited to 107 bytes, which a worktree path can exceed.
run=$(mktemp -d "${XDG_RUNTIME_DIR:-/tmp}/zap-a11y.XXXXXX")
pids=()
finish() {
  for ((i = ${#pids[@]} - 1; i >= 0; i--)); do kill "${pids[$i]}" 2>/dev/null || true; done
  rm -rf "$run"
}
trap finish EXIT
trap 'exit 130' INT TERM

bus_config() { # type, socket
  cat <<XML
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN" "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>$1</type>
  <listen>unix:path=$2</listen>
  <auth>EXTERNAL</auth>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>
XML
}
await() { for _ in $(seq 1 100); do [ -S "$1" ] && return; sleep 0.05; done; echo "no socket $1" >&2; exit 1; }

export XDG_RUNTIME_DIR=$run
bus_config session "$run/session" >"$run/session.conf"
bus_config accessibility "$run/atspi" >"$run/atspi.conf"

exec 3>"$run/display"
Xvfb -displayfd 3 -screen 0 1400x900x24 -nolisten tcp >"$work/xvfb.log" 2>&1 &
pids+=($!)
for _ in $(seq 1 100); do [ -s "$run/display" ] && break; sleep 0.05; done
export DISPLAY=:$(cat "$run/display")
unset WAYLAND_DISPLAY

"$daemon" --config-file="$run/session.conf" --nofork >"$work/session-bus.log" 2>&1 &
pids+=($!)
await "$run/session"
"$daemon" --config-file="$run/atspi.conf" --nofork >"$work/atspi-bus.log" 2>&1 &
pids+=($!)
await "$run/atspi"
export DBUS_SESSION_BUS_ADDRESS=unix:path=$run/session AT_SPI_BUS_ADDRESS=unix:path=$run/atspi
/usr/bin/python3 "$here/bus.py" >"$work/a11y-bus.log" 2>&1 &
pids+=($!)
for _ in $(seq 1 100); do grep -q ready "$work/a11y-bus.log" && break; sleep 0.05; done
# Started here, not by the bus: its service file asks for gnome-session, which a private session has not.
/usr/libexec/at-spi2-registryd >"$work/registry.log" 2>&1 &
pids+=($!)

"$@"
