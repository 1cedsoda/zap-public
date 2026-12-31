#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.11"
# dependencies = ["shapely==2.1.1"]
# ///
"""Which pads does the exported copper join? Read from the Gerbers and drill files alone, and held against the netlist.

    uv run tools/copper_check.py out/fab [out2/fab ..] [--groups] [--joined J2.S1+J2.S1 ..]

Nothing here knows how `zap` models a board: every copper layer is drawn as an area from the shapes in its file (apertures,
macros, regions, arcs, clear polarity), a piece is copper that hangs together, and a plated hole joins the pieces that it
touches on the layers its file spans. The nets come from IPC-D-356 (`*-netlist.ipc`) and from the attributes of the pads,
which have to agree. Reported, each as one line:
- `open`: a net whose pads lie on more than one piece, with the pads of each; pads of one pin count one by one;
- `short`: a piece with pads of two nets;
- `isolated`: a piece without any pad;
- `hole`: a plated hole that touches no copper on a layer where it starts or ends;
- `net`: a pad that has another net in the IPC-D-356 file than in the copper layer, or none there.

`--joined A+B` says that a part joins these pads inside (`J2.S1+J2.S1`: every pad of that name); by default none are.
`--groups` prints the pieces of every net, also of those that are whole. Curves are drawn as chords inside them, so copper that
overlaps by less than a micrometer can count as apart.

Exit status: 0 whole, 1 findings, 2 a file this tool cannot read.
"""

import argparse
import math
import re
import sys
from collections import defaultdict
from pathlib import Path

from shapely import STRtree, affinity
from shapely.geometry import LineString, Point, Polygon, box
from shapely.ops import unary_union

QUARTER = 32  # chords of a quarter circle
REACH = 0.005  # mm; a hole and its pad share a center, so this only covers rounding


class Unreadable(Exception):
    """An input this tool cannot read. Never skipped: unread copper would make a board look open or whole."""


# --- shapes -------------------------------------------------------------------------------------------------


def disk(x, y, diameter):
    return Point(x, y).buffer(diameter / 2, QUARTER)


def arc(start, end, center, ccw):
    radius = math.dist(start, center)
    a = math.atan2(start[1] - center[1], start[0] - center[0])
    b = math.atan2(end[1] - center[1], end[0] - center[0])
    if ccw and b <= a + 1e-12:
        b += 2 * math.pi
    if not ccw and b >= a - 1e-12:
        b -= 2 * math.pi
    n = max(2, int(abs(b - a) / (math.pi / 2) * QUARTER))
    at = [a + (b - a) * i / n for i in range(1, n)]
    return [start] + [(center[0] + radius * math.cos(t), center[1] + radius * math.sin(t)) for t in at] + [end]


def value(text, variables):
    text = re.sub(r"\$(\d+)", lambda m: f"({variables.get(int(m[1]), 0.0)!r})", text).replace("x", "*").replace("X", "*")
    if not re.fullmatch(r"[-+*/().\de\s]+", text):
        raise Unreadable(f"macro expression {text!r}")
    return float(eval(text, {"__builtins__": {}}))  # noqa: S307 - digits and operators only


def macro(body, params):
    variables = dict(enumerate(params, 1))
    out = Polygon()
    for statement in body:
        if not statement or re.match(r"0(\s|$)", statement):
            continue
        if statement.startswith("$"):
            name, _, text = statement.partition("=")
            variables[int(name[1:])] = value(text, variables)
            continue
        kind, *a = [value(part, variables) for part in statement.split(",")]
        if kind == 1:
            shape, turn = disk(a[2], a[3], a[1]), a[4] if len(a) > 4 else 0
        elif kind == 20:
            shape, turn = LineString([a[2:4], a[4:6]]).buffer(a[1] / 2, cap_style="flat"), a[6]
        elif kind == 21:
            w, h, x, y = a[1:5]
            shape, turn = box(x - w / 2, y - h / 2, x + w / 2, y + h / 2), a[5]
        elif kind == 4:
            points = a[2 : 2 + 2 * (int(a[1]) + 1)]
            shape, turn = Polygon(list(zip(points[::2], points[1::2]))).buffer(0), a[2 + len(points)]
        else:
            raise Unreadable(f"macro primitive {kind:g}")
        shape = affinity.rotate(shape, turn, origin=(0, 0)) if turn else shape
        out = out.union(shape) if a[0] else out.difference(shape)
    return out


