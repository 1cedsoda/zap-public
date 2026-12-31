/// The facts of the `schematic` facet. They only say how a module is drawn, never what is connected. Implied in
/// `x.sch.zap`.

use std::units::*
use std::geometry::*
use std::electrical::*

fact(schematic) struct SymbolPlacement { subject: Instance, at: Option<Point>, rot: Option<Angle>, mirror: Option<Bool> }
/// The pose of a symbol on the module's canvas, y up; `rot` is a multiple of 90deg and counts from the drawing of the
/// symbol. Without `rot` a part with two pins on a supply or a ground stands upright by itself.
fn place(subject: Instance, at: Option<Point> = None, rot: Option<Angle> = None, mirror: Option<Bool> = None) -> SymbolPlacement {
  SymbolPlacement { subject, at, rot, mirror }
}

enum LabelStyle { name, input, output, bidir, power, ground }
fact(schematic) struct Label { at: Conn, style: LabelStyle }
/// How the net's label is drawn: at every pin of a net or port, or at one pin.
fn label(at: Conn, style: LabelStyle = name) -> Label { Label { at, style } }

fact(schematic) struct Wire { from: Subject, to: Subject, via: [Point] }
/// The way the wire between two connected points takes, or the bus between two interface values, in horizontal and
/// vertical legs.
fn wire(from: Subject, key to: Subject, via: [Point] = []) -> Wire { Wire { from, to, via } }

fact(schematic) struct Expand { subject: Instance }
/// Draws a submodule inline.
fn expand(subject: Instance) -> Expand { Expand { subject } }

fact(schematic) struct SchematicStyle { subjects: Set<Subject>, color: Option<String>, width: Option<Length> }
fn style(subjects: Set<Subject>, color: Option<String> = None, width: Option<Length> = None) -> SchematicStyle {
  SchematicStyle { subjects, color, width }
}
