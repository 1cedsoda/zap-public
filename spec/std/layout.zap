/// The facts of the `layout` facet: poses, copper, outline, regions. Implied in `x.pcb.zap`.

use std::units::*
use std::geometry::*
use std::layers::*

// ---- poses ----------------------------------------------------------------------------------------------------------

fact(layout) struct Placement {
  subject: Instance, at: Option<Point>, rot: Option<Angle>, side: Option<Side>, mirror: Option<Axis>, locked: Option<Bool>,
}
/// The pose of an instance in the frame of the instance that contains it. Unstated components stay open. `mirror`
/// mirrors the layout of a module about its own axis on the same side of the board (spec section 12.7).
fn place(
  subject: Instance, at: Option<Point> = None, rot: Option<Angle> = None, side: Option<Side> = None,
  mirror: Option<Axis> = None, locked: Option<Bool> = None,
) -> Placement {
  Placement { subject, at, rot, side, mirror, locked }
}

/// Where a part stands on the board, as mechanical design says it.
struct ImportedPlace { at: Point, rot: Angle, side: Side }
/// The place of the part `name` in the IDX file `path`: `place(j1, at: p.at, rot: p.rot, side: p.side)`.
extern fn import_placement(path: String, name: String) -> ImportedPlace from kernel

// ---- outline and regions ----------------------------------------------------------------------------------------------

fact(layout) struct BoardOutline { shape: Region, radius: Length }
/// The board's edge. Exactly one per board.
fn board_outline(shape: Region, radius: Length = 0mm) -> BoardOutline { BoardOutline { shape, radius } }
/// The rectangle around the courtyards of `parts`, grown by `margin`.
extern fn fits(parts: Set<Instance>, margin: Length = 0mm) -> Region from kernel

enum StiffenerMaterial { fr4, polyimide, steel }
/// A plate glued to one face of a flexible region.
struct Stiffener { area: Region, thickness: Length, material: StiffenerMaterial = fr4, side: Side = bottom }
fact(layout) struct StackupRegion { stack: Stackup, area: Region, layers: {String: String}, stiffeners: [Stiffener] }
/// The stackup of a part of the board. The first region is the root; `layers` says which of its copper layers those of
/// another region continue (`{"L1": "L3", "L2": "L4"}`), without it the same ones.
fn stackup_region(
  stack: Stackup, area: Region, layers: {String: String} = {}, stiffeners: [Stiffener] = [],
) -> StackupRegion {
  StackupRegion { stack, area, layers, stiffeners }
}
enum BendUse {
  /// Bent when it is installed, then left alone.
  static,
  /// Bent again and again in use.
  dynamic,
}
fact(layout) struct Bend { from: Point, to: Point, radius: Length, angle: Angle, usage: BendUse }
/// A bend across a flexible region along the line `from` to `to`, the middle of the bent strip. `radius` is that of the
/// inner face; the side away from the first region turns by `angle`, a positive one towards the top.
fn bend(from: Point, key to: Point, radius: Length, angle: Angle, usage: BendUse = static) -> Bend {
  Bend { from, to, radius, angle, usage }
}
fact(layout) struct FoldState { name: String, angles: {String: Angle} }
/// A position the board is folded into, for the views and the checks in three dimensions: the angles of some bends by
/// name, the others are at theirs. `flat` and `bent` exist without being stated.
fn fold_state(key name: String, angles: {String: Angle}) -> FoldState { FoldState { name, angles } }
enum BreakUse {
  /// The row of holes across a tab.
  tab,
  /// A V-score, cut into both faces.
  score,
}
fact(layout) struct BreakLine { from: Point, to: Point, by: BreakUse }
/// A line a panel is broken apart along. Parts and copper keep the distances of the assembly service from it, and a
/// `score` is written for the fab.
fn break_line(from: Point, key to: Point, by: BreakUse = tab) -> BreakLine { BreakLine { from, to, by } }

// ---- copper areas --------------------------------------------------------------------------------------------------------

enum ZoneConnect { solid, thermal(spoke: Length = 0.3mm, gap: Length = 0.25mm) }
enum Islands { remove, keep }

