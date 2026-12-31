/// Production panels (spec section 12.11): several boards of one or more designs in one piece, with rails for the machines,
/// fiducials, tooling holes, and the tabs or V-scores they are broken apart at. All of it is ordinary geometry: what is in
/// here, a panel module of a project can state as well.
///
/// ```
/// context Series { root: Panel(of: [Main]), quantity: 20 }                         // the solver chooses the array
/// context Pair   { root: Panel(of: [Main, Sensor], array: (2, 3)) }                // three of each
/// context Scored { root: Panel(of: [Main], by: score) }                            // for boards of one size
/// ```
///
/// Each board is laid out as it is alone, from its own pins, and then put on the panel. `quantity` of the context counts
/// panels.

use std::units::*
use std::geometry::*
use std::fab::{JlcpcbPanel, PanelRules}
use std::mech::Fiducial
use std::package::Package

/// How the boards come apart. `tabs`: a routed gap around every board, bridged by tabs with a row of holes (mouse bites).
/// `score`: V-grooves along the edges of boards without a gap; each goes straight across the whole panel.
enum BreakBy { tabs, score }

/// One board on the panel: which of the designs, and where its origin lies.
struct PanelBoard { of: Int, at: Point = origin, turn: Angle = 0deg }
/// One end of a bridge between a board and what is beside it: the middle of its row of holes, which runs along `turn`, and
/// the edge of the board there, `from` one side of the bridge `to` the other. A bridge between two boards has two.
struct BreakTab { at: Point, turn: Angle = 0deg, from: Point, to: Point }
struct ScoreLine { from: Point, to: Point }

/// How the boards lie on a panel. The panel solver makes it (`zap solve panel`) and hands it to the root of a context that
/// has a parameter `plan` of this type and says nothing about it.
struct PanelPlan {
  width: Length,
  height: Length,
  /// By column and row.
  boards: {(Int, Int): PanelBoard},
  /// Rails, boards and tabs without the routed gaps.
  outline: Option<Region> = None,
  tabs: [BreakTab] = [],
  scores: [ScoreLine] = [],
  /// Three marks on each side that no turn of the panel maps onto themselves.
  fiducials: [Point] = [],
  /// Holes for the pins of a machine, one of them further in, so that the panel fits one way only.
  tooling: [Point] = [],
  rules: PanelRules = JlcpcbPanel,
  /// `false` for one board of each design beside each other, which the solver starts from.
  solved: Bool = true,
}

fn unplanned(designs: Int) -> PanelPlan {
  PanelPlan {
    width: 100mm, height: 100mm, solved: false,
    boards: alternate(grid(pitch: (1mm, 1mm), n: (designs, 1)), (0..designs).map((i) => PanelBoard { of: i })),
  }
}

/// A hole for a pin of the stencil printer or the placement machine.
component ToolingHole(d: Length = 2mm, package: Package = MountingHole { drill: d, pad: 0mm }) {}

/// The row of holes a tab breaks at.
component MouseBites(
  n: Int = 5, drill: Length = 0.6mm, pitch: Length = 0.95mm,
  package: Package = MouseBites { n: n, drill: drill, pitch: pitch },
) {}

/// A panel of `of`. `array` states its columns and rows, which the designs fill by turns; without it the panel solver
/// chooses the array with the least waste that the services of the context take, at most `most` of each design.
panel Panel(
  of: [module],
  array: Option<(Int, Int)> = None,
  by: BreakBy = tabs,
  most: Option<Int> = None,
  /// Those of the fab that makes the boards.
  rules: Option<PanelRules> = None,
  plan: PanelPlan = unplanned(of.len),
) {
  let board: {keys(plan.boards): module} = of[plan.boards[index].of]()

  let marks = plan.fiducials
  let fiducial_top: {keys(marks): module} = Fiducial()
  let fiducial_bottom: {keys(marks): module} = Fiducial()
  let holes = plan.tooling
  let tooling: {keys(holes): module} = ToolingHole(d: plan.rules.tooling)

  let bites: {keys(plan.tabs): module} = MouseBites(
    n: plan.rules.bites, drill: plan.rules.bite_drill, pitch: plan.rules.bite_drill + plan.rules.bite_gap,
  )
}
