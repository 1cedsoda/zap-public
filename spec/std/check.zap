/// Queries over a finished design and the one fact a `check` states (spec section 11).

use std::units::*
use std::electrical::*
use std::i18n::{Text, tr}
use std::design::{Purpose, Obligation}
use std::layers::{Layer, Side}
use std::fab::{AssemblyService, FabProfile, PackageClass}
use std::geometry::*

/// Where on the board something is. `gap` is what there is where a limit is not kept: a distance, a width, a drill or what
/// a statement asks for; `waive(.., min:)` goes by it. What only a statement says has no `area`.
struct Place { layer: Option<Layer>, area: Option<Region>, gap: Option<Length> }
enum Severity { error, warning, info }

fact(any) struct Finding {
  severity: Severity, code: String, at: Set<Subject>, message: Text, labels: [(Subject, Text)], hint: Option<Text>,
  place: Option<Place>, fix: Option<String>,
}
/// `fix` is a statement to add after the one at fault; tools offer it as a change.
fn finding(
  severity: Severity, code: String, key at: Set<Subject>, message: Option<Text> = None, labels: [(Subject, Text)] = [],
  hint: Option<Text> = None, place: Option<Place> = None, fix: Option<String> = None,
) -> Finding {
  Finding { severity, code, at, message: message.or(tr(code)), labels, hint, place, fix }
}

/// A bound that `require` states for one field, at one point; `stated` is the statement.
struct RequirementOf { point: Conn, set: Range<Any>, level: Level, because: Option<String>, stated: Requirement }
/// A bound that `provide` states for one field, at one point.
struct ProvisionOf { point: Conn, set: Range<Any>, because: Option<String>, stated: Provision }
/// What the sources of a net state for one field, and who states it. Without a source `set` is what the net settled to,
/// if that is bounded; where nothing is `known` it is empty.
struct Carried { set: Range<Any>, known: Bool, by: [ProvisionOf] }
/// What the consumers of a net draw together. `known` where somebody draws and there is a most they can draw.
struct Drawn { set: Range<Any>, known: Bool, by: [RequirementOf] }
extern fn provided(n: Conn, f: FieldRef) -> Carried from kernel
extern fn drawn(n: Conn, f: FieldRef) -> Drawn from kernel
/// The statements the value of a net without a source comes from, for labels.
extern fn stated_at(n: Conn, f: FieldRef) -> [Subject] from kernel
extern fn requirements(n: Conn, f: FieldRef) -> [RequirementOf] from kernel
/// The bounds that anybody states for a field of this name, each once for a net: `required("length")`.
extern fn required(field: String) -> [RequirementOf] from kernel
/// Whether the amounts of several pins add up in a field (`through`).
extern fn adds_up(n: Conn, f: FieldRef) -> Bool from kernel
/// Whether a field is one value for the whole net (`across`).
extern fn is_potential(n: Conn, f: FieldRef) -> Bool from kernel

/// The net a pin, port or name is on.
extern fn net_of(x: Subject) -> Conn from kernel
/// Whether a net reaches a port of the root, or of a board on the panel that the root is.
extern fn is_outside(n: Conn) -> Bool from kernel
/// The pins on a net and on every net that conductors join to it.
extern fn pins_on(n: Conn) -> [Pin] from kernel
/// Whether two nets are one, or conductors join them.
extern fn same_system(a: Conn, b: Conn) -> Bool from kernel
/// Whether two nets are not of two boards of one panel: those are cut apart and share nothing.
extern fn same_board(a: Conn, b: Conn) -> Bool from kernel
/// Whether a net is the first of those that conductors join, so that a rule about all of them speaks once.
extern fn leads(n: Conn) -> Bool from kernel
/// The parts that have these pins, each once.
extern fn parts_of(pins: Set<Conn>) -> [Instance] from kernel
/// The first part for each set of nets, over conductors, that parts have pins with a meaning on. Of many parts on a bus it
/// leaves one for each supply, which is all a rule about supplies has to compare.
extern fn first_on_each(parts: Set<Instance>, meaning: Meaning) -> [Instance] from kernel
/// The nets that a part has pins with a meaning on, each once: with `Supply` its rails.
extern fn nets_with(part: Instance, meaning: Meaning) -> [Conn] from kernel
/// Whether a part is one of a module, or of one derived from it: `made_from(p, Resistor)`.
extern fn made_from(part: Instance, module: Set<Instance>) -> Bool from kernel
/// The purposes that name a net, or one that conductors join to it.
extern fn purposes_on(n: Conn) -> [Purpose] from kernel
/// What meanings need of one net: every pin on a bus may say so again, so `stated` are the statements that agree.
struct Demand { net: Conn, by: Meaning, stated: [Obligation] }
extern fn demands() -> [Demand] from kernel
/// The groups in which these parts, and conductors, join these nets.
extern fn joined_by(nets: Set<Conn>, parts: Set<Instance>) -> [[Conn]] from kernel

