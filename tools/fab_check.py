#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.11"
# dependencies = ["gerbonara==1.5.0", "cairosvg==2.8.2", "pillow==12.0.0"]
# ///
"""Read a fab folder written by `zap export --fab` with an independent reader (gerbonara) and check it.

    uv run tools/fab_check.py out/fab [--render DIR]

Checks, each against what the files say, not against our writer:
- every Gerber and drill file parses, and gerbonara's layer guessing assigns every file to the layer the
  job file names (copper top/bottom, mask, paste, silk, outline, plated and non-plated drill);
- every copper flash carries `.AperFunction`, `.N`, `.P` and `.C`, and `.P` names the `.C` component;
- every solder mask opening and every paste opening sits on a copper pad of its side;
- every plated hole (and slot center) sits on a pad or a via pad on both outer copper layers; via pads carry
  their net (`.N`);
- everything lies inside the outline's bounding box, and every placement row lies inside it;
- the placement file names each component of the copper attributes once, and no fiducial;
- the component layers (Gerber X3) have the apertures the format prescribes, name the parts of the placement file at their
  places, close every courtyard, and have each pin on a pad of the copper that has the same part and number; the rotation
  they and the placement file give explains where the pins of every part with that footprint lie, on both sides;
- the placement files of assemblers (`*-jlcpcb-cpl.csv`, `*-pcbway-cpl.csv`, and `cpl.csv` of the stages beside the folder) have
  parts of the placement file, each at its place and on its side.
With `--render DIR`, writes `render-top.png` and `render-bottom.png` (gerbonara's renderer through cairosvg).
Exit status 1 on any finding. KiCad's `kicad-cli` is used in addition when it is on PATH.
"""

import argparse
import csv
import json
import math
import shutil
import subprocess
import sys
from pathlib import Path

from gerbonara import ExcellonFile, GerberFile, LayerStack
from gerbonara.graphic_objects import Flash

TOL = 1e-4  # mm


def key(x, y):
    return (round(x / TOL), round(y / TOL))


def render(gerbers, drills, outline, out):
    """Each layer through gerbonara's SVG output and cairosvg, stacked as a board seen from each side:
    copper under the mask muted, mask openings bright, silk, drills and the outline on top."""
    import io

    import cairosvg
    from PIL import Image

    out.mkdir(parents=True, exist_ok=True)
    (x0, y0), (x1, y1) = outline
    bounds = ((x0 - 1, y0 - 1), (x1 + 1, y1 + 1))
    width = 1600

    def png(file, color):
        svg = str(file.to_svg(force_bounds=bounds, fg=color, bg="none"))
        data = cairosvg.svg2png(bytestring=svg.encode(), output_width=width)
        return Image.open(io.BytesIO(data)).convert("RGBA")

    for side, code, n in (("top", "Top", "1"), ("bottom", "Bot", None)):
        copper = next(g for f, g in gerbers.items() if f.startswith("Copper,") and f.endswith(f",{code}"))
        layers = [
            (copper, "#9c6b30"),
            (gerbers[f"Soldermask,{code}"], "#e8b84a"),
            (gerbers[f"Legend,{code}"], "#f4f4f0"),
            *[(d, "#1a1a1a") for d in drills.values()],
            (gerbers["Profile,NP"], "#e0e000"),
        ]
        base = None
        for file, color in layers:
            image = png(file, color)
            if base is None:
                base = Image.new("RGBA", image.size, "#1f5c32")
            base.alpha_composite(image)
        if n is None:
            base = base.transpose(Image.Transpose.FLIP_LEFT_RIGHT)
        base.convert("RGB").save(out / f"render-{side}.png")


