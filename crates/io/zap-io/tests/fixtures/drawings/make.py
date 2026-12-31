"""Writes the DXF fixtures and the reference points of all drawings, with libraries that share no code with ours:

    uv run --with ezdxf==1.4.2 --with svgelements==1.9.6 make.py

`<file>.ref` has a line per point on a curve, `layer x y` in millimetres, y up; an empty line starts a curve. The tests
check that our curves run through them, and that our curves run nowhere else.
"""

from pathlib import Path

import ezdxf
from ezdxf.disassemble import recursive_decompose
import svgelements as svg

HERE = Path(__file__).parent


def enclosure():
    doc = ezdxf.new("R2010", setup=False)
    doc.units = ezdxf.units.MM
    for name in ("BOARD", "KEEPOUT", "ART", "Maße", "OFF"):
        doc.layers.add(name)
    doc.layers.get("OFF").off()
    msp = doc.modelspace()
    board = {"layer": "BOARD"}
    # 60 mm by 40 mm with corners of 3 mm and a notch for a connector; pieces in no order and direction.
    msp.add_line((57, 0), (40, 0), board)
    msp.add_arc((57, 3), 3, 270, 0, dxfattribs=board)
    msp.add_line((60, 37), (60, 3), board)
    msp.add_arc((57, 37), 3, 0, 90, dxfattribs=board)
    msp.add_line((3, 40), (57, 40), board)
    msp.add_arc((3, 37), 3, 90, 180, dxfattribs=board)
    msp.add_line((0, 3), (0, 37), board)
    msp.add_arc((3, 3), 3, 180, 270, dxfattribs=board)
    msp.add_line((3, 0), (25, 0), board)
    msp.add_lwpolyline([(25, 0), (25, 5), (40, 5), (40, 0)], dxfattribs=board)
    # A slot by bulges, an ellipse, a closed spline.
    msp.add_lwpolyline([(10, 18, 0, 0, 0), (20, 18, 0, 0, 1), (20, 22, 0, 0, 0), (10, 22, 0, 0, 1)], close=True, dxfattribs=board)
    msp.add_ellipse((45, 20), major_axis=(6, 2), ratio=0.5, dxfattribs=board)
    msp.add_spline(dxfattribs=board).set_closed([(28, 15, 0), (34, 15, 0), (34, 25, 0), (31, 28, 0), (28, 25, 0)])
    # Holes in blocks: scaled, mirrored, in an array, nested; on layer 0, so on the layer of the insert.
    hole = doc.blocks.new("HOLE", base_point=(1, 1))
    hole.add_circle((1, 1), 1.6)
    pair = doc.blocks.new("PAIR")
    pair.add_blockref("HOLE", (0, 0))
    pair.add_blockref("HOLE", (6, 0), dxfattribs={"xscale": 0.5, "yscale": 0.5})
    msp.add_blockref("HOLE", (5, 5), dxfattribs={**board, "column_count": 2, "column_spacing": 50, "row_count": 2, "row_spacing": 30})
    msp.add_blockref("PAIR", (12, 32), dxfattribs={**board, "rotation": 30, "xscale": -1})
    # Seen from below: the extrusion turns the x axis.
    msp.add_lwpolyline([(-30, 8), (-36, 8, 0, 0, 0.5), (-36, 12), (-30, 12)], close=True, dxfattribs={"layer": "KEEPOUT", "extrusion": (0, 0, -1)})
    art = {"layer": "ART"}
    msp.add_lwpolyline([(5, 25), (9, 27), (13, 25)], dxfattribs={**art, "const_width": 0.4})
    msp.add_spline([(42, 30), (46, 34), (50, 30), (54, 34)], dxfattribs=art).dxf.flags = 8
    hatch = msp.add_hatch(color=2, dxfattribs=art)
    hatch.paths.add_polyline_path([(20, 32), (26, 32), (26, 36, 0.4), (20, 36)], is_closed=True)
    edges = hatch.paths.add_edge_path()
    edges.add_line((22, 33), (24, 33))
    edges.add_arc((23, 33), 1, 0, 180)
    msp.add_text("60 mm", dxfattribs={"layer": "Maße"})
    msp.add_line((0, 0), (99, 99), {"layer": "OFF"})
    doc.saveas(HERE / "enclosure.dxf")
    doc.saveas(HERE / "enclosure-binary.dxf", fmt="bin")
    return doc


