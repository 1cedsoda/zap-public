#!/usr/bin/env bash
cd "$(dirname "$0")/../../../.."
export DISPLAY=:97
exec "${ZAP_DESKTOP:-target/debug/zap-desktop}" tmp/rc --listen 127.0.0.1:0 --view schematic --probe > tmp/desk-run.log 2>&1