def check_components(gerbers, pads, rows, findings):
    """The component layers against the copper (`pads`: places by part and pad number) and the placement file."""
    placed = {r["Ref"]: r for r in rows}
    shapes = {}
    named = set()
    pins = 0
    for function, side in ((f, "bottom" if f.endswith(",Bot") else "top") for f in gerbers if f.startswith("Component,")):
        parts = {}
        outlines = {}
        own = {}
        for o in gerbers[function].objects:
            attrs = o.attrs or {}
            kind = (dict(o.aperture.attrs or ()).get(".AperFunction") or ("",))[0]
            # A first pin is a square on its corner; gerbonara knows no line width of that.
            size = getattr(o.aperture, "diameter", 0)
            if kind == "ComponentMain":
                ref = attrs[".C"][0]
                if ref in parts:
                    findings.append(f"{function}: {ref} is placed twice")
                if abs(size - 0.3) > TOL or not {".CRot", ".CMnt", ".CFtp"} <= attrs.keys():
                    findings.append(f"{function}: {ref} lacks characteristics or its aperture: {size} {attrs}")
                    continue
                parts[ref] = (o.x, o.y, float(attrs[".CRot"][0]), attrs[".CFtp"][0])
            elif kind == "ComponentOutline":
                outlines.setdefault(attrs[".C"][0], []).append(((o.x1, o.y1), (o.x2, o.y2)))
            elif kind == "ComponentPin":
                ref, number = attrs[".P"][:2]
                pins += 1
                if key(o.x, o.y) not in pads[side].get((ref, number), set()):
                    findings.append(f"{function}: pin {number} of {ref} at ({o.x}, {o.y}) is on no pad of it")
                own.setdefault(ref, []).append((number, o.x, o.y, abs(size - 0.36) < TOL))
            else:
                findings.append(f"{function}: an object of kind {kind!r}")
        for ref, lines in outlines.items():
            ends = [key(*b) for _, b in lines]
            if [key(*a) for a, _ in lines] != ends[-1:] + ends[:-1]:
                findings.append(f"{function}: the courtyard of {ref} is not closed")
        for ref, (x, y, turned, footprint) in parts.items():
            named.add(ref)
            row = placed.get(ref)
            same = row is not None and key(x, y) == key(float(row["PosX"]), float(row["PosY"]))
            if not same or row["Side"] != side or float(row["Rot"]) != turned or row["Package"] != footprint:
                findings.append(f"{function}: {ref} is elsewhere in the placement file: {row}")
            if sum(first for *_, first in own.get(ref, [])) != 1:
                findings.append(f"{function}: {ref} has not one first pin")
            # Turned back, and on the bottom turned over about x: the footprint as it is on the top at 0 degrees.
            back = math.radians(-turned)
            shape = set()
            for number, px, py, _ in own.get(ref, []):
                dx, dy = px - x, py - y
                u = dx * math.cos(back) - dy * math.sin(back)
                v = dx * math.sin(back) + dy * math.cos(back)
                shape.add((number, round(u, 3) + 0.0, round(-v if side == "bottom" else v, 3) + 0.0))
            before = shapes.setdefault(footprint, (ref, shape))
            near = lambda a, b: a[0] == b[0] and math.dist(a[1:], b[1:]) < 0.003  # noqa: E731
            if len(before[1]) != len(shape) or not all(any(near(a, b) for b in before[1]) for a in shape):
                findings.append(f"{function}: the rotation of {ref} or {before[0]} does not explain their pins")
    if named != set(placed):
        findings.append(f"the component layers and the placement file differ in {sorted(named ^ set(placed))}")
    print(f"{len(named)} parts and {pins} pins in the component layers, on their pads, turned as the pins say")


