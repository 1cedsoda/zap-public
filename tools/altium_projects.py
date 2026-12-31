#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.11"
# dependencies = ["shapely==2.1.1"]
# ///
"""Import open hardware designed in Altium with `zap import altium` and hold the result against Altium's own files.

    cargo build -p zap && uv run tools/altium_projects.py [--zap target/debug/zap] [--only NAME ..] [--fetch-only] [--keep DIR]

The projects are not in the repository (they are large, and one is under a share-alike licence). Each file is fetched at a
fixed commit, checked against its SHA-256 in tools/altium_projects.json and kept in
${XDG_CACHE_HOME:-~/.cache}/zap-tools/altium. Needs the network the first time: `tools/gates.sh altium`.

Per project:
- nets: the pads that share a net in our copper files, which come from the schematic, are those that share one on the
  board as KiCad 10's importer reads it (tools/altium_nets/NAME.nets, one net per line). None of the projects has a
  netlist of its state: the wire list beside `hall` is of an earlier one, without U3 and R5;
- copper: per layer, what only one of our Gerbers and Altium's covers, in percent of Altium's area, stays below the limit
  in the table; every one of our pads lies on Altium's copper;
- check: `zap check` finds the errors in the table and no others.
Exit status 1 when a project fails, 2 when a file cannot be fetched.
"""

import argparse
import hashlib
import json
import os
import re
import subprocess
import sys
import tempfile
import urllib.parse
import urllib.request
from collections import Counter, defaultdict
from pathlib import Path

from shapely import affinity
from shapely.geometry import LineString, Point
from shapely.ops import unary_union

sys.path.insert(0, str(Path(__file__).resolve().parent))
import copper_check  # noqa: E402

REPO = Path(__file__).resolve().parent.parent
TABLE = REPO / "tools/altium_projects.json"
NETS = REPO / "tools/altium_nets"


def fetch(project, cache):
    """The folder with the files of a project, downloaded where they are not there."""
    root = cache / project["name"] / project["commit"][:12]
    for name, sha256 in project["files"].items():
        kept = root / name
        if kept.exists() and hashlib.sha256(kept.read_bytes()).hexdigest() == sha256:
            continue
        path = urllib.parse.quote(f"{project['folder']}/{name}")
        url = f"https://raw.githubusercontent.com/{project['repository']}/{project['commit']}/{path}"
        with urllib.request.urlopen(url, timeout=120) as response:
            data = response.read()
        found = hashlib.sha256(data).hexdigest()
        if found != sha256:
            raise OSError(f"{url} has the SHA-256 {found}, not {sha256}")
        kept.parent.mkdir(parents=True, exist_ok=True)
        partial = kept.with_name(f"{kept.name}.{os.getpid()}.partial")
        partial.write_bytes(data)
        partial.rename(kept)
    return root


def thermal(a):
    """The macro primitive 7: a ring with a gap across it both ways."""
    x, y, outer, inner, gap = a[:5]
    ring = Point(x, y).buffer(outer / 2, copper_check.QUARTER).difference(Point(x, y).buffer(inner / 2, copper_check.QUARTER))
    for ends in ([(x - outer, y), (x + outer, y)], [(x, y - outer), (x, y + outer)]):
        ring = ring.difference(LineString(ends).buffer(gap / 2, cap_style="flat"))
    return affinity.rotate(ring, a[5] if len(a) > 5 else 0, origin=(0, 0))


