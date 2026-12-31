#!/usr/bin/env python3
"""Checks edit-to-screen measurements against the M3 budget.

Input: JSON lines, one measurement each, as `crates/app/zap-desktop/scripts/bench-native.sh` prints them and as
`crates/app/zap-web/scripts/e2e.mjs --bench` writes them (`bench` of its results JSON):
`{"client": "desktop"|"browser", "project": "divider", "instance": "r_top", "moves": 20, "median_ms": 9.1,
"p95_ms": 14.0, "max_ms": 20.3, "reply_median_ms": 4.2}`. Also accepts a results JSON of e2e.mjs.

Budgets (median and 95th percentile, milliseconds) per project; projects without a budget are only listed.
Exit code 1 when a budgeted project is over budget, 2 on unreadable input.

Usage: check_edit_to_screen.py FILE... [--warn-only]
"""

import json
import sys

# One frame (16 ms) for the small designs; the medium generated
# design gets three frames, the large one is reported but not budgeted until elaboration is incremental.
BUDGETS = {
    "divider": (16.0, 33.0),
    "sensor-node": (16.0, 33.0),
    "bench-small": (16.0, 33.0),
    "bench-medium": (50.0, 100.0),
}


def read(paths):
    rows = []
    for path in paths:
        with open(path, encoding="utf-8") as f:
            text = f.read()
        try:
            whole = json.loads(text)
        except json.JSONDecodeError:
            whole = None
        if isinstance(whole, dict) and "checks" in whole:
            if whole.get("bench"):
                rows.append({"project": whole["project"], **whole["bench"]})
            continue
        for line in text.splitlines():
            if line.strip():
                rows.append(json.loads(line))
    return rows


def main(argv):
    warn_only = "--warn-only" in argv
    paths = [a for a in argv if a != "--warn-only"]
    if not paths:
        print(__doc__)
        return 2
    try:
        rows = read(paths)
    except (OSError, ValueError) as e:
        print(f"check_edit_to_screen: {e}", file=sys.stderr)
        return 2
    over = 0
    print(f"{'client':13} {'project':14} {'moves':>5} {'median':>8} {'p95':>8} {'max':>8} {'reply':>8}  budget")
    for r in rows:
        # A raw WebSocket client measures the server and transport only (no screen): listed, not budgeted.
        on_screen = r.get("client") in ("desktop", "browser")
        budget = BUDGETS.get(r.get("project", "")) if on_screen else None
        verdict = "-" if on_screen else "server only"
        if budget:
            ok = r["median_ms"] <= budget[0] and r["p95_ms"] <= budget[1]
            verdict = f"{'ok' if ok else 'OVER'} ({budget[0]:g}/{budget[1]:g})"
            over += 0 if ok else 1
        print(
            f"{r.get('client', '?'):13} {r.get('project', '?'):14} {r.get('moves', 0):5} "
            f"{r['median_ms']:8.1f} {r['p95_ms']:8.1f} {r['max_ms']:8.1f} {r.get('reply_median_ms', 0):8.1f}  {verdict}"
        )
    if over and not warn_only:
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