def check_assemblers(folder, rows, findings):
    """The placement file of each assembler against that of the board."""
    placed = {r["Ref"]: r for r in rows}
    # The stages stand beside the folder; beside several boards nothing says whose they are.
    alone = len(list(folder.parent.glob("*/*.gbrjob"))) == 1
    stages = [p for kind in ("smt*", "tht*") for p in folder.parent.glob(f"{kind}/cpl.csv") if alone]
    for path in sorted([*folder.glob("*-cpl.csv"), *stages]):
        count = 0
        for r in csv.DictReader(path.open()):
            ref = r.get("Designator") or r.get("Ref")
            x, y = (float((r.get(a) or r.get(b)).removesuffix("mm")) for a, b in (("Mid X", "PosX"), ("Mid Y", "PosY")))
            side = (r.get("Layer") or r.get("TB") or r.get("Side"))[0].lower()
            at = placed.get(ref)
            count += 1
            if at is None or key(x, y) != key(float(at["PosX"]), float(at["PosY"])) or at["Side"][0] != side:
                findings.append(f"{path.name}: {ref} at ({x}, {y}) {side} is not where the board has it: {at}")
        print(f"{path.relative_to(folder.parent)}: {count} parts at their places")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("folder", type=Path)
    ap.add_argument("--render", type=Path)
    args = ap.parse_args()
    folder = args.folder
    findings = []

    job = json.loads(next(folder.glob("*.gbrjob")).read_text())
    functions = {f["Path"]: f["FileFunction"] for f in job["FilesAttributes"]}
    gerbers = {}
    drills = {}
    for path, function in functions.items():
        file = folder / path
        if path.endswith(".drl"):
            drills[path] = ExcellonFile.open(file)
        else:
            gerbers[function] = GerberFile.open(file)
    print(f"parsed {len(gerbers)} Gerber and {len(drills)} drill files")

    stack = LayerStack.open(folder)
    expected = {
        ("top", "copper"): "Copper,L1,Top",
        ("bottom", "copper"): f"Copper,L{job['GeneralSpecs']['LayerNumber']},Bot",
        ("top", "mask"): "Soldermask,Top",
        ("bottom", "mask"): "Soldermask,Bot",
        ("top", "paste"): "Paste,Top",
        ("bottom", "paste"): "Paste,Bot",
        ("top", "silk"): "Legend,Top",
        ("bottom", "silk"): "Legend,Bot",
        ("mechanical", "outline"): "Profile,NP",
    }
    for slot, function in expected.items():
        layer = stack.graphic_layers.get(slot)
        want = next(p for p, f in functions.items() if f == function)
        got = layer.original_path.name if layer is not None and layer.original_path else None
        if got != want:
            findings.append(f"gerbonara assigns {got!r} to {slot}, the job file says {want!r}")
    if stack.drill_pth is None or stack.drill_npth is None:
        findings.append("gerbonara found no plated or no non-plated drill file")

    def flashes(function):
        return [o for o in gerbers[function].objects if isinstance(o, Flash)]

    copper = {}
    numbered = {"top": {}, "bottom": {}}
    via_pads = {}
    components = set()
    for side, function in (("top", expected[("top", "copper")]), ("bottom", expected[("bottom", "copper")])):
        pads = set()
        vias = set()
        for f in flashes(function):
            attrs = f.attrs or {}
            fn = dict(f.aperture.attrs or ()).get(".AperFunction")
            if fn is not None and fn[0] == "ViaPad":
                # A via belongs to a net, not to a component: `.N` only.
                if ".N" not in attrs:
                    findings.append(f"{function}: via at ({f.x}, {f.y}) lacks its net: {attrs}")
                vias.add(key(f.x, f.y))
                continue
            if fn is None or not {".N", ".P", ".C"} <= attrs.keys():
                findings.append(f"{function}: flash at ({f.x}, {f.y}) lacks attributes: {fn} {attrs}")
                continue
            if attrs[".P"][0] != attrs[".C"][0]:
                findings.append(f"{function}: .P {attrs['.P']} names another component than .C {attrs['.C']}")
            if fn[0] != "FiducialPad":
                components.add(attrs[".C"][0])
            pads.add(key(f.x, f.y))
            numbered[side].setdefault(tuple(attrs[".P"][:2]), set()).add(key(f.x, f.y))
        copper[side] = pads
        via_pads[side] = vias
        print(f"{function}: {len(pads)} pads, nets and pins on every one; {len(vias)} vias with their net")

    for side, side_code in (("top", "Top"), ("bottom", "Bot")):
        for kind in ("Soldermask", "Paste"):
            for f in flashes(f"{kind},{side_code}"):
                if key(f.x, f.y) not in copper[side]:
                    findings.append(f"{kind},{side_code}: opening at ({f.x}, {f.y}) is on no {side} pad")

    pth = stack.drill_pth
    holes = 0
    for obj in pth.objects:
        x, y = (obj.x, obj.y) if hasattr(obj, "x") else ((obj.x1 + obj.x2) / 2, (obj.y1 + obj.y2) / 2)
        holes += 1
        for side in ("top", "bottom"):
            if key(x, y) not in copper[side] and key(x, y) not in via_pads[side]:
                findings.append(f"plated hole at ({x}, {y}) has no pad on {side} copper")
    print(f"{holes} plated holes, each on a pad on both sides")

    outline = gerbers["Profile,NP"].bounding_box(unit=None)
    (x0, y0), (x1, y1) = outline
    for function, g in gerbers.items():
        box = g.bounding_box(unit=None)
        # The courtyard of a connector may reach over the edge.
        if box is None or function.startswith("Component,"):
            continue
        (a, b), (c, d) = box
        if a < x0 - TOL or b < y0 - TOL or c > x1 + TOL or d > y1 + TOL:
            findings.append(f"{function} extends beyond the outline: {((a, b), (c, d))} vs {outline}")

    pos = next(folder.glob("*-pos.csv"))
    rows = list(csv.DictReader(pos.open()))
    refs = [r["Ref"] for r in rows]
    for r in rows:
        x, y = float(r["PosX"]), float(r["PosY"])
        if not (x0 <= x <= x1 and y0 <= y <= y1):
            findings.append(f"placement of {r['Ref']} at ({x}, {y}) is outside the outline")
    # A part this variant does not fit has its pads and stands in neither the parts list nor the placement file.
    bom = csv.DictReader(next(p for p in folder.glob("*-bom.csv") if p.name == pos.name.replace("-pos", "-bom")).open())
    listed = {ref.strip() for r in bom for ref in r["References"].split(",")}
    unfitted = components - set(refs) - listed
    if unfitted:
        print(f"not fitted: {', '.join(sorted(unfitted))}")
    if sorted(refs) != sorted(set(refs)) or set(refs) != components - unfitted:
        findings.append(f"placement references {sorted(set(refs) ^ components - unfitted)} differ from the copper's")
    print(f"{len(rows)} placements, matching the copper's components")
    check_components(gerbers, numbered, rows, findings)
    check_assemblers(folder, rows, findings)

    if args.render:
        render(gerbers, drills, outline, args.render)
        print(f"rendered {args.render}/render-top.png and render-bottom.png")

    if shutil.which("kicad-cli"):
        for path in sorted(folder.glob("*.gbr")):
            run = subprocess.run(["kicad-cli", "gerber", "convert", "png", str(path)], capture_output=True)
            if run.returncode != 0:
                findings.append(f"kicad-cli rejects {path.name}: {run.stderr.decode(errors='replace')}")
    else:
        print("kicad-cli not on PATH; skipped")

    for f in findings:
        print("finding:", f)
    print("ok" if not findings else f"{len(findings)} finding(s)")
    return 1 if findings else 0


if __name__ == "__main__":
    sys.exit(main())
