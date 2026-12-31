#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.11"
# dependencies = ["shapely==2.1.2"]
# ///
"""Hold what `zap library add` makes of KiCad's official libraries against KiCad itself.

    uv run tools/library_check.py convert [--zap target/debug/zap] [--only REGEX] [--batch 400]
    uv run tools/library_check.py render [--zap target/debug/zap] [--sample 200] [--seed 1] [--ids FILE]
    uv run tools/library_check.py symbols [--zap target/debug/zap] [--sample 300] [--seed 1]

`convert` takes over every part and every land pattern, in projects of `--batch` ids each, runs `zap check` on each
project with every module instantiated, and counts: what could not be converted, what is `checked` and what only
`imported`, the losses by kind, the errors of the check by code.

`render` draws a sample of the land patterns twice, at the same places: by Zap (`zap export --fab`), and by KiCad from its
own files (pcbnew and kicad-cli of the image `kicad/kicad`, in docker, without a network). Each Gerber and drill layer is
read into areas, and per land pattern and layer the area in one and not in the other is what differs. More than a line of
`--slack` around the shapes is a difference.

`symbols` does the same for the parts that have a drawing of their own: the lines of `zap view --schematic` against those of
`kicad-cli sym export`, without their widths. A box with the names of its pins is not compared: Zap draws its own.
Both use the user's cache of the libraries; the first run fetches them. Everything is written to tmp/library-check.
Exit status 1 when something fails or differs, 2 when a tool is missing.
"""

import argparse
import json
import math
import os
import random
import re
import shutil
import subprocess
import sys
from collections import Counter, defaultdict
from pathlib import Path

from shapely import STRtree, affinity
from shapely.geometry import LineString, Point, Polygon, box
from shapely.ops import unary_union

sys.path.insert(0, str(Path(__file__).resolve().parent))
from copper_check import Layer, read_drill  # noqa: E402

REPO = Path(__file__).resolve().parent.parent
OUT = REPO / "tmp" / "library-check"
IMAGE = "kicad/kicad:10.0"
# As this user, so that the next run can clear what it wrote.
DOCKER = ["docker", "run", "--rm", "--network=none", "--user", f"{os.getuid()}:{os.getgid()}", "-e", "HOME=/tmp"]
# mm between the places of two land patterns: KiCad's largest are about this wide.
PITCH = 120.0
# The width of designators in the target of the test project: nothing else is drawn with it, so they can be left out.
DESIGNATOR = 0.1503
# A sheet draws a lead shorter by this (mm): the rest comes with the wire. One that is no longer has none.
HALF_SQUARE = 1.28
# Half the width (mm) below which a difference is that of chords.
SLIVER = 0.001
LAYERS = {
    "F.Cu": "copper top",
    "B.Cu": "copper bottom",
    "F.Mask": "mask top",
    "B.Mask": "mask bottom",
    "F.Paste": "paste top",
    "B.Paste": "paste bottom",
    "F.SilkS": "silk top",
    "B.SilkS": "silk bottom",
}

# Runs inside the image: a board with the footprints at their places, as KiCad draws it.
REFERENCE = r"""
import json, pcbnew, subprocess
places = json.load(open("/work/places.json"))
board = pcbnew.BOARD()
board.GetDesignSettings().m_SolderMaskExpansion = 0
for library, name, x, y in places:
    f = pcbnew.FootprintLoad(f"/footprints/{library}.pretty", name)
    for field in f.GetFields():
        field.SetVisible(False)
    f.SetPosition(pcbnew.VECTOR2I(pcbnew.FromMM(x), pcbnew.FromMM(-y)))
    board.Add(f)
pcbnew.SaveBoard("/work/reference.kicad_pcb", board)
for args in (
    ["gerbers", "--no-protel-ext", "--layers", "LAYERS"],
    ["drill", "--excellon-separate-th", "--excellon-oval-format", "route"],
):
    subprocess.run(["kicad-cli", "pcb", "export", *args, "-o", "/work/kicad/", "/work/reference.kicad_pcb"], check=True)
"""