/// Whether two meanings are the same one, whatever their arguments.
extern fn means(a: Meaning, b: Meaning) -> Bool from kernel
extern fn has_meaning(x: Subject, meaning: Meaning) -> Bool from kernel
/// `purpose(r, PullUp(sda))` as it is written next to the `let` of a part; `none` where the net has no name there.
extern fn purpose_call(part: Instance, meaning: Meaning, net: Conn) -> Option<String> from kernel
/// The nets and pins a purpose names.
extern fn arguments(meaning: Meaning) -> [Conn] from kernel

extern fn has_port(self: Instance, of: Interface<Any>) -> Bool from kernel
extern fn pairs_of<T>(a: Set<T>, b: Set<T>) -> [(T, T)] from kernel
/// Pairs of copper closer than `within`, on one layer.
// ---- the finished board: only a check with a parameter `target: FabProfile` sees it --------------------------------------
extern fn copper_pairs(within: Length) -> [(CopperPiece, CopperPiece)] from kernel
/// A piece of copper; `of` is the part or the statement that puts it there.
struct CopperPiece { net: Conn, layer: Layer, shape: Region, of: Subject }
/// The clearance the target asks between two pieces.
fn clearance_of(target: FabProfile, a: CopperPiece, b: CopperPiece) -> Length { target.min_clearance }

