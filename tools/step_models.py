#!/usr/bin/env python3
"""Import STEP models of manufacturers with `zap model` and compare what comes out with what is known of the parts.

    export ZAP_OCCT=$(tools/occt.sh)
    cargo build -p zap && tools/step_models.py [--zap target/debug/zap] [--png DIR] [--fetch-only]

The files are not in the repository: their terms do not allow passing them on (or do not say). Each is fetched from
the manufacturer, checked against its SHA-256 and kept in ${XDG_CACHE_HOME:-~/.cache}/zap-tools/step-models. A
manufacturer that replaces a file shows as a wrong hash: look at the new file, then change the entry.

Per model: it imports, a second run takes it from the cache (the engine is replaced by one that cannot import),
its size is the part's, and it rests on the right plane with its body above the board. Needs the network the
first time, so it is not part of tools/gates.sh's default stages: `tools/gates.sh step`.
Exit status 1 when a model fails, 2 when one cannot be fetched.
"""

import argparse
import hashlib
import io
import json
import os
import subprocess
import sys
import tempfile
import time
import urllib.request
import zipfile
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent

WURTH = "https://www.we-online.com/components/products/download/"
ESPRESSIF = (
    "https://raw.githubusercontent.com/espressif/kicad-libraries/d5b68fd9269c639b3a60681e00b91df33b4db4a3/"
    "3dmodels/espressif.3dshapes/"
)

# `size`: the placed model along x, y and z in mm; `seat`: the plane it rests on, in the file's coordinates;
# `below`: how far it reaches through the board. Read off the drawings in the datasheets and the files themselves.
MODELS = [
    {
        "name": "wurth-61300411121",
        "what": "Würth Elektronik WR-PHD pin header 1x4, 2.54 mm, through-hole",
        "url": WURTH + "61300411121%20(rev1).stp",
        "sha256": "6ecaa187a23acb50dd74696f8cb8d89fc122a8aba643f79c8633e6903b2bc26f",
        "up": "+y",
        "rests_on": "housing",
        "size": [10.16, 2.54, 11.54],
        "seat": -1.27,
        "below": 3.0,
        "on": {"part": "j_uart", "pads": 4},
    },
    {
        "name": "wurth-629722000214",
        "what": "Würth Elektronik WR-COM USB 2.0 type C receptacle, contacts on the surface, shield through the board",
        "url": WURTH + "629722000214%20%28rev1%29.stp",
        "sha256": "8fbb54dbe555f673d944be50e8708517ed9735d6cc9a3e0d4b6a7b4eb8760092",
        "up": "+z",
        "rests_on": "contacts",
        "size": [9.58, 7.71, 4.16],
        "seat": -1.68,
        "below": 0.9,
    },
    {
        "name": "espressif-esp32-c3-wroom-02",
        "what": "Espressif ESP32-C3-WROOM-02 module, castellated",
        "url": ESPRESSIF + "ESP32-C3-WROOM-02.STEP",
        "sha256": "a8d12f6f5b7420c5c02cb684d97c8b44a8508b12477cbc7060ba25d64ff87ed8",
        "up": "+z",
        "rests_on": "housing",
        "size": [18.0, 20.0, 3.2],
        "seat": 0.0,
        "below": 0.0,
    },
    {
        "name": "raspberry-pi-pico",
        "what": "Raspberry Pi Pico board, castellated (AP203, without colours)",
        "url": "https://datasheets.raspberrypi.com/pico/Pico-R3-step.zip",
        "sha256": "4008e557bd80d75119872d10460d9f30f2e0faf210606d058bbe78cd6598c931",
        "member": "Pico-R3.step",
        "up": "+y",
        "rests_on": "housing",
        "size": [21.0, 52.3, 3.73],
        "seat": -0.5,
        "below": 0.0,
    },
]


def fetch(model, cache):
    """The path of the model's STEP file, downloaded if it is not there."""
    kept = cache / f"{model['sha256']}{'.zip' if 'member' in model else '.step'}"
    if not kept.exists():
        # Some of the servers answer only what looks like a browser.
        request = urllib.request.Request(model["url"], headers={"User-Agent": "Mozilla/5.0 (X11; Linux x86_64)"})
        with urllib.request.urlopen(request, timeout=120) as response:
            data = response.read()
        found = hashlib.sha256(data).hexdigest()
        if found != model["sha256"]:
            raise OSError(f"{model['url']} has the SHA-256 {found}, not {model['sha256']}")
        partial = kept.with_suffix(f".{os.getpid()}.partial")
        partial.write_bytes(data)
        partial.rename(kept)
    if "member" not in model:
        return kept
    step = cache / f"{model['sha256']}.step"
    if not step.exists():
        with zipfile.ZipFile(io.BytesIO(kept.read_bytes())) as archive:
            step.write_bytes(archive.read(model["member"]))
    return step