def index():
    """The folder and release of the kept libraries, and kind, id and path of every entry."""
    cache = Path(os.environ.get("XDG_CACHE_HOME") or Path.home() / ".cache")
    base = Path(os.environ.get("ZAP_PACKAGES") or cache / "zap" / "packages").parent / "libraries"
    files = sorted(base.glob("kicad-*.index"))
    if not files:
        sys.exit(f"no index in {base}: run `zap library fetch`")
    rows = [line.split("\t") for line in files[-1].read_text().splitlines()[1:]]
    release = files[-1].stem.removeprefix("kicad-")
    return base, release, [(r[0], r[1], r[2]) for r in rows]


def pins_of():
    """How many pins or pads each entry has."""
    base, release, _ = index()
    rows = (line.split("\t") for line in (base / f"kicad-{release}.index").read_text().splitlines()[1:])
    return {r[1]: int(r[5]) for r in rows}


def batches(ids, most, pins):
    """The ids in lists of at most `most`, with fewer where they have many pins: a check takes as long as its nets."""
    out, sum_ = [], 0
    for id_ in ids:
        if out and (len(out) == most or sum_ + pins[id_] > 4000):
            yield out
            out, sum_ = [], 0
        out.append(id_)
        sum_ += pins[id_]
    if out:
        yield out

def project(at, name):
    shutil.rmtree(at, ignore_errors=True)
    (at / "src").mkdir(parents=True)
    (at / "zap.toml").write_text(f'[package]\nname = "{name}"\n')
    (at / "src" / "main.zap").write_text("module Main() { }\n")


def add(zap, at, ids):
    """The ids with the path of their module, and what was said about each."""
    run = subprocess.run([zap, "library", "add", "--project", at, *ids], capture_output=True, text=True)
    if run.returncode != 0 and "status " not in run.stdout:
        return None, run.stderr
    blocks = re.split(r"(?<=\n)(?=wrote |not found|does not fit|not carried over|status )", run.stdout)
    said, out = [], []
    for block in blocks:
        for line in block.splitlines():
            if m := re.match(r"use (\w+(?:::\w+)+)$", line):
                out.append((m[1], said))
                said = []
            else:
                said.append(line)
    if len(out) != len(ids):
        return None, f"{len(ids)} ids, {len(out)} modules\n{run.stderr}"
    return dict(zip(ids, out)), run.stderr


# --- convert ------------------------------------------------------------------------------------------------


def checked(zap, at, kind, paths):
    """The findings of `zap check` on a design with each of the modules, as (severity and code, what it says)."""
    uses, lets = [], []
    for i, path in enumerate(paths):
        file, name = path.split("::")[-2:]
        uses.append(f"use {path.rsplit('::', 1)[0]}")
        if kind == "part":
            lets.append(f"  let u{i} = {file}::{name}() {{ _: nc }}")
        else:
            lets.append(f"  let u{i} = Land(package: Custom({file}::{name}()))")
    head = "" if kind == "part" else "use std::package::*\ncomponent Land(package: Package) { }\n"
    main = "\n".join(uses) + "\n" + head + "module Main() {\n" + "\n".join(lets) + "\n}\n"
    (at / "src" / "main.zap").write_text(main)
    run = subprocess.run([zap, "check", at, "--message-format", "json"], capture_output=True, text=True)
    out = []
    for line in (run.stdout + run.stderr).splitlines():
        if line.startswith("{"):
            found = json.loads(line)
            where = (found.get("location") or {}).get("file") or found.get("path")
            out.append((f"{found['severity']} {found['code']}", f"{found['message']} ({where})"))
    # Many large parts in one design are more than a build may compute; no design has them.
    if len(paths) > 1 and any(key == "error eval.budget" for key, _ in out):
        half = len(paths) // 2
        return checked(zap, at, kind, paths[:half]) + checked(zap, at, kind, paths[half:])
    return out