fact(layout) struct Zone {
  net: Conn, layer: Layer, area: Option<Region>, clearance: Length, connect: ZoneConnect, priority: Int, islands: Islands,
}
/// A copper pour of `net`, constructed on every build. Without `area` it covers the board.
fn zone(
  net: Conn, key on: Layer, area: Option<Region> = None, clearance: Length = 0.3mm, connect: ZoneConnect = thermal(),
  priority: Int = 0, islands: Islands = remove,
) -> Zone {
  Zone { net, layer: on, area, clearance, connect, priority, islands }
}

// ---- tracks ------------------------------------------------------------------------------------------------------------------

/// `through` is drilled through the whole board, `blind` from an outer layer to an inner one, `buried` between inner
/// layers, `micro` by laser through one dielectric.
enum ViaKind { through, blind, buried, micro }
/// `filled` is closed with resin or copper, `capped` is also plated over: flat, as a via in a pad has to be.
enum ViaFill { unfilled, filled, capped }
/// What the solder mask does with a via: leaves it `open`, covers it, or closes the hole.
enum ViaTent { open, tented, plugged }
/// A second drill from `from` that takes the end of a through via away beyond `to`, the last layer that stays joined; at
/// most `stub` of it may stay.
struct Backdrill { to: Layer, stub: Length, from: Side = bottom }

/// One item of a track's path. The span between two positioned items is manual unless `auto` or `guided` stands
/// between them; `manual` says so where the path has no other item. A via states `drill` and `diameter` together, or has
/// those of the process.
enum TrackItem {
  node(id: String, at: Option<Point> = None, width: Option<Length> = None),
  via(
    id: String, at: Option<Point> = None, span: (Layer, Layer) = (top, bottom), kind: ViaKind = through,
    diameter: Option<Length> = None, drill: Option<Length> = None, fill: ViaFill = unfilled, tent: ViaTent = tented,
    backdrill: [Backdrill] = [],
  ),
  junction(id: String, at: Option<Point> = None),
  manual,
  auto(layer: Option<Layer> = None, width: Option<Length> = None),
  guided([TrackItem]),
}

fact(layout) struct Track {
  ends: [Anchor], width: Option<Length>, clearance: Option<Length>, layer: Option<Layer>, path: [TrackItem],
  cut: Option<Region>,
}
/// Copper that joins `ends` in order. Without `path` every span is automatic. A `path` has at most two ends: where one is
/// left out, the track stops at the last item, and without any it also starts at the first. An end that is a net is no
/// place there but the net of the track: `track([gnd], path: [via(id: "v", at: p)])` is a via in a pour. `cut` is taken out
/// of the copper.
fn track(
  ends: [Anchor], width: Option<Length> = None, clearance: Option<Length> = None, on: Option<Layer> = None,
  path: [TrackItem] = [], cut: Option<Region> = None,
) -> Track {
  Track { ends, width, clearance, layer: on, path, cut }
}

/// The impedance of a trace, or of a pair whose halves are `gap` apart, on `layers` over the planes of `reference`. The
/// router works out the width on each layer (`std::si::impedance_profile`).
struct ImpedanceProfile {
  single: Option<Impedance>, diff: Option<Impedance>, layers: [Layer], reference: Conn, gap: Length = 0.2mm,
}

/// The form of a meander: `amplitude` is how far a lobe reaches from the line, at most, `spacing` the gap between its
/// legs. A `trombone` runs back and forth beside the line and needs an amplitude of two legs or more, an `accordion` has
/// lobes at right angles, a `sawtooth` low teeth at 45 degrees.
enum TuneStyle {
  accordion(amplitude: Length = 1mm, spacing: Length = 0.2mm),
  trombone(amplitude: Length = 1mm, spacing: Length = 0.2mm),
  sawtooth(amplitude: Length = 0.4mm, spacing: Length = 0.2mm),
}
/// The side of a track lobes stand on, seen along it.
enum TuneSide { both, left, right }

