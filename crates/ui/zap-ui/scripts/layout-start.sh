#!/usr/bin/env bash
# Starts zap-desktop on tmp/lay (the board, probe lines on stdout) for layout-divider.sh.
cd "$(dirname "$0")/../../../.."
export DISPLAY=:97
exec "${ZAP_DESKTOP:-target/debug/zap-desktop}" tmp/lay --listen 127.0.0.1:0 --view board --probe > tmp/lay-run.log 2>&1
