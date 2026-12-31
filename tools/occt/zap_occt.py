"""The Open CASCADE engine of ZapDesigner's `CadKernel` port (`zap_geom::cad`), a program of its own: one STEP
file in on standard input, its tessellation out on standard output. `tools/occt.sh` installs it.

    zap-occt --version      the engine as JSON (`EngineId`), without loading Open CASCADE
    zap-occt                one request

Request: one line of JSON (`{"schema": 1, "chord": nm, "angle": microdegrees, "bytes": n}`), then the n bytes of the
STEP file. Response: a `Model` as JSON and exit status 0, or the reason on standard error and exit status 1.
Lengths are integer nanometers whatever unit the file uses, colours are sRGB with 8 bits per channel.

Open CASCADE is LGPL-2.1 with an exception, its Python binding OCP Apache-2.0; neither is linked into or shipped
with ZapDesigner, and any other program that speaks this contract can take this one's place.
"""

import importlib.metadata
import json
import os
import sys

SCHEMA = 1
# Raised when this file changes the result for the same request and Open CASCADE version.
ADAPTER = 1
# More triangles are no part body but an error in the file or the tolerance.
MAX_TRIANGLES = 4_000_000


class Failed(Exception):
    """The request cannot be answered; the text says why."""


def engine():
    # The binding's version is Open CASCADE's with two more numbers of its own.
    return {
        "name": "opencascade",
        "version": importlib.metadata.version("cadquery-ocp-novtk"),
        "adapter": ADAPTER,
    }


def read_request(stream):
    try:
        request = json.loads(stream.readline())
        schema, count = request["schema"], request["bytes"]
        chord, angle = request["chord"], request["angle"]
    except (ValueError, KeyError, TypeError) as e:
        raise Failed(f"the request is not valid: {e!r}") from e
    if schema != SCHEMA:
        raise Failed(f"the request has schema {schema}, this engine reads {SCHEMA}")
    step = stream.read(count)
    if len(step) != count:
        raise Failed(f"the request announces {count} bytes and has {len(step)}")
    return step, chord / 1e6, angle / 1e6 * 3.141592653589793 / 180.0


