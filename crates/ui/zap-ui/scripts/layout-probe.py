"""Screen points for layout-divider.sh and schedit-rc.sh from the desktop's probe lines (tmp/lay-run.log, the board;
others by PROBE_LOG and PROBE_VIEW). PROBE_KIND: only anchors of this kind (`net`).

`anchor NAME`: the window point that picks NAME (a pad `r_top.b`, a part `r_top`) in the last board frame.
`point X Y`: the window point of the board point (X, Y) in millimetres, from the last board frame's
anchors (a plan camera: one scale, y up).
"""
import json
import os
import sys

frames = []
with open(os.environ.get("PROBE_LOG", "tmp/lay-run.log"), encoding="utf-8", errors="replace") as log:
    for line in log:
        if line.startswith("[zap-probe] ") and '"frame"' in line:
            frame = json.loads(line[len("[zap-probe] "):])["frame"]
            if frame["view"] == os.environ.get("PROBE_VIEW", "board") and frame["anchors"]:
                frames.append(frame)
anchors = frames[-1]["anchors"]
if sys.argv[1] == "anchor":
    a = next(a for a in anchors if a["name"] == sys.argv[2] and a["kind"] == os.environ.get("PROBE_KIND", a["kind"]))
    print(round(a["x"]), round(a["y"]))
else:
    a = anchors[0]
    b = max(anchors, key=lambda o: abs(o["wx"] - a["wx"]))
    scale = (b["x"] - a["x"]) / (b["wx"] - a["wx"])  # pixels per nm
    x = a["x"] + (float(sys.argv[2]) * 1e6 - a["wx"]) * scale
    y = a["y"] - (float(sys.argv[3]) * 1e6 - a["wy"]) * scale
    print(round(x), round(y))