enum ItemKind { pad, track, area, via, part, marking, region, bend, statement, body, board }
/// Something on the board: `of` is the part or the statement it belongs to, `name` the number of a pad, `on` the name of
/// its net.
struct Item { of: Subject, kind: ItemKind, name: String, net: Option<Conn>, on: String }
/// What a statement can state below a limit.
enum StatedKind { track_width, clearance, bundle_spacing, zone_clearance, drill }
/// A rule about the stackups of the board, its vias and bends, and the process that makes them (`FabProfile.process`).
enum StackRule {
  via_kind, via_span, via_drill, via_ring, via_aspect, via_in_pad, via_backdrill, via_stacking, via_spacing,
  layer_region, bend_radius, bend_keepout, stackup, stiffener,
}
/// A place where a limit is not kept: `size` is what there is, `limit` what was asked for. Of several items the first is
/// at fault: the one stated nearest to the root, of equals the later one.
struct Spot {
  items: [Item], size: Length, limit: Length,
  /// Two things that overlap rather than come close, or something that lies on the board in part.
  overlap: Bool,
  /// How many lines of silkscreen, into how many pieces a net falls, or how many parts lie on the board.
  count: Int,
  what: Option<StatedKind>,
  place: Option<Place>, fix: Option<String>,
  /// Of `stack_faults`: what is wrong, and whose limit it is, in English. Of `courtyard_overlaps`: a free place, and the
  /// part it is free for; empty where none was found.
  detail: String, source: Option<String>,
  /// Of bodies: the fold states in which it is so; empty on a board that does not bend.
  states: String,
}
/// Copper of two nets on one layer.
extern fn copper_gaps(below: Length) -> [Spot] from kernel
/// Tracks, and necks and strips of areas.
extern fn narrow_copper(below: Length) -> [Spot] from kernel
extern fn small_holes(pads: Length, vias: Length) -> [Spot] from kernel
/// The copper around plated holes.
extern fn thin_rings(pads: Length, vias: Length) -> [Spot] from kernel
/// Vias whose hole is not smaller than their pad.
extern fn ringless_vias() -> [Spot] from kernel
/// Vias that join fewer than two copper layers.
extern fn one_layer_vias() -> [Spot] from kernel
/// Hole walls; `vias` counts between two vias of one net.
extern fn hole_gaps(below: Length, vias: Length) -> [Spot] from kernel
/// Copper near the edge of the board; not of what `outside_board` names.
extern fn edge_gaps(below: Length) -> [Spot] from kernel
/// Copper of any net nearer to the holes without copper of a part than this, one spot for each piece of copper and part, the
/// copper first; `count` is how many of its holes are.
extern fn hole_copper(below: Length) -> [Spot] from kernel
/// Zones nearer to such holes than the clearance they state, but not nearer than `beyond`: those are of `hole_copper`.
extern fn pour_gaps(beyond: Length) -> [Spot] from kernel
/// Parts, and copper of statements, outside the board, one spot for each, the parts first. `overlap` where it only reaches
/// over the edge; `count` is how many parts lie on the board.
extern fn outside_board() -> [Spot] from kernel
/// The dams of solder mask between openings of two nets.
extern fn mask_gaps(below: Length) -> [Spot] from kernel
/// Silkscreen by part or marking.
extern fn thin_silk(below: Length) -> [Spot] from kernel
/// Gaps in copper of one net that close, within one shape or between two: those that keep two pieces apart where nothing
/// beside them joins the pieces, and those from 1 mm on.
extern fn copper_slits(below: Length) -> [Spot] from kernel
/// Strips of solder mask that are lost within one opening, or between openings of one net.
extern fn mask_slits(below: Length) -> [Spot] from kernel
/// Gaps in silkscreen that close, one spot for each part or marking; `count` is how many.
extern fn silk_slits(below: Length) -> [Spot] from kernel
extern fn silk_on_mask(below: Length) -> [Spot] from kernel
/// Of parts on one side.
extern fn courtyard_overlaps() -> [Spot] from kernel
/// Nets whose pads the copper does not join; an item for each pad, those of the smaller pieces first.
extern fn open_nets() -> [Spot] from kernel
/// Pieces of copper areas that no pad is on, of nets that have pads; not those that a zone keeps with `islands: keep`.
extern fn islands() -> [Spot] from kernel
/// Ends of tracks and vias that reach nothing of their net.
extern fn loose_ends() -> [Spot] from kernel
/// Zones without copper.
extern fn empty_zones() -> [Spot] from kernel
/// Widths, clearances and drills that statements state.
extern fn stated_below(width: Length, clearance: Length, drill: Length) -> [Spot] from kernel
/// What breaks a rule of the stackup.
extern fn stack_faults(rule: StackRule) -> [Spot] from kernel
/// Bodies that overlap in some fold state: of two parts, or of a part or the board and what stands beside the board.
extern fn body_collisions() -> [Spot] from kernel
/// Clearances between bodies that are not kept: the two bodies, then the `clearance` that states it.
extern fn body_gaps() -> [Spot] from kernel
/// Parts higher than a `keepin` allows: the part, then the `keepin`.
extern fn tall_parts() -> [Spot] from kernel

// ---- assembly (section 12.9) ---------------------------------------------------------------------------------------------

