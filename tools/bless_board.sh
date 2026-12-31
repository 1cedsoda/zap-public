#!/usr/bin/env bash
# Writes spec/boards/sensor-node again, from a copy of examples/sensor-node: tools/bless_board.sh [zap]. Look at the diff before
# committing it: this is what the board would be made from.
set -euo pipefail
cd "$(dirname "$0")/.."
zap=$(realpath "${1:-target/debug/zap}")
board=$PWD/spec/boards/sensor-node
mkdir -p tmp
work=$(mktemp -d "$PWD/tmp/board.XXXX")
trap "rm -r \"$work\"" EXIT
cp -r examples/sensor-node "$work/p"
cd "$work/p"
out=out/Proto
"$zap" build --context Proto
mkdir -p "$out/findings"
for command in check drc "export --fab --assembly jlcpcb --step"; do
  # shellcheck disable=SC2086
  "$zap" $command --context Proto --message-format json | grep "^{" > "$out/findings/${command%% *}.jsonl" || true
done
rm -rf "$board/fab" "$board/findings"
mkdir -p "$board/fab"
cp "$out"/*.netlist "$out"/*.step "$board/"
cp -r "$out/findings" "$board/"
find "$out/fab" -maxdepth 1 -type f ! -name "*.svg" ! -name "*.pdf" ! -name "*.zip" -exec cp {} "$board/fab/" \;
cd "$board/../../.."
python3 tools/board_compare.py --write-manifest "$board"
