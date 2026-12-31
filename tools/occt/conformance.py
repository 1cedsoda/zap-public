#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.11"
# dependencies = ["cadquery-ocp-novtk==8.0.1.1.0"]
# ///
"""Draws the STEP files of the `CadKernel` conformance suite (`zap_geom::cad::conformance`) with Open CASCADE. Their
measures are the numbers below, which the suite states again. Run it only to change the files:

    uv run tools/occt/conformance.py crates/geom/zap-geom/src/cad/conformance
    ZAP_BLESS=1 cargo nextest run -p zap --test it cad::
"""

import re
import sys
from pathlib import Path

from OCP.BRepBuilderAPI import BRepBuilderAPI_MakeFace, BRepBuilderAPI_MakePolygon
from OCP.BRepPrimAPI import BRepPrimAPI_MakeBox, BRepPrimAPI_MakeCylinder, BRepPrimAPI_MakePrism
from OCP.gp import gp_Ax1, gp_Ax2, gp_Dir, gp_Pnt, gp_Trsf, gp_Vec
from OCP.Interface import Interface_Static
from OCP.Quantity import Quantity_Color, Quantity_TypeOfColor
from OCP.STEPCAFControl import STEPCAFControl_Writer
from OCP.STEPControl import STEPControl_StepModelType
from OCP.TCollection import TCollection_ExtendedString
from OCP.TDataStd import TDataStd_Name
from OCP.TDocStd import TDocStd_Document
from OCP.TopAbs import TopAbs_FACE
from OCP.TopExp import TopExp_Explorer
from OCP.TopLoc import TopLoc_Location
from OCP.XCAFDoc import XCAFDoc_ColorType, XCAFDoc_DocumentTool


class Drawing:
    def __init__(self, name):
        self.doc = TDocStd_Document(TCollection_ExtendedString("XmlOcaf"))
        self.shapes = XCAFDoc_DocumentTool.ShapeTool_s(self.doc.Main())
        self.colors = XCAFDoc_DocumentTool.ColorTool_s(self.doc.Main())
        self.root = self.shapes.NewShape()
        self.name(self.root, name)

    def name(self, label, name):
        TDataStd_Name.Set_s(label, TCollection_ExtendedString(name))

    def product(self, name, shape, rgb):
        label = self.shapes.AddShape(shape, False)
        self.name(label, name)
        self.colors.SetColor(label, color(rgb), XCAFDoc_ColorType.XCAFDoc_ColorSurf)
        return label

    def place(self, product, name, trsf):
        self.name(self.shapes.AddComponent(self.root, product, TopLoc_Location(trsf)), name)

    def write(self, path, unit):
        self.shapes.UpdateAssemblies()
        Interface_Static.SetCVal_s("write.step.unit", unit)
        writer = STEPCAFControl_Writer()
        writer.SetColorMode(True)
        writer.SetNameMode(True)
        writer.Transfer(self.doc, STEPControl_StepModelType.STEPControl_AsIs)
        writer.Write(str(path))
        # The time stamp is the only thing that differs between two runs.
        text = path.read_text()
        path.write_text(re.sub(r"'\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d'", "'2026-12-24T00:00:00'", text, count=1))


def color(rgb):
    return Quantity_Color(*(v / 255 for v in rgb), Quantity_TypeOfColor.Quantity_TOC_sRGB)


def moved(x, y, z, half_turn=False):
    trsf = gp_Trsf()
    if half_turn:
        trsf.SetRotation(gp_Ax1(gp_Pnt(0, 0, 0), gp_Dir(0, 0, 1)), 3.141592653589793)
    trsf.SetTranslationPart(gp_Vec(x, y, z))
    return trsf


def so8():
    d = Drawing("SO8")
    housing = BRepPrimAPI_MakeBox(gp_Pnt(-1.95, -2.45, 0.1), gp_Pnt(1.95, 2.45, 1.5)).Solid()
    body = d.product("housing", housing, (40, 40, 40))
    faces = TopExp_Explorer(housing, TopAbs_FACE)
    while faces.More():
        face = faces.Current()
        from OCP.BRepGProp import BRepGProp
        from OCP.GProp import GProp_GProps

        props = GProp_GProps()
        BRepGProp.SurfaceProperties_s(face, props)
        if abs(props.CentreOfMass().Z() - 1.5) < 1e-9:
            d.colors.SetColor(d.shapes.AddSubShape(body, face), color((255, 255, 255)), XCAFDoc_ColorType.XCAFDoc_ColorSurf)
        faces.Next()
    profile = BRepBuilderAPI_MakePolygon()
    for x, z in [(3, 0), (3, 0.2), (2.6, 0.2), (2.6, 0.9), (1.95, 0.9), (1.95, 0.7), (2.4, 0.7), (2.4, 0)]:
        profile.Add(gp_Pnt(x, -0.2, z))
    profile.Close()
    foot = BRepPrimAPI_MakePrism(BRepBuilderAPI_MakeFace(profile.Wire()).Face(), gp_Vec(0, 0.4, 0)).Shape()
    lead = d.product("lead", foot, (200, 200, 205))
    d.place(body, "housing", moved(10, 0, 0.5))
    for i in range(4):
        y = -1.905 + 1.27 * i
        d.place(lead, f"lead {i + 1}", moved(10, y, 0.5, half_turn=True))
        d.place(lead, f"lead {8 - i}", moved(10, y, 0.5))
    return d


def header():
    d = Drawing("HEADER-1x4")
    block = BRepPrimAPI_MakeBox(gp_Pnt(-5.08, 0, -1.27), gp_Pnt(5.08, 2.54, 1.27)).Solid()
    d.place(d.product("block", block, (48, 48, 54)), "block", moved(0, 0, 0))
    axis = gp_Ax2(gp_Pnt(0, -3, 0), gp_Dir(0, 1, 0))
    pin = d.product("pin", BRepPrimAPI_MakeCylinder(axis, 0.32, 11.54).Solid(), (212, 175, 55))
    for i in range(4):
        d.place(pin, f"pin {i + 1}", moved(-3.81 + 2.54 * i, 0, 0))
    return d


if __name__ == "__main__":
    target = Path(sys.argv[1])
    so8().write(target / "so8.step", "MM")
    header().write(target / "header_inch.step", "INCH")
