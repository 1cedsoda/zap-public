/// Test fixtures (spec section 12.12): a board with a needle under each place where a net of another board can be touched.
/// A fixture is a design like any other: `Fixture` is an ordinary board with parameters, and a project states one of its own
/// as well. All it takes from the board under test is a `NeedlePlan`.
///
/// ```
/// context Bench { root: Fixture(plan: needles(of: Main())), target: JlcpcbStandard2L }
/// ```

use std::units::*
use std::electrical::*
use std::geometry::*
use std::layers::Side
use std::connector::PinHeader
use std::layout
use std::layout::*
use std::mech::{MountingHole, body}
use std::model::contacts
use std::package::*
use std::package::drawing::*
use std::package::ipc::*

/// Where a needle meets the board under test: the net, the middle of the place and its least width.
struct Needle { net: String, at: Point, width: Length }
/// A hole of the board under test that a pin of the fixture goes into.
struct Guide { at: Point, d: Length }

/// What a fixture has to know of the board `of`. It is seen from above the needles, with the board lying on them: from
/// `bottom` its top side is up and its coordinates are those of the fixture, from `top` it lies on its face and x is mirrored.
///
/// `needles` asks for one. The board under test is laid out as it is alone, from its own pins, and the answer goes to the
/// parameter of the root of a context that has the question.
struct NeedlePlan {
  of: module,
  /// The side with the needles.
  side: Side = bottom,
  /// Places that are narrower are left out.
  min_width: Length = 0.6mm,
  /// The least distance between two needles.
  pitch: Length = 1.9mm,
  /// By net, one for each that can be touched.
  needles: [Needle] = [],
  guides: [Guide] = [],
  /// Of the board under test; `None` until it is laid out.
  outline: Option<Region> = None,
  /// Its lower left and its upper right corner.
  low: Point = (0mm, 0mm),
  high: Point = (50mm, 50mm),
  solved: Bool = false,
}

fn needles(
  of: module, side: Side = bottom, min_width: Length = 0.6mm, pitch: Length = 1.9mm,
) -> NeedlePlan {
  NeedlePlan { of, side, min_width, pitch }
}

/// A spring probe in its receptacle, soldered from below. The sizes are ours for the common ones of 1.36 mm at a pitch of
/// 1.9 mm: compare them with the drawing of the probe you buy.
component TestNeedle(
  drill: Length = 1.4mm, land: Length = 1.8mm, reach: Length = 8mm,
  package: Package = SpringProbe { drill: drill, land: land, reach: reach },
) {
  port p: Net
  contacts([p])
}

/// A pin that is pressed into a hole of its own size and reaches through the hole of the board under test, which has 0.2 mm
/// of play around it.
package GuidePinPackage(d: Length, reach: Length) -> [layout, body] {
  let hole = layout::pad("1", shape: circle(d), at: (0mm, 0mm), layers: through, drill: d, plated: false)
  let pin = body(cylinder(d: d - 0.2mm, height: reach + 6mm), at: (0mm, 0mm, -1.6mm), material: Metal)

  let seen = rect(d, d)
  footprint("GuidePin_{d / 1mm}mm")
  yard([hole], seen, 1mm)
  assembled(seen)
}
/// Holds the board under test by one of its holes, of `d`.
component GuidePin(d: Length, reach: Length = 8mm, package: Package = Custom(GuidePinPackage(d: d, reach: reach))) {}

/// A fixture with a needle for each net of `plan`, wired one to one to a header: pin `i + 1` has the net of
/// `plan.needles[i]`, whose name is printed beside it. The board under test rests `reach` above it.
board Fixture(
  plan: NeedlePlan,
  /// What is left around the board under test.
  margin: Length = 10mm,
  reach: Length = 8mm,
) {
  /// Where the board under test stands on the fixture: `place(board, at: fixture.seat, tilt: fixture.turn)`.
  out seat: Point3 = (0mm, 0mm, reach + 1.6mm)
  out turn: (Angle, Angle) = if plan.side == bottom then (0deg, 0deg) else (0deg, 180deg)

  let n = max(plan.needles.len, 1)
  net wire: [Net; n]
  let needle: [TestNeedle; plan.needles.len] = TestNeedle(reach: reach) { p: wire[index] }
  let header = PinHeader(n: n, i_rated: 1A) { pin: wire }
  let guide: [GuidePin; plan.guides.len] = GuidePin(d: plan.guides[index].d, reach: reach)
  let foot: [MountingHole; 4] = MountingHole()
}