def aperture(template, params, macros):
    """The shape about the origin, and the width of a line drawn with it (`None` unless it is a circle)."""
    p = [float(v) for v in params.split("X")] if params else []
    if template == "C":
        shape, hole, width = disk(0, 0, p[0]), p[1:], p[0]
    elif template == "R":
        shape, hole, width = box(-p[0] / 2, -p[1] / 2, p[0] / 2, p[1] / 2), p[2:], None
    elif template == "O":
        d, half = min(p[:2]), abs(p[0] - p[1]) / 2
        ends = [(-half, 0), (half, 0)] if p[0] > p[1] else [(0, -half), (0, half)]
        shape, hole, width = LineString(ends).buffer(d / 2, QUARTER) if half else disk(0, 0, d), p[2:], None
    elif template in macros:
        shape, hole, width = macro(macros[template], p), [], None
    else:
        raise Unreadable(f"aperture {template}")
    return (shape.difference(disk(0, 0, hole[0])) if hole else shape), width


# --- files --------------------------------------------------------------------------------------------------


class Layer:
    """A copper layer: its pieces, and its pads as (component, pin, net, place, a point on the pad)."""

    def __init__(self, path):
        self.path = path
        self.function, self.pads, self.drawn = None, [], []
        self.attributes, self.macros, self.apertures = {}, {}, {}
        self.dark, self.scale = True, None
        self.current, self.at, self.mode, self.ring = None, (0.0, 0.0), 1, None
        for command in re.findall(r"%[^%]*%|[^%*]+\*", path.read_text()):
            command = command.strip()
            if command.startswith("%"):
                self.extended(command)
            else:
                self.word(command[:-1].strip())
        self.pieces = self.areas()
        self.tree = STRtree(self.pieces)

    def fail(self, what):
        raise Unreadable(f"{self.path}: {what}")

    def extended(self, command):
        head, *rest = [s.strip() for s in command.strip("%").split("*")]
        if head.startswith("AM"):
            self.macros[head[2:]] = [s.replace("\n", "") for s in rest]
            return
        for s in filter(None, [head, *rest]):
            if m := re.fullmatch(r"FSLAX\d(\d)Y\d(\d)", s):
                if m[1] != m[2]:
                    self.fail(s)
                self.scale = 10 ** -int(m[1])
            elif m := re.fullmatch(r"ADD(\d+)([^,]+)(?:,(.*))?", s):
                self.apertures[int(m[1])] = aperture(m[2], m[3], self.macros)
            elif s in ("LPD", "LPC"):
                self.dark = s == "LPD"
            elif m := re.fullmatch(r"TF\.FileFunction,Copper,L(\d+),\w+", s):
                self.function = int(m[1])
            elif s == "TF.FilePolarity,Negative":
                self.fail("a negative copper layer")
            elif s.startswith("TO"):
                name, *values = s[2:].split(",")
                # A comma inside a value is written as its code.
                self.attributes[name] = [re.sub(r"\\u([0-9A-Fa-f]{4})", lambda m: chr(int(m[1], 16)), v) for v in values]
            elif s == "TD":
                self.attributes = {}
            elif s.startswith("TD"):
                self.attributes.pop(s[2:], None)
            elif s != "MOMM" and not s.startswith(("TF", "TA")):
                self.fail(s)

    def draw(self, shape):
        if self.drawn and self.drawn[-1][0] == self.dark:
            self.drawn[-1][1].append(shape)
        else:
            self.drawn.append((self.dark, [shape]))

    def word(self, word):
        if not word or word.startswith("G04") or word in ("G74", "G75", "M02"):
            return
        if word == "G36":
            self.ring = []
            return
        if word == "G37":
            for ring in self.ring:
                if len(ring) > 3:
                    self.draw(Polygon(ring).buffer(0))
            self.ring = None
            return
        if m := re.match(r"G0([123])", word):
            self.mode, word = int(m[1]), word[3:]
            if not word:
                return
        if re.fullmatch(r"D\d{2,}", word) and int(word[1:]) >= 10:
            self.current = int(word[1:])
            return
        m = re.fullmatch(r"(?:X([+-]?\d+))?(?:Y([+-]?\d+))?(?:I([+-]?\d+))?(?:J([+-]?\d+))?D0?([123])", word)
        if not m or self.scale is None:
            self.fail(repr(word))
        x, y, i, j = [int(v) * self.scale if v else None for v in m.groups()[:4]]
        start, end = self.at, (self.at[0] if x is None else x, self.at[1] if y is None else y)
        self.at = end
        if m[5] == "2":
            if self.ring is not None:
                self.ring.append([end])
        elif m[5] == "1":
            line = [start, end]
            if self.mode != 1:
                line = arc(start, end, (start[0] + (i or 0), start[1] + (j or 0)), self.mode == 3)
            if self.ring is not None:
                self.ring[-1] += line[1:]
                return
            shape, width = self.apertures[self.current]
            if width is None:
                self.fail("a line drawn with an aperture that is no circle")
            if start == end and self.mode == 1:
                self.draw(affinity.translate(shape, *end))
            elif width:
                self.draw(LineString(line).buffer(width / 2, QUARTER))
        else:
            shape = affinity.translate(self.apertures[self.current][0], *end)
            self.draw(shape)
            if pin := self.attributes.get(".P"):
                net = ",".join(self.attributes.get(".N", []))
                self.pads.append((pin[0], pin[1], net, end, shape.representative_point()))

    def areas(self):
        area = Polygon()
        for dark, shapes in self.drawn:
            run = unary_union(shapes)
            area = area.union(run) if dark else area.difference(run)
        return [g for g in getattr(area, "geoms", [area]) if g.geom_type == "Polygon" and g.area > 1e-6]


