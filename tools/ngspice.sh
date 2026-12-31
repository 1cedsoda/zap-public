#!/usr/bin/env bash
# Prints the path of the ngspice program the engine tests and `zap` use (`ZAP_NGSPICE`), and gets a user-local
# copy without root where none is installed: the distribution's package, unpacked, never installed.
#
#   export ZAP_NGSPICE=$(tools/ngspice.sh)
#   tools/ngspice.sh --find       only look, download nothing
#
# Order: $ZAP_NGSPICE, `ngspice` on PATH, the user-local copy in ${XDG_CACHE_HOME:-~/.cache}/zap-tools/ngspice.
# Exit status 1 with the reason on standard error when there is no engine. CI installs the package instead.
set -euo pipefail

if [ -n "${ZAP_NGSPICE:-}" ]; then
  [ -x "$ZAP_NGSPICE" ] || { echo "ZAP_NGSPICE=$ZAP_NGSPICE is no program" >&2; exit 1; }
  echo "$ZAP_NGSPICE"
  exit 0
fi
if command -v ngspice >/dev/null; then
  command -v ngspice
  exit 0
fi

home=${XDG_CACHE_HOME:-$HOME/.cache}/zap-tools/ngspice
if [ -x "$home/bin/ngspice" ]; then
  echo "$home/bin/ngspice"
  exit 0
fi
[ "${1:-}" = "--find" ] && { echo "no ngspice: install it, set ZAP_NGSPICE, or run tools/ngspice.sh" >&2; exit 1; }
for tool in apt-get dpkg-deb; do
  command -v $tool >/dev/null || { echo "no ngspice and no $tool to fetch it: install ngspice or set ZAP_NGSPICE" >&2; exit 1; }
done

# One directory per attempt, so a broken download or a parallel run never touches a working copy.
mkdir -p "$home/bin"
copy=$(mktemp -d "$home/copy.XXXXXX")
(cd "$copy" && apt-get download ngspice >fetch.log 2>&1) || { cat "$copy/fetch.log" >&2; exit 1; }
dpkg-deb -x "$copy"/ngspice_*.deb "$copy"
missing=$(ldd "$copy/usr/bin/ngspice" | awk '/not found/ {print $1}' | tr '\n' ' ')
[ -z "$missing" ] || { echo "ngspice needs libraries this machine lacks: $missing" >&2; exit 1; }

# The package names its code models by their installed paths.
spinit=$copy/usr/share/ngspice/scripts/spinit
awk -v root="$copy" '{ gsub(" /usr/lib/", " " root "/usr/lib/"); print }' "$spinit" >"$copy/spinit"
mv "$copy/spinit" "$spinit"
cat >"$copy/ngspice" <<SH
#!/bin/sh
SPICE_LIB_DIR='$copy/usr/share/ngspice' exec '$copy/usr/bin/ngspice' "\$@"
SH
chmod +x "$copy/ngspice"
mv "$copy/ngspice" "$home/bin/ngspice"
echo "$home/bin/ngspice"