def run(zap, args, engine=None):
    env = dict(os.environ)
    if engine:
        env["ZAP_OCCT"] = str(engine)
    start = time.monotonic()
    done = subprocess.run([zap, "model", *map(str, args), "--json"], capture_output=True, text=True, env=env, cwd=REPO)
    if done.returncode != 0:
        raise ValueError(f"zap model ended with {done.returncode}: {done.stderr.strip()}")
    return json.loads(done.stdout), time.monotonic() - start


def version_only(directory):
    """An engine that says its version and cannot import, so a result can only come from the cache."""
    engine = directory / "version-only"
    real = os.environ["ZAP_OCCT"]
    engine.write_text(f'#!/bin/sh\n[ "$1" = --version ] && exec \'{real}\' --version\necho "asked to import" >&2\nexit 1\n')
    engine.chmod(0o755)
    return engine


def check(model, step, zap, scratch, png):
    """What is wrong with the import, and a line about it."""
    wrong = []
    args = [step, "--up", model["up"], "--cache", scratch / "models", "--mesh", scratch / "mesh.json"]
    if png:
        args += ["--png", png / f"{model['name']}.png"]
    first, cold = run(zap, args)
    mesh = json.loads((scratch / "mesh.json").read_text())
    again, warm = run(zap, args[:5], version_only(scratch))
    if again != first:
        wrong.append("the cached model gives another result")

    size = [v / 1e6 for v in first["size"]]
    if any(abs(a - b) > 0.02 for a, b in zip(size, model["size"])):
        wrong.append(f"the size is {size}, expected {model['size']}")
    if first["rests_on"] != model["rests_on"] or abs(first["seat"] / 1e6 - model["seat"]) > 0.011:
        wrong.append(f"it rests on {first['rests_on']} at {first['seat'] / 1e6}")
    # The placement moves the seating plane to 0: what is below is what reaches through the board.
    axis, sign = "xyz".index(model["up"][1]), 1 if model["up"][0] == "+" else -1
    lowest = min(sign * p[axis] for part in mesh["parts"] for p in part["positions"]) + first["pose"]["at"][2]
    if abs(-lowest / 1e6 - model["below"]) > 0.02:
        wrong.append(f"it reaches {-lowest / 1e6} mm below the seating plane, expected {model['below']}")

    if on := model.get("on"):
        args = [step, "--project", REPO / "examples/sensor-node", "--on", on["part"], "--cache", scratch / "models"]
        if png:
            args += ["--png", png / f"{model['name']}-on-{on['part']}.png"]
        laid, _ = run(zap, args)
        pins = laid["pins"]
        if (pins["matched"], pins["pads"], pins["extra"]) != (on["pads"], on["pads"], 0) or laid["up"] != model["up"]:
            wrong.append(f"on {on['part']}: {pins}, {laid['up']} up")
    colors = len({tuple(p["color"]) for p in mesh["parts"] if p["color"]})
    line = (
        f"{first['parts']} parts, {first['triangles']} triangles, {colors} colours, drawn in {'/'.join(first['units'])}, "
        f"rests on {first['rests_on']} at {first['seat'] / 1e6:.3f} mm; {cold:.1f} s, cached {warm:.1f} s"
    )
    return wrong, "; ".join([line, *first["notes"]])


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--zap", type=Path, default=REPO / "target/debug/zap")
    parser.add_argument("--png", type=Path, help="also render every model into this directory")
    parser.add_argument("--fetch-only", action="store_true", help="download the files and print their paths")
    args = parser.parse_args()
    cache = Path(os.environ.get("XDG_CACHE_HOME") or Path.home() / ".cache") / "zap-tools/step-models"
    cache.mkdir(parents=True, exist_ok=True)
    try:
        files = [fetch(model, cache) for model in MODELS]
    except OSError as e:
        print(f"step_models.py: {e}", file=sys.stderr)
        return 2
    if args.fetch_only:
        for model, step in zip(MODELS, files):
            print(f"{model['name']}\t{step}")
        return 0
    if "ZAP_OCCT" not in os.environ:
        print("step_models.py: no engine: export ZAP_OCCT=$(tools/occt.sh)", file=sys.stderr)
        return 2
    png = args.png.resolve() if args.png else None
    failed = 0
    for model, step in zip(MODELS, files):
        with tempfile.TemporaryDirectory(prefix="zap-step-") as scratch:
            try:
                wrong, line = check(model, step, args.zap.resolve(), Path(scratch), png)
            except ValueError as e:
                wrong, line = [str(e)], "not imported"
        failed += bool(wrong)
        print(f"{'FAIL' if wrong else 'ok  '} {model['name']}: {line}")
        for reason in wrong:
            print(f"     {reason}")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