class AltiumLayer(copper_check.Layer):
    """A copper file of Altium: also in inches, with modal operations, thermals and planes drawn as what is not copper."""

    def __init__(self, path):
        self.unit, self.negative, self.operation = 1.0, "FilePolarity,Negative" in path.read_text(), "1"
        super().__init__(path)

    def extended(self, command):
        text = command.strip("%").replace("\n", "")
        if text.startswith("MOIN"):
            self.unit = 25.4
            self.scale *= self.unit
        elif text.startswith("AM") and re.search(r"\*7,", text):
            head, *body = [s for s in text.split("*") if s]
            self.macros[head[2:]] = [s for s in body]
        elif m := re.fullmatch(r"ADD(\d+)([^,*]+)(?:,([^*]*))?\*?", text):
            shape, width = self.aperture(m[2], m[3])
            self.apertures[int(m[1])] = (affinity.scale(shape, self.unit, self.unit, origin=(0, 0)), width and width * self.unit)
        elif not text.startswith(("LN", "IP", "OF", "SF", "LM", "LR0", "LS1")):
            super().extended(command)

    def aperture(self, template, params):
        body = self.macros.get(template, [])
        if not any(s.startswith("7,") for s in body):
            return copper_check.aperture(template, params, self.macros)
        return unary_union([thermal([float(v) for v in s.split(",")[1:]]) for s in body if s.startswith("7,")]), None

    def word(self, word):
        if re.fullmatch(r"G0?[123]", word):
            self.mode = int(word[-1])
            return
        if word in ("G70", "G71", "G90", "M00", "G54"):
            return
        word = re.sub(r"^G54", "", word)
        if m := re.search(r"[XYIJ].*D0?([123])$", word):
            self.operation = m[1]
        elif re.match(r"(?:G0?[123])?[XYIJ]", word):
            word += f"D0{self.operation}"
        super().word(word)




def listed(path):
    """The nets of a file with a net per line: its name, then its pads."""
    lines = [line.split() for line in path.read_text().splitlines() if line and not line.startswith("#")]
    return [{tuple(pad.rsplit(".", 1)) for pad in pads} for _, *pads in lines]


def joined(nets):
    return {frozenset(net) for net in nets if len(net) > 1}


def compare_nets(layers, expected):
    ours = defaultdict(set)
    for layer in layers:
        for ref, pin, net, *_ in layer.pads:
            if net not in ("", "N/C"):
                ours[net].add((ref, pin))
    ours, theirs = joined(ours.values()), joined(expected)
    text = lambda nets: "; ".join(sorted(" ".join(sorted(".".join(p) for p in net))[:160] for net in nets)[:4])
    wrong = []
    if missing := theirs - ours:
        wrong.append(f"{len(missing)} nets of theirs are not ours: {text(missing)}")
    if extra := ours - theirs:
        wrong.append(f"{len(extra)} nets of ours are not theirs: {text(extra)}")
    return wrong, f"{len(theirs & ours)} of {len(theirs)} nets equal"


def compare_copper(project, root, layers, board):
    wrong, line = [], []
    for layer, name in zip(layers, project["copper"], strict=True):
        their = AltiumLayer(root / name)
        theirs = unary_union(their.pieces)
        if their.negative:
            theirs = board.difference(theirs)
        ours = unary_union(layer.pieces)
        off = 100 * ours.symmetric_difference(theirs).area / theirs.area
        line.append(f"L{layer.function} {off:.1f}%")
        if off > project["differs"][layer.function - 1]:
            wrong.append(f"layer {layer.function}: {off:.2f} % of the copper differs")
        # On inner layers Altium leaves out the pads that nothing joins.
        if layer.function in (1, len(layers)):
            reach = theirs.buffer(0.01)
            bare = [f"{ref}.{pin}" for ref, pin, _, _, point in layer.pads if not reach.contains(point)]
            if bare:
                wrong.append(f"layer {layer.function}: {len(bare)} pads are not on their copper: {' '.join(bare[:8])}")
    return wrong, "copper differs by " + ", ".join(line) if line else "no copper files"


def run(zap, *args):
    return subprocess.run([zap, *map(str, args)], capture_output=True, text=True, cwd=REPO)