def convert(args):
    _, _, entries = index()
    ids = [(kind, id_) for kind, id_, _ in entries if not args.only or re.search(args.only, id_)]
    known = {(kind, id_) for kind, id_, _ in entries}
    pins = pins_of()
    counts, losses, codes = Counter(), Counter(), Counter()
    examples = defaultdict(list)

    def note(counter, key, what):
        counter[key] += 1
        if len(examples[key]) < 4:
            examples[key].append(what)

    for kind in ("part", "package"):
        # Where a part has the id of a land pattern, `add` takes the part, which brings its own.
        of = [id_ for k, id_ in ids if k == kind and (k == "part" or ("part", id_) not in known)]
        done = 0
        for batch in batches(of, args.batch, pins):
            done += len(batch)
            at = OUT / "convert"
            project(at, "convert")
            added, err = add(args.zap, at, batch)
            if added is None:
                # One that cannot be converted stops all of them: find it.
                added = {}
                for id_ in batch:
                    one, err = add(args.zap, at, [id_])
                    if one is None:
                        note(codes, "convert: " + re.sub(r"`[^`]*`", "`..`", err.strip().splitlines()[-1])[:100], id_)
                    else:
                        added |= one
            for id_, (_, said) in added.items():
                for line in said:
                    if m := re.match(r"status (\w+)", line):
                        counts[f"{kind} {m[1]}"] += 1
                    elif line.startswith("not carried over: "):
                        what = re.sub(r"\d+|`[^`]*`", "#", line.partition(": ")[2])
                        note(losses, what, id_)
                    elif line.startswith("does not fit: "):
                        note(losses, "fit: " + re.sub(r"(pin|pad) \S+", r"\1 #", line.partition(": ")[2]), id_)
            for key, what in checked(args.zap, at, kind, [path for path, _ in added.values()]):
                note(codes, key, what)
                if key.startswith("error"):
                    print(key, what, file=sys.stderr)
            print(f"{kind} {done}/{len(of)} {dict(counts)}", file=sys.stderr, flush=True)
    failed = False
    for title, counter in (("status", counts), ("losses", losses), ("findings", codes)):
        print(f"\n{title}")
        for key, count in counter.most_common():
            print(f"  {count:6} {key}")
            for example in examples.get(key, []):
                print(f"           {example}")
            failed |= title == "findings" and key.startswith(("error", "convert"))
    return int(failed)


# --- render -------------------------------------------------------------------------------------------------


class Drawn(Layer):
    """A layer of any function. The polarity of a mask is what its shapes mean, not how they are drawn."""

    def extended(self, command):
        if "TF.FilePolarity" not in command:
            super().extended(command)

    def draw(self, shape):
        if self.current is None or self.apertures[self.current][1] != DESIGNATOR or self.ring is not None:
            super().draw(shape)


def layers_of(folder):
    """The areas by layer, of a folder with Gerbers and drill files."""
    out = {}
    for path in sorted([*folder.glob("*.gbr")]):
        function = re.search(r"TF\.FileFunction,([^*]+)\*", path.read_text())
        side = {"Top": "top", "Bot": "bottom"}
        parts = function[1].split(",") if function else [""]
        name = {"Copper": "copper", "Soldermask": "mask", "Paste": "paste", "Legend": "silk"}.get(parts[0])
        if name is None:
            continue
        out[f"{name} {side[parts[-1]]}"] = Drawn(path).pieces
    for path in sorted(folder.glob("*.drl")):
        plated, _, _, holes = read_drill(path)
        out["holes plated" if plated else "holes bare"] = [shape for _, shape in holes]
    return out