/// What one of those who put parts on the board does with it: a check with a parameter `assembly: Assembly` beside its
/// `target` runs once for each. The `smt` and `tht` stages of one provider are one order.
struct Assembly {
  by: String,
  /// The service with its limits; none where nobody published any, as in house or by hand.
  services: [AssemblyService],
  /// The parts of its `smt` stages for each side, and those of its other stages.
  top: [Instance], bottom: [Instance], others: [Instance],
  /// The provider makes the panel, with rails and fiducials around the boards.
  in_panel: Bool,
  /// Of one order; none where the context does not say.
  boards: Option<Int>,
}
/// The box around the outline, and the first stackup.
struct FinishedBoard { of: Subject, width: Length, height: Length, thickness: Length, copper_layers: Int,
  /// How many lines a panel is broken apart along; none on a board that is made alone.
  break_lines: Int,
  /// Those of them that are V-scores.
  scores: Int,
}
extern fn finished_board() -> FinishedBoard from kernel
/// Parts whose leads, or whose balls, sit closer from centre to centre.
extern fn fine_pitch(parts: Set<Instance>, leads: Length, balls: Length) -> [Spot] from kernel
/// Parts with two lands and a shorter body.
extern fn small_chips(parts: Set<Instance>, below: Length) -> [Spot] from kernel
/// Pairs of parts on one side, one of the classes `of` and one of the classes `to`, by body and lands.
extern fn part_gaps(parts: Set<Instance>, of: [PackageClass], to: [PackageClass], below: Length) -> [Spot] from kernel
/// Parts near the outer edge of the board, on a panel near the lines it is broken apart along, by body and lands; not
/// those that reach over it.
extern fn parts_at_edge(parts: Set<Instance>, below: Length) -> [Spot] from kernel
/// Copper near the outer edge or a break line; `edge_gaps` counts cutouts too.
extern fn copper_at_edge(below: Length) -> [Spot] from kernel
/// Those of the parts that sit on a side, in one spot; none without any.
extern fn parts_on(parts: Set<Instance>, side: Side) -> [Spot] from kernel
/// The fiducials on a side; `size` is how far the centre is from the outer edge.
extern fn fiducials(side: Side) -> [Spot] from kernel
/// Parts with openings in the stencil whose area by that of their walls is below `ratio`. The worst land is named, `size`
/// is the thickest stencil that prints it, and `count` how many there are.
extern fn thin_apertures(parts: Set<Instance>, stencil: Length, ratio: Ratio) -> [Spot] from kernel
/// Parts with two lands and a body of at most `up_to`, one of them left by copper around `solid` of its edge or more, the
/// other around less than half of that; the first one is named first.
extern fn unlike_lands(parts: Set<Instance>, up_to: Length, solid: Ratio) -> [Spot] from kernel
/// Parts with plated holes that an area as large as a square of `plane` joins around `solid` of their edge or more; an item
/// and one in `count` for each hole.
extern fn solid_holes(parts: Set<Instance>, plane: Length, solid: Ratio) -> [Spot] from kernel
/// Open vias that cut into the edge of a land, or are larger than `drill` in one wider than 1 mm: the land and the via.
extern fn open_vias(parts: Set<Instance>, drill: Length) -> [Spot] from kernel
// ---- signals and supplies on the finished board (section 12.8) ----------------------------------------------------------

/// How far a signal runs: along the centre lines from pin to pin, of a net with more than two between those that are
/// farthest apart, with the barrels of its vias. `delay` is as wide as the model is uncertain, `typical` its nominal value.
/// `whole` where copper joins the ends; `leads` marks the signal the others are matched to.
struct Reach {
  of: Subject, name: String, length: Length, delay: Time, typical: Time, vias: Int, whole: Bool, leads: Bool,
  place: Option<Place>,
}
/// The signals that a fact of `std::si` or a relation of tracks is about, or the nets of any other subject.
extern fn reaches(of: Subject) -> [Reach] from kernel
/// All that a net has of one cross-section. `impedance` is that against the reference planes, for a net of a pair the
/// differential one; it is `known` over a plane. `gap` is the distance to the other half of a pair where that runs beside.
struct Stretch {
  item: Item, width: Length, gap: Option<Length>, length: Length, known: Bool, impedance: Impedance, place: Option<Place>,
}
extern fn stretches(n: Conn) -> [Stretch] from kernel
/// A net that a `route` or a relation gives an impedance profile, with what that asks of it.
struct Profiled { net: Conn, impedance: Impedance, stated: Subject }
extern fn profiled() -> [Profiled] from kernel
/// Where tracks have no plane of a supply or a return under or over them. `count` is how many planes end there, `size` how
/// long the gap is.
extern fn return_gaps(nets: Set<Conn>, margin: Length) -> [Spot] from kernel
/// Vias that change the plane of a signal and have no via that joins the two planes, and none of `bridges` between them,
/// `within` the distance.
extern fn return_vias(nets: Set<Conn>, within: Length, bridges: Set<Instance>) -> [Spot] from kernel
/// Pairs of nets that run side by side for longer than `longer` while closer than `gap`, or than `widths` times the width of
/// the aggressor. `size` is how long. The two halves of a pair do not count.
extern fn parallel_runs(
  aggressors: Set<Conn>, victims: Set<Conn>, longer: Length, gap: Option<Length>, widths: Ratio, across: Bool,
) -> [Spot] from kernel
/// Pins with fewer than `count` vias near their pads; `count` of the spot is what there is.
extern fn few_vias(pins: Set<Conn>, count: Int, drill: Length, within: Length) -> [Spot] from kernel
/// Necks and strips of the areas of a net.
extern fn plane_necks(net: Conn, on: Option<Layer>, below: Length) -> [Spot] from kernel
/// How much of the area under a part a net covers on a layer; `none` for a part without a courtyard.
extern fn plane_share(under: Instance, net: Conn, on: Layer) -> Option<Ratio> from kernel