def check(project, root, zap, out):
    done = run(zap, "import", "altium", root / project["project"], "--out", out)
    if done.returncode != 0:
        return [f"zap import ended with {done.returncode}: {done.stderr.strip()[-400:]}"], "not imported"
    wrong, line = [], []
    checked = run(zap, "check", out)
    errors = dict(sorted(Counter(re.findall(r"^error\[([\w.]+)\]", checked.stdout + checked.stderr, re.M)).items()))
    line.append(f"{sum(errors.values())} errors")
    if errors != project["errors"]:
        wrong.append(f"zap check finds {errors}, expected {project['errors']}")
    done = run(zap, "export", "--with-errors", out, "--fab", out / "fab")
    if done.returncode != 0:
        return [*wrong, f"zap export ended with {done.returncode}: {done.stderr.strip()[-400:]}"], "; ".join(line)
    files = [p for p in (out / "fab").glob("*.gbr") if "FileFunction,Copper," in p.read_text()]
    layers = sorted(map(copper_check.Layer, files), key=lambda layer: layer.function)
    if len(layers) != project["layers"]:
        wrong.append(f"{len(layers)} copper layers, expected {project['layers']}")
    for found, said in (
        compare_nets(layers, listed(NETS / f"{project['name']}.nets")),
        compare_copper(project, root, layers, edge(out / "fab")) if project.get("copper") else ([], "no copper files"),
    ):
        wrong += found
        line.append(said)
    return wrong, "; ".join(line)


def edge(fab):
    """The board inside its edge: the largest ring that the outline file draws."""
    from shapely.ops import polygonize

    text = next(fab.glob("*Edge_Cuts.gbr")).read_text()
    lines, at, mode = [], (0.0, 0.0), 1
    for m in re.finditer(r"(?:(G0[123])\*?)?X(-?\d+)Y(-?\d+)(?:I(-?\d+)J(-?\d+))?D0([12])\*|(G0[123])\*", text):
        mode = int((m[1] or m[7] or f"G0{mode}")[2])
        if m[7]:
            continue
        end = (int(m[2]) / 1e6, int(m[3]) / 1e6)
        if m[6] == "1" and end != at:
            curve = [at, end]
            if mode != 1:
                curve = copper_check.arc(at, end, (at[0] + int(m[4]) / 1e6, at[1] + int(m[5]) / 1e6), mode == 3)
            lines.append(LineString(curve))
        at = end
    return max(polygonize(unary_union(lines)), key=lambda ring: ring.area)


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--zap", type=Path, default=REPO / "target/debug/zap")
    parser.add_argument("--only", nargs="+", metavar="NAME", help="these projects alone")
    parser.add_argument("--fetch-only", action="store_true", help="download the files and print their folders")
    parser.add_argument("--keep", type=Path, help="write the imported projects here")
    args = parser.parse_args()
    projects = json.loads(TABLE.read_text())
    if args.only:
        projects = [p for p in projects if p["name"] in args.only]
    cache = Path(os.environ.get("XDG_CACHE_HOME") or Path.home() / ".cache") / "zap-tools/altium"
    try:
        roots = [fetch(project, cache) for project in projects]
    except OSError as e:
        print(f"altium_projects.py: {e}", file=sys.stderr)
        return 2
    if args.fetch_only:
        for project, root in zip(projects, roots):
            print(f"{project['name']}\t{root}")
        return 0
    if "ZAP_OCCT" not in os.environ:
        print("altium_projects.py: no engine: export ZAP_OCCT=$(tools/occt.sh)", file=sys.stderr)
        return 2
    failed = 0
    for project, root in zip(projects, roots):
        with tempfile.TemporaryDirectory(prefix="zap-altium-") as scratch:
            out = (args.keep.resolve() if args.keep else Path(scratch)) / project["name"]
            try:
                wrong, line = check(project, root, args.zap.resolve(), out)
            except copper_check.Unreadable as e:
                wrong, line = [str(e)], "not compared"
        failed += bool(wrong)
        print(f"{'FAIL' if wrong else 'ok  '} {project['name']}: {line}", flush=True)
        for reason in wrong:
            print(f"     {reason}", flush=True)
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