def read_drill(path):
    """The layers of the file, whether it is plated, and its holes as shapes."""
    text = path.read_text()
    span = re.search(r"TF\.FileFunction,(Plated|NonPlated),(\d+),(\d+)", text)
    if not span or "METRIC" not in text:
        raise Unreadable(f"{path}: no metric drill file with its layers")
    tools, tool, at, holes = {}, None, None, []
    for line in text.splitlines():
        if m := re.fullmatch(r"T(\d+)C([\d.]+)", line):
            tools[m[1]] = float(m[2])
        elif m := re.fullmatch(r"T(\d+)", line):
            tool = tools[m[1]]
        elif m := re.fullmatch(r"(G0[01])?X(-?[\d.]+)Y(-?[\d.]+)", line):
            to = (float(m[2]), float(m[3]))
            if m[1] == "G01":
                holes.append((to, LineString([at, to]).buffer(tool / 2 + REACH, QUARTER)))
            elif m[1] is None:
                holes.append((to, disk(*to, tool + 2 * REACH)))
            at = to
        elif not re.match(r"(;.*|M48|FMAT,2|METRIC|G90|%|G05|M15|M16|M30|)$", line):
            raise Unreadable(f"{path}: {line!r}")
    return span[1] == "Plated", int(span[2]), int(span[3]), holes


def read_ipc(path):
    """The net of every pad, by component and pin."""
    names, nets = {}, defaultdict(set)
    for line in path.read_text().splitlines():
        if m := re.match(r"P  (NNAME\d+)\s+(.*\S)", line):
            names[m[1]] = m[2]
        elif re.match(r"3[12]7", line):
            net, ref, pin = line[3:17].strip(), line[20:26].strip(), line[27:31].strip()
            if ref and ref != "VIA":
                nets[ref, pin].add(names.get(net, net))
    return nets


# --- the board ----------------------------------------------------------------------------------------------


