"""Writes the pictures and the reference points of what they show, with libraries that share no code with ours:

    uv run --with pillow==12.0.0 --with shapely==2.1.2 --with numpy==2.3.5 make_pictures.py

The shapes are drawn sixteen times as large and averaged. `<file>.ref` has a point per line in pixels, y up: of
`logo-picture.ref` on the edges of the shapes, of `strokes.ref` on the middle of the lines; an empty line starts another curve.
"""

import math
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw
from shapely.geometry import LineString, Point, Polygon
from shapely.ops import unary_union

HERE = Path(__file__).parent
W, H, N = 400, 200, 16


def render(shape):
    image = Image.new("L", (W * N, H * N), 255)
    draw = ImageDraw.Draw(image)
    for part in getattr(shape, "geoms", [shape]):
        for ring, ink in [(part.exterior, 0), *((hole, 255) for hole in part.interiors)]:
            draw.polygon([(x * N - 0.5, (H - y) * N - 0.5) for x, y in ring.coords], fill=ink)
    return image.resize((W, H), Image.BOX)


def write(name, curves):
    text = ""
    for curve in curves:
        n = max(2, int(curve.length))
        points = [curve.interpolate(i / n, normalized=True) for i in range(n + 1)]
        text += "".join(f"{p.x:.4f} {p.y:.4f}\n" for p in points) + "\n"
    (HERE / name).write_text(text)


def logo():
    ring = Point(90, 100).buffer(70, 64) - Point(90, 100).buffer(52, 64)
    bolt = Polygon([(104, 158), (62, 92), (88, 92), (74, 44), (120, 112), (92, 112)])
    bars = [LineString([(190, 40 + 30 * i), (370, 60 + 30 * i)]).buffer(w / 2) for i, w in enumerate((14, 8, 4, 2))]
    square = Polygon([(200, 150), (260, 150), (260, 190), (200, 190)]) - Point(230, 170).buffer(12, 64)
    dot = Point(330, 170).buffer(9, 64)
    shape = unary_union([ring, bolt, *bars, square, dot])
    grey = render(shape)
    grey.save(HERE / "logo.png", optimize=True)
    rings = [r for part in shape.geoms for r in (part.exterior, *part.interiors)]
    write("logo-picture.ref", rings)
    # In colour with the losses of JPEG, and white on nothing.
    a = np.asarray(grey, dtype=float)[..., None] / 255
    colour = a * np.array([250, 245, 235]) + (1 - a) * np.array([20, 40, 120])
    Image.fromarray(colour.round().astype("uint8")).save(HERE / "logo.jpg", quality=88)
    clear = np.full((H, W, 4), 255, dtype="uint8")
    clear[..., 3] = 255 - np.asarray(grey)
    Image.fromarray(clear).save(HERE / "logo-white.png", optimize=True)
    # As a camera held on its side writes it.
    exif = Image.Exif()
    exif[0x0112] = 6
    grey.transpose(Image.ROTATE_90).save(HERE / "logo-turned.jpg", quality=95, exif=exif)


def strokes():
    lines = [
        (LineString([(20, 20), (180, 60)]), 9),
        (LineString([(100, 40), (80, 150)]), 6),
        (LineString([(20, 180), (60, 180), (60, 120), (20, 120)]), 5),
        (LineString([(120, 180), (190, 110)]), 3),
        (Point(290, 100).buffer(70, 64).exterior, 8),
        (LineString([(250 + 80 * t / 40, 100 + 30 * math.sin(t / 40 * math.tau)) for t in range(41)]), 4),
    ]
    render(unary_union([line.buffer(w / 2) for line, w in lines])).save(HERE / "strokes.png", optimize=True)
    write("strokes.ref", [line for line, _ in lines])


def photo():
    y, x = np.mgrid[0:H, 0:W]
    ball = np.clip(1 - np.hypot(x - 280, y - 100) / 90, 0, 1)
    grey = 255 * x / (W - 1) * (1 - ball)
    Image.fromarray(grey.round().astype("uint8")).save(HERE / "photo.png", optimize=True)


def shape():
    """The outline of a board, to the border of the picture."""
    image = Image.new("1", (120, 60), 0)
    ImageDraw.Draw(image).ellipse((50, 20, 70, 40), fill=1)
    image.save(HERE / "shape.png", optimize=True)


logo()
strokes()
shape()
photo()
