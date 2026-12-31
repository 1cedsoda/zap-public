#!/usr/bin/env bash
# Prints the path of the Open CASCADE program that imports STEP files for `zap` and its tests (`ZAP_OCCT`), and
# gets a user-local copy without root where there is none: tools/occt/zap_occt.py on the pinned Python binding of
# Open CASCADE (cadquery-ocp-novtk, 70 MB to download, 380 MB unpacked), in an environment of its own.
#
#   export ZAP_OCCT=$(tools/occt.sh)
#   tools/occt.sh --find       only look, download nothing
#
# Order: $ZAP_OCCT, `zap-occt` on PATH, ${XDG_CACHE_HOME:-~/.cache}/zap-tools/occt/<hash of the program and its
# requirements>. Exit status 1 with the reason on standard error when there is no engine. Needs uv.
#
# Open CASCADE is LGPL: it runs as a program of its own, is never linked into zap and never shipped with it.
set -euo pipefail

if [ -n "${ZAP_OCCT:-}" ]; then
  [ -x "$ZAP_OCCT" ] || { echo "ZAP_OCCT=$ZAP_OCCT is no program" >&2; exit 1; }
  echo "$ZAP_OCCT"
  exit 0
fi
if command -v zap-occt >/dev/null; then
  command -v zap-occt
  exit 0
fi

source=$(cd "$(dirname "${BASH_SOURCE[0]}")/occt" && pwd)
version=$(cat "$source/zap_occt.py" "$source/requirements.txt" | python3 -c \
  'import hashlib, sys; print(hashlib.sha256(sys.stdin.buffer.read()).hexdigest()[:16])')
home=${XDG_CACHE_HOME:-$HOME/.cache}/zap-tools/occt
if [ -x "$home/$version/zap-occt" ]; then
  echo "$home/$version/zap-occt"
  exit 0
fi
[ "${1:-}" = "--find" ] && { echo "no zap-occt: set ZAP_OCCT or run tools/occt.sh" >&2; exit 1; }
command -v uv >/dev/null || { echo "no zap-occt and no uv to fetch it: install uv or set ZAP_OCCT" >&2; exit 1; }

# Built beside its place and renamed, so a broken download or a parallel run never leaves half a copy. The
# environment itself stays where it was made: its paths are absolute.
mkdir -p "$home"
copy=$(mktemp -d "$home/copy.XXXXXX")
log=$copy/install.log
{ uv venv --quiet --python 3.13 "$copy/venv" &&
  uv pip install --quiet --python "$copy/venv/bin/python" --require-hashes --only-binary :all: \
    -r "$source/requirements.txt" &&
  cp "$source/zap_occt.py" "$copy/zap_occt.py"; } >"$log" 2>&1 ||
  { cat "$log" >&2; rm -rf "$copy"; exit 1; }
mkdir "$copy/bin"
cat >"$copy/bin/zap-occt" <<SH
#!/bin/sh
exec '$copy/venv/bin/python' -I '$copy/zap_occt.py' "\$@"
SH
chmod +x "$copy/bin/zap-occt"
"$copy/bin/zap-occt" --version >"$log" 2>&1 || { cat "$log" >&2; rm -rf "$copy"; exit 1; }
mkdir -p "$home/$version"
mv "$copy/bin/zap-occt" "$home/$version/zap-occt"
echo "$home/$version/zap-occt"
