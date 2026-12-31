/// What keeps nets of different voltage apart (spec section 12.10): the mains a board is fed from, the barriers between its
/// circuits, and the surroundings it is made for. The rules that judge the board by it are in `std::layout::spacing`.

use std::units::*

/// IEC 60664-1, 4.3: where in an installation the equipment is connected. `cat_i` has its overvoltages limited outside,
/// `cat_ii` is fed from an outlet, `cat_iii` is part of the fixed installation, `cat_iv` stands at its origin.
enum OvervoltageCategory { cat_i, cat_ii, cat_iii, cat_iv }
/// IEC 60664-1, 4.5: `degree_1` is dry and clean, `degree_2` has condensation at times, `degree_3` conductive dirt or
/// expected condensation. Degree 4 has no creepage distances in the standard.
enum PollutionDegree { degree_1, degree_2, degree_3 }
/// By the comparative tracking index of the surface: from 600, from 400, from 175, from 100. Common FR4 is `group_iiia`;
/// the datasheet of the laminate says so.
enum MaterialGroup { group_i, group_ii, group_iiia, group_iiib }
/// `functional` lets the circuit work and protects nobody. `basic` protects where nothing fails, `supplementary` is the
/// second one behind it, `reinforced` does the work of both.
enum InsulationClass { functional, basic, supplementary, reinforced }
/// What covers the outer copper: nothing, the solder mask on tracks and areas, or a conformal coating over the assembled
/// board.
enum Coating { bare, solder_mask, conformal }

/// Which revision of IPC-2221 says how far apart copper has to be for the circuit to work: B of 2012 or C of 2023.
/// `strictest` takes the larger distance of the two for each voltage and each kind of copper, so a board that keeps it keeps
/// both.
enum Ipc2221 { strictest, revision_b, revision_c }

/// Where a board has to work. What is not stated and needed is `spacing.unstated`; without a `material` or a `coating` the
/// worst one counts.
struct Environment {
  pollution: Option<PollutionDegree> = None,
  /// The highest place it is used at.
  altitude: Option<Length> = None,
  material: Option<MaterialGroup> = None,
  coating: Option<Coating> = None,
  ipc_2221: Ipc2221 = strictest,
}

fact(any) struct Mains { nets: Set<Conn>, nominal: Voltage, category: OvervoltageCategory, between: Voltage }
/// These nets are fed from the mains: `nominal` is the r.m.s. voltage from line to neutral, `between` the one between lines
/// where there are several. They keep the distances of functional insulation from each other. List a pin that is `nc` but
/// has the voltage, such as the free contact of a relay, too.
fn mains(
  nets: Set<Conn>, key nominal: Voltage, category: OvervoltageCategory, between: Option<Voltage> = None,
) -> Mains {
  Mains { nets, nominal, category, between: between.or(nominal) }
}

fact(any) struct Insulation {
  of: Set<Conn>, others: Option<Set<Conn>>, class: InsulationClass, working: Option<Voltage>, impulse: Option<Voltage>,
  edge: Bool, holes: Bool,
}
/// The nets of `of` are insulated from those of `others`, without it from all other copper of the board. `working` is the
/// highest r.m.s. or DC voltage across the barrier in normal use and `impulse` the highest surge; nets of `mains` have both
/// from there. `edge` and `holes` keep the distance to the edge of the board and to holes without copper as well, where metal
/// may touch it. A `functional` one says that nobody has to be protected; without an `impulse` the distance is the one of
/// IPC-2221 for the `working` voltage.
fn insulation(
  of: Set<Conn>, key class: InsulationClass, others: Option<Set<Conn>> = None, working: Option<Voltage> = None,
  impulse: Option<Voltage> = None, edge: Bool = false, holes: Bool = false,
) -> Insulation {
  Insulation { of, others, class, working, impulse, edge, holes }
}
