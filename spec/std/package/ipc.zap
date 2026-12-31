/// The land calculation of IPC-7351: from the toleranced dimensions of a package, the solder fillets of a density
/// level and the tolerances of board and placement, the outer extent `z`, the inner gap `g` and the width `x` of a pair
/// of lands. Tolerances add up as a root sum of squares, as in IPC-7351B. Lands lie on a grid of 0.01 mm: `z` and `x`
/// round up and `g` down, so that rounding never shrinks a land. The fillets follow the standard as commonly reproduced
///; the standard itself was not at hand, so single values are unverified.

use std::units::*
use std::package::{Density, Land}

/// The kinds of termination with fillets of their own.
enum Leads {
  /// End caps of chips below 0603.
  ChipSmall,
  /// End caps of chips from 0603.
  Chip,
  /// Leads that bend down and out (SOIC, SOT-23).
  GullWing,
  /// Terminations under the body (QFN, DFN).
  NoLead,
}

/// Solder fillets, and how far the courtyard reaches beyond pads and body.
struct Goals { toe: Length, heel: Length, side: Length, courtyard: Length }

/// The tolerances of the board's copper and of the placement.
struct Process { fab: Length = 50µm, place: Length = 50µm }

fn by_density(density: Density, most: Length, nominal: Length, least: Length) -> Length {
  match density { Most => most, Nominal => nominal, Least => least }
}

/// How far the courtyard reaches where the lands come from a drawing and not from a table of fillets.
fn courtyard_excess(density: Density) -> Length { by_density(density, 0.5mm, 0.25mm, 0.1mm) }

fn goals_of(leads: Leads, density: Density) -> Goals {
  match leads {
    ChipSmall => Goals {
      toe: by_density(density, 0.3mm, 0.2mm, 0.1mm),
      heel: 0mm,
      side: by_density(density, 0.05mm, 0mm, -0.05mm),
      courtyard: by_density(density, 0.2mm, 0.15mm, 0.1mm),
    },
    Chip => Goals {
      toe: by_density(density, 0.55mm, 0.35mm, 0.15mm),
      heel: 0mm,
      side: by_density(density, 0.05mm, 0mm, -0.05mm),
      courtyard: courtyard_excess(density),
    },
    GullWing => Goals {
      toe: by_density(density, 0.55mm, 0.35mm, 0.15mm),
      heel: by_density(density, 0.45mm, 0.35mm, 0.25mm),
      side: by_density(density, 0.05mm, 0.03mm, 0.01mm),
      courtyard: courtyard_excess(density),
    },
    NoLead => Goals {
      toe: by_density(density, 0.4mm, 0.3mm, 0.2mm),
      heel: 0mm,
      side: -0.04mm,
      courtyard: courtyard_excess(density),
    },
  }
}

fn round_up(v: Length, grid: Length = 10µm) -> Length { ceil(v / grid) * grid }
fn round_down(v: Length, grid: Length = 10µm) -> Length { floor(v / grid) * grid }

/// The root of the sum of squares, to the nearest nanometre.
fn rss(a: Length, b: Length, c: Length = 0mm) -> Length {
  round(sqrt((a / 1nm) ^ 2 + (b / 1nm) ^ 2 + (c / 1nm) ^ 2)) * 1nm
}

/// The middle of a range.
fn middle(v: Length) -> Length { (v.min + v.max) / 2 }
fn tolerance(v: Length) -> Length { v.max - v.min }

/// Lands for terminations of the length `terminal` and the width `width`, `span` apart from end to end:
///
///     z = span.min + 2 toe + rss(span, fab, place)
///     g = s - 2 heel - rss(cs, fab, place)
///     x = width.min + 2 side + rss(width, fab, place)
///
/// with the tolerance `cs = rss(span, terminal, terminal)` of the gap between the terminations and its maximum `s`, less
/// half of what the root sum of squares takes from the worst case.
fn computed_land(span: Length, terminal: Length, width: Length, goals: Goals, process: Process = Process {}) -> Land {
  let gap_least = span.min - 2 * terminal.max
  let gap_most = span.max - 2 * terminal.min
  let cs = rss(tolerance(span), tolerance(terminal), tolerance(terminal))
  let gap = gap_most - round_down((gap_most - gap_least - cs) / 2, grid: 1nm)
  Land {
    z: round_up(span.min + 2 * goals.toe + rss(tolerance(span), process.fab, process.place)),
    g: max(round_down(gap - 2 * goals.heel - rss(cs, process.fab, process.place)), 0mm),
    x: round_up(width.min + 2 * goals.side + rss(tolerance(width), process.fab, process.place)),
  }
}

/// The length of one land of a pair.
fn land_length(l: Land) -> Length { (l.z - l.g) / 2 }
/// How far the centre of a land is from the centre of the pair.
fn land_center(l: Land) -> Length { (l.z + l.g) / 4 }