def check(fab, joined=(), groups=False):
    """The findings of one fab folder, and with `groups` its pieces by net."""
    layers = {}
    for path in sorted(fab.glob("*.gbr")):
        if "TF.FileFunction,Copper," in path.read_text():
            layer = Layer(path)
            layers[layer.function] = layer
    if not layers or None in layers:
        raise Unreadable(f"{fab}: no copper layers with their numbers")
    parent = {(n, i): (n, i) for n, layer in layers.items() for i in range(len(layer.pieces))}

    def find(a):
        while parent[a] != a:
            parent[a] = a = parent[parent[a]]
        return a

    def join(pieces):
        for a in pieces[1:]:
            parent[find(a)] = find(pieces[0])

    out = []
    for path in sorted(fab.glob("*.drl")):
        plated, first, last, holes = read_drill(path)
        for at, hole in holes if plated else ():
            hit = []
            for n in range(first, last + 1):
                if n not in layers:
                    raise Unreadable(f"{path}: spans layer {n}, which has no file")
                found = [(n, int(i)) for i in layers[n].tree.query(hole, predicate="intersects")]
                if not found and n in (first, last):
                    out.append(f"hole: the plated hole at {place(at)} touches no copper on layer {n}")
                hit += found
            join(hit)

    pads = []
    for n, layer in layers.items():
        for ref, pin, net, at, point in layer.pads:
            hit = layer.tree.query(point, predicate="intersects")
            if len(hit) != 1:
                raise Unreadable(f"{layer.path}: the pad {ref}.{pin} at {place(at)} is on no copper")
            pads.append((f"{ref}.{pin}", net, at, (n, int(hit[0]))))
    copper = {find(piece) for *_, piece in pads}
    for n, layer in sorted(layers.items()):
        for i, shape in enumerate(layer.pieces):
            if find((n, i)) not in copper:
                at = shape.representative_point()
                out.append(f"isolated: {shape.area:.3f} mm² of copper on layer {n} at {place((at.x, at.y))} has no pad")

    by_piece = defaultdict(set)
    for _, net, _, piece in pads:
        by_piece[find(piece)].add(net or "(no net)")
    out += [f"short: {' and '.join(sorted(nets))} are one piece of copper" for nets in by_piece.values() if len(nets) > 1]
    # Only now what the parts join: a short through a part is none of the copper's.
    for names in joined:
        join([piece for name, _, _, piece in pads if name in names])

    listed = []
    by_net = defaultdict(lambda: defaultdict(set))
    for name, net, at, piece in pads:
        if net and net != "N/C":
            by_net[net][find(piece)].add((name, at))
    for net, pieces in sorted(by_net.items()):
        names = [name for piece in pieces.values() for name, _ in piece]
        text = [show(p, names) for p in sorted(pieces.values(), key=lambda p: (-len(p), sorted(p)))]
        if len(pieces) > 1:
            out.append(f"open: {net} is in {len(pieces)} pieces: " + " | ".join(text))
        listed.append(f"{net} ({len(pieces)}): " + " | ".join(text))

    ipc = sorted(fab.glob("*.ipc"))
    if not ipc:
        raise Unreadable(f"{fab}: no IPC-D-356 file")
    nets = read_ipc(ipc[0])
    for name, net, _, _ in sorted(set((p[0], p[1], None, None) for p in pads)):
        ref, _, pin = name.partition(".")
        # The record has six columns for the component and four for the pin.
        known = nets.get((ref[:6], pin[:4]), set())
        if (net or "N/C") not in known:
            out.append(f"net: {name} is on {net or 'no net'} in the copper and on {', '.join(sorted(known)) or 'none'} in the netlist")
    return out, listed if groups else []


def place(at):
    return f"({at[0]:g}, {at[1]:g})"


def show(pads, names):
    """The names of pads; of one that `names` has several times the place as well."""
    return " ".join(name if names.count(name) == 1 else f"{name}@{place(at)}" for name, at in sorted(pads))


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("fab", nargs="+", type=Path)
    parser.add_argument("--groups", action="store_true")
    parser.add_argument("--joined", action="append", default=[], metavar="A+B")
    args = parser.parse_args(argv)
    status = 0
    for fab in args.fab:
        try:
            found, listed = check(fab, [set(j.split("+")) for j in args.joined], args.groups)
        except (Unreadable, OSError) as error:
            print(f"copper_check: {error}", file=sys.stderr)
            return 2
        print("\n".join([*listed, *found, f"{fab}: {len(found)} findings" if found else f"{fab}: ok"]))
        status = status or int(bool(found))
    return status


if __name__ == "__main__":
    sys.exit(main())