class Importer:
    def __init__(self, chord, angle):
        self.chord = chord
        self.angle = angle
        self.parts = []
        self.planes = []
        self.triangles = 0
        self.unmeshed = 0

    def run(self, step):
        import io

        from OCP.collections import Sequence_TCollection_AsciiString as Names
        from OCP.collections import Sequence_TDF_Label
        from OCP.IFSelect import IFSelect_RetDone
        from OCP.STEPCAFControl import STEPCAFControl_Reader
        from OCP.TCollection import TCollection_ExtendedString
        from OCP.TDocStd import TDocStd_Document
        from OCP.TopLoc import TopLoc_Location
        from OCP.XCAFDoc import XCAFDoc_DocumentTool

        doc = TDocStd_Document(TCollection_ExtendedString("XmlOcaf"))
        reader = STEPCAFControl_Reader()
        reader.SetColorMode(True)
        reader.SetNameMode(True)
        if reader.ReadStream("model.step", io.BytesIO(step)) != IFSelect_RetDone:
            raise Failed("the file is not readable as STEP")
        names, angles, solid_angles = Names(), Names(), Names()
        reader.ChangeReader().FileUnits(names, angles, solid_angles)
        units = sorted({names.Value(i).ToCString().lower() for i in range(1, names.Length() + 1)})
        if not reader.Transfer(doc):
            raise Failed("the file holds no shape Open CASCADE can build")
        self.shapes = XCAFDoc_DocumentTool.ShapeTool_s(doc.Main())
        self.colors = XCAFDoc_DocumentTool.ColorTool_s(doc.Main())
        roots = Sequence_TDF_Label()
        self.shapes.GetFreeShapes(roots)
        for i in range(1, roots.Length() + 1):
            self.label(roots.Value(i), TopLoc_Location(), None, "")
        if not self.parts:
            raise Failed("the file holds no surface to draw")
        notes = []
        if self.unmeshed:
            notes.append(f"{self.unmeshed} faces could not be tessellated and are missing")
        return {
            "schema": SCHEMA,
            "engine": engine(),
            "units": units,
            "parts": self.parts,
            "planes": self.planes,
            "notes": notes,
        }

    def label(self, label, location, color, name):
        """Everything under `label`, placed at `location`; `color` and `name` are those of the assembly around it,
        which hold where the label has none of its own."""
        from OCP.collections import Sequence_TDF_Label
        from OCP.TDF import TDF_Label

        name = self.name_of(label) or name
        if self.shapes.IsReference_s(label):
            location = location.Multiplied(self.shapes.GetLocation_s(label))
            color = self.color_of_label(label) or color
            target = TDF_Label()
            self.shapes.GetReferredShape_s(label, target)
            self.label(target, location, color, name)
            return
        color = self.color_of_label(label) or color
        if self.shapes.IsAssembly_s(label):
            components = Sequence_TDF_Label()
            self.shapes.GetComponents_s(label, components)
            for i in range(1, components.Length() + 1):
                self.label(components.Value(i), location, color, name)
            return
        self.shape(self.shapes.GetShape_s(label), location, color, name)

    def shape(self, shape, location, color, name):
        from OCP.BRepMesh import BRepMesh_IncrementalMesh
        from OCP.TopAbs import TopAbs_FACE, TopAbs_SOLID
        from OCP.TopExp import TopExp_Explorer

        BRepMesh_IncrementalMesh(shape, self.chord, False, self.angle, False)
        solids = TopExp_Explorer(shape, TopAbs_SOLID)
        while solids.More():
            solid = solids.Current()
            self.faces(TopExp_Explorer(solid, TopAbs_FACE), location, self.color_of(solid) or color, name)
            solids.Next()
        # Surface models: faces that bound no solid.
        self.faces(TopExp_Explorer(shape, TopAbs_FACE, TopAbs_SOLID), location, color, name)

    def faces(self, faces, location, color, name):
        """One part per colour, in the order the colours appear."""
        from OCP.BRep import BRep_Tool
        from OCP.TopAbs import TopAbs_REVERSED
        from OCP.TopLoc import TopLoc_Location
        from OCP.TopoDS import TopoDS

        by_color = {}
        while faces.More():
            face = TopoDS.Face(faces.Current()) if hasattr(TopoDS, "Face") else TopoDS.Face_s(faces.Current())
            faces.Next()
            own = TopLoc_Location()
            mesh = BRep_Tool.Triangulation_s(face, own)
            if mesh is None:
                self.unmeshed += 1
                continue
            self.triangles += mesh.NbTriangles()
            if self.triangles > MAX_TRIANGLES:
                raise Failed(f"the model has more than {MAX_TRIANGLES} triangles")
            placed = location.Multiplied(own).Transformation()
            # A mirrored placement turns the triangles around, as a reversed face does.
            flip = (face.Orientation() == TopAbs_REVERSED) != placed.IsNegative()
            key = self.color_of(face) or color
            if key not in by_color:
                by_color[key] = Part(len(self.parts), name, key)
                self.parts.append(by_color[key].data)
            plane = by_color[key].add(mesh, placed, flip, planar(face))
            if plane:
                self.planes.append(plane)

    def name_of(self, label):
        from OCP.TDataStd import TDataStd_Name

        attribute = TDataStd_Name()
        if label.FindAttribute(TDataStd_Name.GetID_s(), attribute):
            return attribute.Get().ToExtString()
        return ""

    def color_of(self, shape):
        return self.color(lambda kind, out: self.colors.GetColor(shape, kind, out))

    def color_of_label(self, label):
        return self.color(lambda kind, out: self.colors.GetColor_s(label, kind, out))

    def color(self, get):
        from OCP.Quantity import Quantity_Color, Quantity_ColorRGBA
        from OCP.XCAFDoc import XCAFDoc_ColorType

        found = Quantity_ColorRGBA()
        for kind in (XCAFDoc_ColorType.XCAFDoc_ColorSurf, XCAFDoc_ColorType.XCAFDoc_ColorGen):
            if get(kind, found):
                c = found.GetRGB()
                # Open CASCADE keeps linear RGB, STEP and the scene sRGB.
                srgb = (Quantity_Color.Convert_LinearRGB_To_sRGB_s(v) for v in (c.Red(), c.Green(), c.Blue()))
                return tuple(min(255, max(0, round(v * 255))) for v in (*srgb, found.Alpha()))
        return None


