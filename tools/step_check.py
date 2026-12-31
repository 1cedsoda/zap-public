#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.11"
# dependencies = ["cadquery-ocp==8.0.1.2.0"]
# ///
"""Read a STEP file written by `zap export --step` with an independent reader (Open CASCADE through OCP) and
report what it finds, as JSON on standard output.

    uv run tools/step_check.py board.step

Reported, each as Open CASCADE reads it, not as our writer meant it:
- `status`: the reader's return status (`ok` when the file transferred);
- `solids`: per solid, its volume in mm^3, whether `BRepCheck_Analyzer` finds it valid, its colour and
  the name of the product (part) it belongs to, in the order the reader yields them;
- `volume`: the volume of every placed solid of the assembly (mm^3); `bbox`: the bounding box of the whole assembly (mm);
- `occurrences`: the names of the components of the root assembly with their placement's translation.
Exit status 1 when the file does not read or a solid is invalid.
"""

import json
import sys

from OCP.BRepCheck import BRepCheck_Analyzer
from OCP.Bnd import Bnd_Box
from OCP.BRepBndLib import BRepBndLib
from OCP.BRepGProp import BRepGProp
from OCP.GProp import GProp_GProps
from OCP.IFSelect import IFSelect_RetDone
from OCP.Quantity import Quantity_Color
from OCP.STEPCAFControl import STEPCAFControl_Reader
from OCP.TCollection import TCollection_ExtendedString
from OCP.TDF import TDF_Label
from OCP.collections import Sequence_TDF_Label as TDF_LabelSequence
from OCP.TDataStd import TDataStd_Name
from OCP.TDocStd import TDocStd_Document
from OCP.TopAbs import TopAbs_SOLID
from OCP.TopExp import TopExp_Explorer
from OCP.XCAFDoc import XCAFDoc_ColorType, XCAFDoc_DocumentTool


def name_of(label):
    attr = TDataStd_Name()
    if label.FindAttribute(TDataStd_Name.GetID_s(), attr):
        return attr.Get().ToExtString()
    return ""


def main(path):
    doc = TDocStd_Document(TCollection_ExtendedString("XmlOcaf"))
    reader = STEPCAFControl_Reader()
    reader.SetColorMode(True)
    reader.SetNameMode(True)
    status = reader.ReadFile(path)
    if status != IFSelect_RetDone or not reader.Transfer(doc):
        print(json.dumps({"status": "unreadable"}))
        return 1
    shapes = XCAFDoc_DocumentTool.ShapeTool_s(doc.Main())
    colors = XCAFDoc_DocumentTool.ColorTool_s(doc.Main())

    solids = []
    occurrences = []
    lo = Bnd_Box()
    total = 0.0

    def colour(shape):
        c = Quantity_Color()
        for kind in (XCAFDoc_ColorType.XCAFDoc_ColorSurf, XCAFDoc_ColorType.XCAFDoc_ColorGen):
            if colors.GetColor(shape, kind, c):
                # Open CASCADE keeps colours as linear RGB; STEP's COLOUR_RGB is sRGB.
                r, g, b = (Quantity_Color.Convert_LinearRGB_To_sRGB_s(v) for v in (c.Red(), c.Green(), c.Blue()))
                return [round(r, 3), round(g, 3), round(b, 3)]
        return None

    def walk(label, product):
        """The solids of a part, or of what an assembly in the assembly is put together from."""
        children = TDF_LabelSequence()
        shapes.GetComponents_s(label, children)
        if children.Length() == 0:
            walk_part(label, product)
        for k in range(1, children.Length() + 1):
            ref = TDF_Label()
            shapes.GetReferredShape_s(children.Value(k), ref)
            if ref.Tag() not in seen:
                seen.add(ref.Tag())
                walk(ref, name_of(ref))

    def walk_part(label, product):
        shape = shapes.GetShape_s(label)
        explorer = TopExp_Explorer(shape, TopAbs_SOLID)
        while explorer.More():
            solid = explorer.Current()
            props = GProp_GProps()
            BRepGProp.VolumeProperties_s(solid, props)
            solids.append({
                "product": product,
                "volume": props.Mass(),
                "valid": BRepCheck_Analyzer(solid).IsValid(),
                "color": colour(solid),
            })
            explorer.Next()

    roots = TDF_LabelSequence()
    shapes.GetFreeShapes(roots)
    for r in range(1, roots.Length() + 1):
        root = roots.Value(r)
        root_shape = shapes.GetShape_s(root)
        BRepBndLib.AddOptimal_s(root_shape, lo, False, False)
        explorer = TopExp_Explorer(root_shape, TopAbs_SOLID)
        while explorer.More():
            props = GProp_GProps()
            BRepGProp.VolumeProperties_s(explorer.Current(), props)
            total += props.Mass()
            explorer.Next()
        components = TDF_LabelSequence()
        shapes.GetComponents_s(root, components)
        for k in range(1, components.Length() + 1):
            comp = components.Value(k)
            ref = TDF_Label()
            shapes.GetReferredShape_s(comp, ref)
            t = shapes.GetLocation_s(comp).Transformation().TranslationPart()
            occurrences.append({
                "name": name_of(comp),
                "product": name_of(ref),
                "at": [round(t.X(), 6), round(t.Y(), 6), round(t.Z(), 6)],
            })
        seen = set()
        for k in range(1, components.Length() + 1):
            ref = TDF_Label()
            shapes.GetReferredShape_s(components.Value(k), ref)
            if ref.Tag() not in seen:
                seen.add(ref.Tag())
                walk(ref, name_of(ref))
        if components.Length() == 0:
            walk_part(root, name_of(root))

    lower, upper = lo.CornerMin(), lo.CornerMax()
    xmin, ymin, zmin = lower.X(), lower.Y(), lower.Z()
    xmax, ymax, zmax = upper.X(), upper.Y(), upper.Z()
    report = {
        "status": "ok",
        "solids": solids,
        "volume": total,
        "bbox": [xmin, ymin, zmin, xmax, ymax, zmax],
        "occurrences": occurrences,
    }
    print(json.dumps(report))
    return 0 if all(s["valid"] for s in solids) else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1]))