def render(args):
    base, release, entries = index()
    if args.ids:
        ids = Path(args.ids).read_text().split("\n")
        chosen = [i for i in ids if i.strip()]
    else:
        parts = {id_ for kind, id_, _ in entries if kind == "part"}
        every = sorted(id_ for kind, id_, _ in entries if kind == "package" and id_ not in parts)
        chosen = random.Random(args.seed).sample(every, min(args.sample, len(every)))
    at = OUT / "render"
    project(at, "render")
    added, err = add(args.zap, at, chosen)
    if added is None:
        sys.exit(f"zap library add: {err}")
    columns = max(1, int(len(chosen) ** 0.5))
    # Around the origin: KiCad's board ends 2.1 m from it, which is room for 1100.
    middle = columns // 2
    places = {
        id_: (PITCH * (i % columns - middle), PITCH * (i // columns - middle)) for i, id_ in enumerate(chosen)
    }
    modules = [path.split("::")[-2:] for path, _ in added.values()]
    uses = [f"use kicad::{file}" for file, _ in modules]
    lets = [f"  let u{i} = Land(package: Custom({file}::{name}()))" for i, (file, name) in enumerate(modules)]
    head = "use std::package::*\ncomponent Land(package: Package) { }\n"
    (at / "src" / "main.zap").write_text("\n".join(uses) + "\n" + head + "board Main() {\n" + "\n".join(lets) + "\n}\n")
    rows = [f"place(u{i}, at: ({x}mm, {y}mm))" for i, (x, y) in enumerate(places.values())]
    # Drawings may go beyond the pads and the courtyard, and end where the board does.
    rows.append(f"board_outline(fits(all, margin: {PITCH / 2}mm))")
    (at / "src" / "main.pcb.zap").write_text("\n".join(rows) + "\n")
    (at / "src" / "contexts.zap").write_text(
        "use std::fab::{FabProfile, JlcpcbStandard2L}\nuse std::units::*\nuse ./main::Main\n"
        f"let Exact = FabProfile {{ ..JlcpcbStandard2L, mask_expansion: 0mm, min_silk_width: {DESIGNATOR}mm }}\n"
        "context Default {\n  root: Main()\n  target: Exact\n}\n"
    )
    run = subprocess.run(
        [args.zap, "export", at, "--with-errors", "--fab", at / "zap"], capture_output=True, text=True
    )
    (OUT / "export.log").write_text(run.stdout + run.stderr)
    if not list((at / "zap").glob("*.gbr")):
        sys.exit(f"zap export wrote no Gerbers: {OUT / 'export.log'}")

    kept = OUT / "footprints"
    shutil.rmtree(kept, ignore_errors=True)
    paths = {id_: path for kind, id_, path in entries if kind == "package"}
    repository = base / next(p.name for p in base.iterdir() if p.name.startswith("kicad-footprints"))
    wanted = []
    for id_, (x, y) in places.items():
        library, name = id_.split(":", 1)
        file = kept / f"{library}.pretty" / f"{name}.kicad_mod"
        file.parent.mkdir(parents=True, exist_ok=True)
        show = ["git", "-C", repository, "show", f"{release}:{paths[id_]}"]
        file.write_bytes(subprocess.run(show, capture_output=True, check=True).stdout)
        wanted.append([library, name, x, y])
    (at / "places.json").write_text(json.dumps(wanted))
    (at / "reference.py").write_text(REFERENCE.replace("LAYERS", ",".join(LAYERS)))
    (at / "kicad").mkdir()
    at.chmod(0o777)
    (at / "kicad").chmod(0o777)
    docker = [*DOCKER, "-v", f"{at}:/work", "-v", f"{kept}:/footprints:ro", IMAGE]
    run = subprocess.run([*docker, "python3", "/work/reference.py"], capture_output=True, text=True)
    (OUT / "kicad.log").write_text(run.stdout + run.stderr)
    if run.returncode:
        sys.exit(f"KiCad failed: {OUT / 'kicad.log'}")

    ours, theirs = layers_of(at / "zap"), layers_of(at / "kicad")
    found = Counter()
    worst = []
    for layer in sorted(ours.keys() | theirs.keys()):
        trees = [(shapes, STRtree(shapes)) for shapes in (ours.get(layer, []), theirs.get(layer, []))]
        for id_, (x, y) in places.items():
            cell = box(x - PITCH / 2, y - PITCH / 2, x + PITCH / 2, y + PITCH / 2)
            a, b = [unary_union([shapes[i] for i in tree.query(cell)] or [Polygon()]) for shapes, tree in trees]
            more = a.difference(b.buffer(args.slack))
            less = b.difference(a.buffer(args.slack))
            if not more.buffer(-SLIVER).is_empty or not less.buffer(-SLIVER).is_empty:
                found[layer] += 1
                worst.append((layer, id_, more.area, less.area, b.area))
    differing = {id_ for _, id_, *_ in worst}
    told = {id_ for id_, (_, said) in added.items() if any(s.startswith("not carried over: ") for s in said)}
    silent = sorted(differing - told)
    print(f"{len(places) - len(differing)} of {len(places)} land patterns are equal on every layer")
    print(f"{len(silent)} differ without a word from `zap library add`: {', '.join(silent)}")
    for layer, count in found.most_common():
        print(f"  {count:5} differ on {layer}")
    for layer, id_, more, less, area in worst[: args.show]:
        print(f"  {layer:14} {id_}: {more:.4f} mm² more, {less:.4f} mm² less of {area:.3f}")
    return int(bool(worst))


# --- symbols ------------------------------------------------------------------------------------------------



def strokes(text, keep):
    """The lines and circles of an SVG by what `keep` says of the text of an element; `None` leaves it out."""
    out = defaultdict(list)
    style = ""
    for m in re.finditer(r"<(g|path|polyline|circle|rect)\b([^>]*)>", text):
        kind, attributes = m[1], m[2]
        if kind == "g":
            style = attributes
            continue
        # A shape without a style of its own has that of its group.
        key = keep((attributes, attributes if "stroke" in attributes or "fill" in attributes else style), m.start())
        if key is None:
            continue
        value = lambda name: float(re.search(rf'\b{name}="([^"]+)"', attributes)[1])  # noqa: E731
        if kind == "circle":
            out[key].append(Point(value("cx"), value("cy")).buffer(value("r"), 32).exterior)
        elif kind == "rect":
            x, y = value("x"), value("y")
            out[key].append(box(x, y, x + value("width"), y + value("height")).exterior)
        else:
            path = re.search(r'\b(?:d|points)="([^"]+)"', attributes)[1]
            for run in path_points(path):
                if len(run) > 1:
                    out[key].append(LineString(run))
    return out


def path_points(path):
    """The points of each run of a path; arcs as chords."""
    words = re.findall(r"[MLAZHV]|-?[\d.]+(?:e-?\d+)?", path)
    runs, i, command = [], 0, "L"
    if words and words[0] not in "MLAZHV":
        words.insert(0, "M")
    while i < len(words):
        if words[i] in "MLAZHV":
            command = words[i]
            i += 1
            if command == "Z":
                runs[-1].append(runs[-1][0])
                continue
            if command == "M":
                runs.append([])
        if command in "ML":
            runs[-1].append((float(words[i]), float(words[i + 1])))
            i += 2
        elif command == "A":
            rx, ry, _, large, sweep, x, y = map(float, words[i : i + 7])
            i += 7
            runs[-1] += arc_points(runs[-1][-1], (x, y), max(rx, ry), large > 0, sweep > 0)
        else:
            raise SystemExit(f"a path with {command}")
    return runs


def arc_points(a, b, r, large, sweep):
    half = math.dist(a, b) / 2
    if half == 0:
        return []
    r = max(r, half)
    ux, uy = (b[0] - a[0]) / (2 * half), (b[1] - a[1]) / (2 * half)
    off = math.sqrt(r * r - half * half) * (-1 if large == sweep else 1)
    cx, cy = (a[0] + b[0]) / 2 - uy * off, (a[1] + b[1]) / 2 + ux * off
    t0, t1 = math.atan2(a[1] - cy, a[0] - cx), math.atan2(b[1] - cy, b[0] - cx)
    if sweep and t1 <= t0:
        t1 += 2 * math.pi
    if not sweep and t1 >= t0:
        t1 -= 2 * math.pi
    return [(cx + r * math.cos(t0 + (t1 - t0) * k / 32), cy + r * math.sin(t0 + (t1 - t0) * k / 32)) for k in range(1, 33)]


def moved_onto(ours, theirs):
    """Ours at the place of theirs: the move that brings most corners onto corners."""
    # A dot is many corners at one place.
    corners = lambda lines: {(round(x, 2), round(y, 2)) for l in lines if l.length > 0.5 for x, y in l.coords}  # noqa: E731
    votes = Counter((round(c - a, 2), round(d - b, 2)) for a, b in corners(ours) for c, d in corners(theirs))
    # Rounding spreads the votes for one move over its neighbours.
    near = [(i / 100, j / 100) for i in (-1, 0, 1) for j in (-1, 0, 1)]
    around = lambda move: sum(votes[round(move[0] + i, 2), round(move[1] + j, 2)] for i, j in near)  # noqa: E731
    dx, dy = max((move for move, _ in votes.most_common(50)), key=around)
    return lambda shape: affinity.translate(shape, dx, dy)


def symbols(args):
    base, release, entries = index()
    paths = {id_: path for kind, id_, path in entries if kind == "part"}
    chosen = random.Random(args.seed).sample(sorted(paths), min(args.sample, len(paths)))
    at = OUT / "symbols"
    project(at, "symbols")
    added, err = add(args.zap, at, chosen)
    if added is None:
        sys.exit(f"zap library add: {err}")
    drawn = {}
    for id_, (path, said) in added.items():
        file, name = path.split("::")[-2:]
        if "() -> [schematic] {" in (at / "lib" / "kicad" / "src" / f"{file}.zap").read_text():
            drawn[id_] = (file, name, said)
    uses = [f"use kicad::{file}" for file, _, _ in drawn.values()]
    lets = [f"  let u{i} = {file}::{name}() {{ _: nc }}" for i, (file, name, _) in enumerate(drawn.values())]
    (at / "src" / "main.zap").write_text("\n".join(uses) + "\nmodule Main() {\n" + "\n".join(lets) + "\n}\n")
    svg = at / "zap.svg"
    run = subprocess.run([args.zap, "view", at, "--schematic", "--svg", svg], capture_output=True, text=True)
    if not svg.exists():
        sys.exit(f"zap view: {run.stdout}{run.stderr}")

    # KiCad finds what a symbol extends only in the same file.
    repository = base / next(p.name for p in base.iterdir() if p.name.startswith("kicad-symbols"))
    files = defaultdict(dict)
    for id_ in drawn:
        library, name = id_.split(":", 1)
        while name and name not in files[library]:
            show = ["git", "-C", repository, "show", f"{release}:{paths[f'{library}:{name}']}"]
            text = subprocess.run(show, capture_output=True, text=True, check=True).stdout
            files[library][name] = re.search(r"^\t\(symbol.*?^\t\)$", text, re.S | re.M)[0]
            parent = re.search(r'\(extends "([^"]+)"\)', files[library][name])
            name = parent and parent[1]
    work = at / "kicad"
    work.mkdir()
    work.chmod(0o777)
    for library, blocks in files.items():
        body = "\n".join(reversed(blocks.values()))
        (work / f"{library}.kicad_sym").write_text(f'(kicad_symbol_lib (version 20251024) (generator "zap")\n{body}\n)\n')
    script = 'for f in *.kicad_sym; do kicad-cli sym export svg -o "${f%.kicad_sym}" "$f" || exit 1; done'
    docker = [*DOCKER, "-v", f"{work}:/work", "-w", "/work", IMAGE]
    run = subprocess.run([*docker, "sh", "-c", script], capture_output=True, text=True)
    (OUT / "kicad.log").write_text(run.stdout + run.stderr)
    if run.returncode:
        sys.exit(f"KiCad failed: {OUT / 'kicad.log'}")

    text = svg.read_text()
    starts = [(m.start(), m[1]) for m in re.finditer(r'<g id="layer-\d+" data-name="(\w+)"', text)]

    def of_part(attributes, at_):
        layer = next((name for start, name in reversed(starts) if start < at_), "")
        part = re.search(r'data-zap-path="(u\d+)', attributes[0])
        # An area without a line around it: KiCad's line beside it is a line of its own here too.
        if "stroke=" not in attributes[1]:
            return None
        return (part[1], layer) if part and layer in ("symbols", "pins") else None

    ours = strokes(text, of_part)
    worst = []
    for i, (id_, (_, _, said)) in enumerate(drawn.items()):
        library, name = id_.split(":", 1)
        file = work / library / f"{name.replace('/', '_')}_unit1.svg"
        if not file.exists():
            worst.append((id_, "KiCad drew nothing", said))
            continue
        # Text is of another color than lines; the leads of pins are written without a space behind the M.
        def drawn_by_kicad(attributes, _):
            if "stroke:#840000" not in attributes[1]:
                return None
            return "pins" if re.search(r'd="M[\d.]+ [\d.]+\s+L[\d.]+ [\d.]+\s*"', attributes[0]) else "body"

        there = strokes(file.read_text(), drawn_by_kicad)
        theirs, leads = there["body"], there["pins"]
        body, pins = ours[f"u{i}", "symbols"], ours[f"u{i}", "pins"]
        if not body or not theirs:
            worst.append((id_, f"{len(body)} lines here, {len(theirs)} there", said))
            continue
        onto = moved_onto(body, theirs)
        body, pins = [[onto(line) for line in lines] for lines in (body, pins)]
        less = unary_union(theirs).difference(unary_union(body).buffer(args.slack))
        # A sheet moves pins to its own grid; where they meet the drawing stays.
        ends = [Point(c) for pin in pins for c in (pin.coords[0], pin.coords[-1])]
        ends = unary_union(ends or [Point()]).buffer(args.slack)
        apart = sum(not lead.intersects(ends) for lead in leads if lead.length > HALF_SQUARE)
        more = unary_union(body).difference(unary_union(theirs).buffer(args.slack))
        if less.length > args.slack or more.length > args.slack or apart:
            worst.append((id_, f"{more.length:.2f} mm of lines more, {less.length:.2f} mm less, {apart} pins elsewhere", said))
    print(f"{len(chosen)} parts, {len(drawn)} with a drawing of their own; {len(drawn) - len(worst)} of these are equal")
    for id_, what, said in worst[: args.show]:
        lost = [s.partition(": ")[2] for s in said if s.startswith("not carried over: ")]
        print(f"  {id_}: {what}" + (f" (said: {'; '.join(lost)})" if lost else ""))
    return int(bool(worst))

def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    for name, run in (("convert", convert), ("render", render), ("symbols", symbols)):
        sub = commands.add_parser(name)
        sub.set_defaults(run=run)
        sub.add_argument("--zap", type=Path, default=REPO / "target" / "debug" / "zap")
    commands.choices["convert"].add_argument("--only")
    commands.choices["convert"].add_argument("--batch", type=int, default=400)
    sub = commands.choices["render"]
    sub.add_argument("--sample", type=int, default=200)
    sub.add_argument("--seed", type=int, default=1)
    sub.add_argument("--ids")
    sub.add_argument("--slack", type=float, default=0.01, help="mm")
    sub.add_argument("--show", type=int, default=60)
    sub = commands.choices["symbols"]
    sub.add_argument("--sample", type=int, default=300)
    sub.add_argument("--seed", type=int, default=1)
    sub.add_argument("--slack", type=float, default=0.05, help="mm")
    sub.add_argument("--show", type=int, default=60)
    args = parser.parse_args()
    if not args.zap.exists():
        print(f"no {args.zap}: cargo build -p zap", file=sys.stderr)
        return 2
    args.zap = args.zap.resolve()
    OUT.mkdir(parents=True, exist_ok=True)
    return args.run(args)


if __name__ == "__main__":
    sys.exit(main())