def planar(face):
    from OCP.BRepAdaptor import BRepAdaptor_Surface
    from OCP.GeomAbs import GeomAbs_BezierSurface, GeomAbs_BSplineSurface, GeomAbs_Plane

    kind = BRepAdaptor_Surface(face).GetType()
    if kind == GeomAbs_Plane:
        return True
    if kind not in (GeomAbs_BezierSurface, GeomAbs_BSplineSurface):
        return False
    # Some exporters write every surface as a spline.
    from OCP.BRep import BRep_Tool
    from OCP.GeomLib import GeomLib_IsPlanarSurface

    return GeomLib_IsPlanarSurface(BRep_Tool.Surface_s(face), 1e-4).IsPlanar()


class Part:
    def __init__(self, index, name, color):
        self.index = index
        self.vertices = {}
        self.data = {"name": name, "color": color, "positions": [], "indices": []}

    def add(self, mesh, placed, flip, is_plane):
        """Adds a face's triangles; the plane it lies in if it is one."""
        positions, indices = self.data["positions"], self.data["indices"]
        # The placement as numbers: a call per vertex through the binding would dominate the run time.
        m = [[placed.Value(r, c) for c in range(1, 5)] for r in range(1, 4)]
        points, ids = [], []
        for i in range(1, mesh.NbNodes() + 1):
            node = mesh.Node(i)
            x, y, z = node.X(), node.Y(), node.Z()
            point = tuple(round((r[0] * x + r[1] * y + r[2] * z + r[3]) * 1e6) for r in m)
            points.append(point)
            index = self.vertices.get(point)
            if index is None:
                index = self.vertices[point] = len(positions)
                positions.append(point)
            ids.append(index)
        nx = ny = nz = 0.0
        for i in range(1, mesh.NbTriangles() + 1):
            a, b, c = (k - 1 for k in mesh.Triangle(i).Get())
            if flip:
                b, c = c, b
            if len({ids[a], ids[b], ids[c]}) < 3:
                continue
            indices.extend((ids[a], ids[b], ids[c]))
            if is_plane:
                p, q, r = points[a], points[b], points[c]
                ux, uy, uz = q[0] - p[0], q[1] - p[1], q[2] - p[2]
                vx, vy, vz = r[0] - p[0], r[1] - p[1], r[2] - p[2]
                nx += uy * vz - uz * vy
                ny += uz * vx - ux * vz
                nz += ux * vy - uy * vx
        length = (nx * nx + ny * ny + nz * nz) ** 0.5
        if not is_plane or length == 0.0:
            return None
        return {
            "part": self.index,
            "normal": [round(n / length * 1e9) for n in (nx, ny, nz)],
            # From nm^2 to um^2.
            "area": round(length / 2e6),
            "min": [min(p[k] for p in points) for k in range(3)],
            "max": [max(p[k] for p in points) for k in range(3)],
        }


def main():
    if sys.argv[1:] == ["--version"]:
        print(json.dumps(engine()))
        return 0
    # Open CASCADE prints its messages to standard output, which carries the answer.
    answer = os.fdopen(os.dup(1), "w", encoding="utf-8")
    os.dup2(2, 1)
    try:
        step, chord, angle = read_request(sys.stdin.buffer)
        model = Importer(chord, angle).run(step)
    except Failed as e:
        print(f"zap-occt: {e}", file=sys.stderr)
        return 1
    json.dump(model, answer, separators=(",", ":"))
    answer.close()
    return 0


if __name__ == "__main__":
    status = main()
    sys.stdout.flush()
    sys.stderr.flush()
    # Open CASCADE's documents crash now and then when the interpreter tears them down; the answer is complete.
    os._exit(status)