fact(layout) struct Tune {
  tracks: [Track], to: Option<Length>, tol: Length, skew: Option<Length>, style: TuneStyle, side: TuneSide,
  between: Option<(Anchor, Anchor)>,
}
/// Lengthens each of `tracks` with meanders to `to`, a length or a range; without it, to the longest of them within `tol`.
/// The two tracks of a `bundle` of two are a pair: they get their lobes together, then the shorter one its own until they
/// differ by at most `skew`. The nodes stay as stated: the lobes are made anew on every build.
fn tune(
  ..tracks: [Track], to: Option<Length> = None, tol: Length = 0.1mm, skew: Option<Length> = None,
  style: TuneStyle = accordion(), side: TuneSide = both, between: Option<(Anchor, Anchor)> = None,
) -> Tune {
  Tune { tracks, to, tol, skew, style, side, between }
}

fact(layout) struct Route {
  nets: Set<Conn>, width: Option<Length>, clearance: Option<Length>, on: Option<[Layer]>, vias: [ViaKind],
  profile: Option<ImpedanceProfile>,
}
/// Lets the router join every net of `nets` that tracks do not join yet. A route naming a net beats `route(all)`.
fn route(
  nets: Set<Conn>, width: Option<Length> = None, clearance: Option<Length> = None, on: Option<[Layer]> = None,
  vias: [ViaKind] = [through], profile: Option<ImpedanceProfile> = None,
) -> Route {
  Route { nets, width, clearance, on, vias, profile }
}

// ---- generated copper ------------------------------------------------------------------------------------------------------

/// The sides of a teardrop: hollow, or straight lines.
enum TeardropStyle { curved, straight }
fact(layout) struct Teardrops { nets: Set<Conn>, style: TeardropStyle, length: Length, width: Length }
/// Widens the tracks of `nets` towards the pads and vias they end on, where there is room: half as long as the pad is wide
/// and as wide as the pad, but no longer than `length` and no wider than `width`.
fn teardrops(
  nets: Set<Conn>, style: TeardropStyle = curved, length: Length = 1mm, width: Length = 2mm,
) -> Teardrops {
  Teardrops { nets, style, length, width }
}

fact(layout) struct ViaFence {
  tracks: [Track], net: Conn, pitch: Length, offset: Length, clearance: Length, drill: Option<Length>,
  diameter: Option<Length>,
}
/// Vias of `net` around `tracks`, `offset` from their centre lines and at most `pitch` apart; tracks closer to each other
/// than twice the offset share one fence. A place without room is left out.
fn via_fence(
  ..tracks: [Track], net: Conn, pitch: Length, offset: Length, clearance: Length = 0mm, drill: Option<Length> = None,
  diameter: Option<Length> = None,
) -> ViaFence {
  ViaFence { tracks, net, pitch, offset, clearance, drill, diameter }
}

fact(layout) struct Stitching {
  net: Conn, at: Pattern, clearance: Length, drill: Option<Length>, diameter: Option<Length>,
}
/// A via of `net` at each point of the pattern `at` that has room, `clearance` from other copper where nothing asks for
/// more: `stitching(gnd, at: grid(pitch: (3mm, 3mm), extent: area))`.
fn stitching(
  net: Conn, at: Pattern, clearance: Length = 0mm, drill: Option<Length> = None, diameter: Option<Length> = None,
) -> Stitching {
  Stitching { net, at, clearance, drill, diameter }
}
// ---- free copper objects, rooms, keepouts --------------------------------------------------------------------------------------

fact(layout) struct Copper { net: Conn, layer: Layer, shape: Region }
/// Constructed copper of any shape.
fn copper(net: Conn, key on: Layer, shape: Region) -> Copper { Copper { net, layer: on, shape } }

fact(layout) struct Room { subject: Instance, area: Option<Region> }
/// The parts of `subject` stay in `area` and all others out of it; without an area it is the rectangle around them.
fn room(subject: Instance, area: Option<Region> = None) -> Room { Room { subject, area } }

enum KeepoutKind { copper, vias, parts, all }
fact(layout) struct Keepout { area: Region, on: [Layer], of: KeepoutKind }
fn keepout(area: Region, on: [Layer] = [top, bottom], of: KeepoutKind = all) -> Keepout { Keepout { area, on, of } }
fact(layout) struct Keepin { area: Region, height: Length }
/// The most height parts may have in `area`.
fn keepin(area: Region, height: Length) -> Keepin { Keepin { area, height } }

fact(layout) struct LayoutStyle { subjects: Set<Subject>, color: String }
fn style(subjects: Set<Subject>, color: String) -> LayoutStyle { LayoutStyle { subjects, color } }