// ---- spacing by voltage (section 12.10) ----------------------------------------------------------------------------------------

/// A distance that the copper of `a` keeps from that of `b`, without `b` from all other copper. Of two pieces on an outer layer
/// the larger value of the two counts: `lead` of a pad, `covered` of copper under the solder mask, `bare` of any other;
/// `inner` counts inside. `creepage` is along the surface, where slots narrower than `groove` do not count. `edge` and `holes`
/// ask for the same distance to the edge of the board and to holes without copper, `solid` for places where only the laminate
/// is between the two.
struct Apart {
  a: Set<Conn>, b: Option<Set<Conn>>, inner: Length, covered: Length, bare: Length, lead: Length, creepage: Length,
  groove: Length, edge: Bool, holes: Bool, solid: Bool,
}
/// Hands the distances to the routers and the pours.
extern fn keep_apart(needs: [Apart]) -> [Finding] from kernel

/// Two groups of nets with the voltage there can be between them; one group beside itself where its voltage is a range.
struct PotentialPair { a: [Conn], b: [Conn], most: Voltage }
/// Nets without a known voltage; `shown` are the first of them.
struct Unknown { nets: [Conn], shown: [Conn] }
/// What is known of the voltages between the nets of a design. `outside` are those of the `unknown` that leave the board: at a
/// connector, or at a port of the root. `high` have at least the voltage asked for and are in no statement about insulation.
/// `strangers` belong to different grounds. `top` is the highest voltage of a net that keeps its sign, `swing` the highest peak
/// of one that changes it.
struct Potentials {
  pairs: [PotentialPair], unknown: Unknown, outside: Unknown, high: [Conn], strangers: [(Conn, Conn)], top: Voltage,
  swing: Voltage,
}
/// `grounds` are the nets that voltages count from, those of one potential together. Nets of one of `mains`, and nets on the
/// two sides of one of `barriers`, are not paired.
extern fn potentials(grounds: [[Conn]], mains: [Any], barriers: [Any], high: Voltage) -> Potentials from kernel

enum NearKind { clearance, creepage, border, solid }
/// A place where a distance handed to `keep_apart` is not kept; `need` is its index.
struct Near { spot: Spot, need: Int, kind: NearKind }
extern fn too_close() -> [Near] from kernel
/// The direct current a pin draws from a net, and the voltage lost on the way from the source of the net to its pad, of
/// several cases the most. Not `known` where no copper leads there.
struct Drop { net: Conn, pin: Conn, current: Current, drop: Voltage, known: Bool, place: Option<Place> }
/// Of these nets or pins, or of every net whose current the design states.
extern fn drops(of: Option<Set<Conn>>) -> [Drop] from kernel
/// `neck`: the narrowest place of an area on the way of the current, or the copper around a pad in it.
enum ConductorKind { track, neck, via }
/// Copper that gets warmer than the context allows (`copper_rise`): of each net and kind the warmest, `count` is how many
/// there are. `limit` is the current that warms it by just `allowed`. `needed` is the width that carries `current`; for a
/// via `width` is its hole, and so many `vias` carry the current together.
struct WarmCopper {
  net: Conn, kind: ConductorKind, item: Item, current: Current, limit: Current, rise: Temperature, allowed: Temperature,
  width: Length, needed: Length, vias: Int, count: Int, place: Option<Place>,
}
extern fn warm_copper() -> [WarmCopper] from kernel
/// A net that means `Supply` and whose current nobody states, with the pins that say nothing.
struct SilentSupply { net: Conn, pins: [Conn] }
extern fn silent_supplies() -> [SilentSupply] from kernel