def inches():
    doc = ezdxf.new("R2000", setup=False)
    doc.units = ezdxf.units.IN
    msp = doc.modelspace()
    msp.add_polyline2d([(0, 0), (2, 0, 0.41421356237309503), (2.5, 0.5), (2.5, 1), (0, 1)], format="xyb", close=True, dxfattribs={"layer": "EDGE"})
    doc.saveas(HERE / "inches.dxf")
    return doc


def simple(e):
    """Lines, arcs, ellipses and splines instead of what is made of them."""
    if e.dxftype() in ("LWPOLYLINE", "POLYLINE"):
        yield from e.virtual_entities()
    elif e.dxftype() == "HATCH":
        for path in e.paths:
            if hasattr(path, "vertices"):
                line = ezdxf.entities.LWPolyline.new(dxfattribs={"layer": e.dxf.layer})
                line.set_points([(x, y, b) for x, y, b in path.vertices], format="xyb")
                line.closed = True
                yield from line.virtual_entities()
            else:
                for edge in path.edges:
                    if hasattr(edge, "radius"):
                        yield ezdxf.entities.Arc.new(dxfattribs={
                            "layer": e.dxf.layer, "center": edge.center, "radius": edge.radius,
                            "start_angle": edge.start_angle, "end_angle": edge.end_angle})
                    else:
                        yield ezdxf.entities.Line.new(dxfattribs={"layer": e.dxf.layer, "start": edge.start, "end": edge.end})
    else:
        yield e


def uniform_cubic(e, per_span=32):
    """A periodic spline by the formula of the uniform cubic B-spline; ezdxf runs over its ends."""
    p = [ezdxf.math.Vec2(v) for v in e.control_points]
    for i in range(len(p) - 3):
        for k in range(per_span + 1):
            t = k / per_span
            weights = ((1 - t) ** 3, 3 * t**3 - 6 * t**2 + 4, -3 * t**3 + 3 * t**2 + 3 * t + 1, t**3)
            yield sum((q * (w / 6) for q, w in zip(p[i:], weights)), ezdxf.math.Vec2())

def dxf_points(doc, scale, name):
    """Points on the curves themselves, not on approximations of them."""
    lines = []
    for made in recursive_decompose(doc.modelspace()):
        if made.dxftype() == "TEXT" or made.dxf.layer == "OFF":
            continue
        for e in simple(made):
            if e.dxftype() == "LINE":
                a, b = e.dxf.start, e.dxf.end
                points = [a.lerp(b, k / 4) for k in range(5)]
            else:
                points = list(uniform_cubic(e) if e.dxftype() == "SPLINE" and e.closed else e.flattening(0.005))
            # What a block draws on layer 0 is on the layer of the insert.
            layer = "BOARD" if made.dxf.layer == "0" else made.dxf.layer
            lines.append("")
            lines.extend(f"{layer} {v.x * scale:.9f} {v.y * scale:.9f}" for v in points)
    (HERE / name).write_text("\n".join(lines) + "\n")


def svg_points(name):
    # Points are transformed, not the curves: a skewed arc of svgelements is not where it should be. The view box of
    # 192 by 96 units is 48 mm by 24 mm.
    image = svg.SVG.parse(str(HERE / f"{name}.svg"), ppi=96, reify=False)
    unit = 25.4 / 96
    lines = []
    for e in image.elements():
        if not isinstance(e, svg.Shape) or e.values.get("display") == "none" or e.id == "box":
            continue
        for segment in svg.Path(e).segments(transformed=False):
            if isinstance(segment, svg.Move):
                continue
            lines.append("")
            for k in range(33):
                p = e.transform.point_in_matrix_space(segment.point(k / 32))
                lines.append(f"{e.id or '-'} {p.x * unit:.9f} {24 - p.y * unit:.9f}")
    (HERE / f"{name}.svg.ref").write_text("\n".join(lines) + "\n")


dxf_points(enclosure(), 1.0, "enclosure.dxf.ref")
dxf_points(inches(), 25.4, "inches.dxf.ref")
svg_points("logo")