// ---- dimensions of the board's drawings ----------------------------------------------------------------------------------------

/// What a dimension measures.
enum Measure {
  distance(a: Anchor, b: Anchor, along: Option<Axis>, offset: Length),
  angle(at: Anchor, a: Anchor, b: Anchor, radius: Length),
  radius(of: Placeable, toward: Angle),
  diameter(of: Placeable, toward: Angle),
  ordinate(point: Anchor, along: Axis, from: Anchor, offset: Length),
}
/// Drawn in the board view and in the fabrication drawing; nothing is laid out by it.
fact(layout) struct Dimension { measure: Measure }
/// The distance of two points, or how far they are apart `along` one axis. The line stands `offset` beside them: to the left
/// on the way from `a` to `b`, above them along `x` and to their right along `y`; a negative one on the other side.
fn dimension(a: Anchor, key b: Anchor, key along: Option<Axis> = None, offset: Length = 3mm) -> Dimension {
  Dimension { measure: distance(a: a, b: b, along: along, offset: offset) }
}
/// The angle at a point, counterclockwise from `a` to `b`, on an arc of `radius`.
fn angle_dimension(at: Anchor, key a: Anchor, key b: Anchor, radius: Length = 5mm) -> Dimension {
  Dimension { measure: angle(at: at, a: a, b: b, radius: radius) }
}
/// The radius of a circle, an arc or a round hole (of a pin, or the first one of a part), written on its side `toward`.
fn radius_dimension(of: Placeable, toward: Angle = 45deg) -> Dimension {
  Dimension { measure: radius(of: of, toward: toward) }
}
fn diameter_dimension(of: Placeable, toward: Angle = 45deg) -> Dimension {
  Dimension { measure: diameter(of: of, toward: toward) }
}
/// How far a point is from the datum `from` along an axis, at the end of a line of the length `offset` across it.
fn ordinate_dimension(point: Anchor, key along: Axis, from: Anchor = origin, offset: Length = 3mm) -> Dimension {
  Dimension { measure: ordinate(point: point, along: along, from: from, offset: offset) }
}
// ---- lands (in `package` modules) -------------------------------------------------------------------------------------------------

enum PadLayers { near, far, through }
fact(layout) struct Pad {
  id: String, shape: Region, at: Point, rot: Angle, layers: PadLayers, drill: Option<Length>, slot: Option<Point>,
  plated: Bool, mask: Option<Length>, paste: Option<Length>, pasted: Bool, pin: Option<String>,
}
/// One pad of a land pattern: SMD on `near` (or on `far`, the other side of the board) with mask and paste, or `through` with a round `drill` or a `slot` (width and
/// height of the hole). A hole that is not `plated` has no copper. `mask` and `paste` are how far their openings reach
/// beyond the copper on every side; without them the target's values hold. A pad that is not `pasted` and a through pad
/// have no paste. `pin` names the pin the pad is for, for parts without `pads`.
fn pad(
  id: String, shape: Region, at: Point, rot: Angle = 0deg, layers: PadLayers = near, drill: Option<Length> = None,
  slot: Option<Point> = None, plated: Bool = true, mask: Option<Length> = None, paste: Option<Length> = None,
  pasted: Bool = true, pin: Option<String> = None,
) -> Pad {
  Pad { id, shape, at, rot, layers, drill, slot, plated, mask, paste, pasted, pin }
}
fact(layout) struct Footprint { name: String, rows: Int }
/// The name of a land pattern in fabrication files. Pins without a pad of their own take the pads in the order of the
/// pattern; with `rows` they are that many equal runs of pins, taken in turns (`a[0]`, `b[0]`, `a[1]`, ..).
fn footprint(name: String, rows: Int = 1) -> Footprint { Footprint { name, rows } }
fact(layout) struct Line { layer: Layer, shape: Curve, width: Length }
/// A stroke of silkscreen or assembly drawing.
fn line(on: Layer, shape: Curve, width: Length = 0.12mm) -> Line { Line { layer: on, shape, width } }
fact(layout) struct Marking { layer: Layer, shape: Region }
/// Silkscreen, courtyard or fab drawing of a footprint or board.
fn marking(on: Layer, shape: Region) -> Marking { Marking { layer: on, shape } }
