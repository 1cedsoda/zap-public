/// Packages: the enum a part names its package with, and the data of its land pattern. `std::package::chip` and its
/// siblings hold the `package` modules, `std::package::pattern` says which one stands behind a variant.

use std::units::*

/// The IPC-7351 density level: how much solder fillet the lands leave room for.
enum Density {
  /// Level A: largest lands, for hand soldering and wave.
  Most,
  /// Level B: the default for reflow.
  Nominal,
  /// Level C: smallest lands, for dense boards.
  Least,
}

/// Chip sizes by their imperial code: `I0603` is 1.6 mm x 0.8 mm (1608 metric).
enum ChipSize {
  I01005,
  I0201,
  I0402,
  I0603,
  I0805,
  I1206,
  I1210,
  I1812,
  I2010,
  I2512,
}

/// The packages the standard footprint library generates.
enum Package {
  /// Not decided yet: no footprint, the board shows a placeholder.
  Unspecified,
  /// A two-terminal chip with a resistor's body (thin, short terminations): resistors, ferrite beads.
  Chip(ChipSize),
  /// A two-terminal chip with a capacitor's body (tall): ceramic capacitors, chip inductors, LEDs.
  ChipCap(ChipSize),
  /// SOT-23 with 3, 5 or 6 pins (0.95 mm pitch).
  Sot23(Int),
  /// SOT-223 (TO-261AA): leads 1 to 3 at 2.3 mm on one side, the tab as pad 4 on the other.
  Sot223,
  /// SOT-223 whose tab is numbered as lead 2, which it is tied to: pin 2 has two pads.
  Sot223Tab2,
  /// SOD-123: a two-lead diode package (2.65 x 1.55 mm body), cathode on pad 1.
  Sod123,
  /// SOD-123F: the same with flat leads (2.6 x 1.6 mm body), cathode on pad 1.
  Sod123F,
  /// SOD-323 (1.7 x 1.3 mm body), cathode on pad 1.
  Sod323,
  /// SOD-523 (1.2 x 0.8 mm body), cathode on pad 1.
  Sod523,
  /// SMA (DO-214AC): a power diode's package (4.3 x 2.6 mm body), cathode on pad 1.
  Sma,
  /// SMB (DO-214AA, 4.3 x 3.6 mm body), cathode on pad 1.
  Smb,
  /// SMC (DO-214AB, 6.9 x 5.9 mm body), cathode on pad 1.
  Smc,
  /// SMAF (DO-221AC, 3.5 x 2.55 mm body, flat leads), cathode on pad 1.
  Smaf,
  /// SMBF (4.3 x 3.6 mm body, flat leads), cathode on pad 1.
  Smbf,
  /// A 4.4 mm TSSOP (JEDEC MO-153) with 8, 14, 16, 20 or 24 pins at 0.65 mm.
  Tssop(Int),
  /// A DFN with `pins` (even) on the two long sides of a `width` x `length` body (`length` of `0mm` makes
  /// it square) and an exposed pad of `ep_width` x `ep_length` as the last pad unless zero. `terminal` is how long the terminations are, for
  /// bodies too small for the usual 0.3 to 0.5 mm.
  Dfn { pins: Int, width: Length, length: Length = 0mm, pitch: Length = 0.5mm, ep_width: Length = 0mm, ep_length: Length = 0mm, terminal: Length = 0mm },
  /// A narrow-body (3.9 mm) SOIC with an even number of pins at 1.27 mm.
  Soic(Int),
  /// A narrow SOIC-8 with an exposed pad of `ep_width` x `ep_length` as pad 9 (SO PowerPAD, ESOP-8, HSOP-8).
  SoicEp8 { ep_width: Length = 2.71mm, ep_length: Length = 3.4mm },
  /// A square QFN with `pins` on four sides (a multiple of 4) and an exposed pad as the last pad. `ep`
  /// of `0mm` derives it from the body (`body - 1.3mm`); it is kept 0.15 mm away from the lands.
  Qfn { pins: Int, body: Length, pitch: Length = 0.5mm, ep: Length = 0mm },
  /// Two rows of bent leads by their dimensions, for what has no name here: SOIC-16W, SSOP, MSOP, a TSSOP of any length, and with
  /// 3 or 5 pins a small transistor outline (SC-70, SOT-523). `width` is the body across the leads, `span` from lead tip to lead
  /// tip, `foot` what lies on the board and `lead` its width, each with its tolerance where the drawing has one.
  GullWing { pins: Int, width: Length, length: Length, pitch: Length, span: Length, foot: Length, lead: Length, height: Length, ep_width: Length = 0mm, ep_length: Length = 0mm },
  /// An LQFP or TQFP by its dimensions, as `GullWing`; `length` of `0mm` makes the body square. Where it is longer than wide it has
  /// more pins on the long sides, one for each pitch.
  Qfp { pins: Int, width: Length, length: Length = 0mm, pitch: Length = 0.5mm, span: Length, foot: Length = 0.45mm .. 0.75mm, lead: Length, height: Length = 1.6mm, ep_width: Length = 0mm, ep_length: Length = 0mm },
  /// A no-lead package with pins on four sides that `Qfn` does not draw: with a body that is no square, or without an exposed pad.
  QuadNoLead { pins: Int, width: Length, length: Length, pitch: Length = 0.5mm, ep_width: Length = 0mm, ep_length: Length = 0mm },
  /// SOT-89 with 3 or 5 pins, pin 2 across under the body.
  Sot89(Int),
  /// TO-263 (D2PAK) with leads 1 and 3 and the tab as pad 2, or with leads 1 to 3 and the tab as pad 4.
  To263 { tab: Int = 2 },
  /// A straight through-hole pin header: `rows` (1 or 2) of `n` pins at 2.54, 2.0 or 1.27 mm.
  PinHeader { rows: Int = 1, n: Int, pitch: Length = 2.54mm },
  /// A 16-contact USB Type-C receptacle for USB 2.0, top mount (typical layout); its pads are named after
  /// the pins of `std::connector::UsbCPin`.
  UsbC16,
  /// TO-252 (DPAK) with leads 1 and 3 and the tab as pad 2.
  To252,
  /// TO-252 with leads 1 to 3 and the tab as pad 4.
  To252Tab4,
  /// A 3.2 mm x 2.5 mm ceramic crystal with four pads: 1 and 3 the crystal, 2 and 4 the lid.
  Crystal3225,
  /// Another ceramic crystal by its body and its lands: 2 pads at the ends or 4 at the corners, whose centres are `x` and `y` from
  /// the middle.
  Crystal { pins: Int, length: Length, width: Length, height: Length, land_length: Length, land_width: Length, x: Length, y: Length = 0mm },
  /// A screw terminal block with this many poles at 5.08 mm, the wires from below.
  ScrewTerminal(Int),
  /// A shrouded JST PH header with this many contacts at 2 mm, on the surface, plugged from the side.
  JstPhSide(Int),
  /// An aluminum capacitor in a can on a square `base`, the positive pin as pad 1: `gap` is the space between the terminals,
  /// `terminal` their length and `lead` their width, each with its tolerance.
  AluminumCan { diameter: Length, height: Length, base: Length, gap: Length, terminal: Length, lead: Length },
  /// A square inductor with two lands of `length` x `width`, `gap` apart, as its maker recommends them.
  PowerInductor { side: Length, height: Length, gap: Length, length: Length, width: Length },
  /// A mounting hole (`std::mech::MountingHole`): non-plated with `pad` of `0mm`, else plated with a round
  /// pad of that diameter.
  MountingHole { drill: Length = 3.2mm, pad: Length = 0mm },
  /// A fiducial (`std::mech::Fiducial`): a round pad of `d` without paste, bare of solder mask within `clear`.
  Fiducial { d: Length = 1mm, clear: Length = 2mm },
  /// A spring probe in its receptacle (`std::fixture::TestNeedle`): a hole of `drill` in a land of `land`, and the tip
  /// `reach` above the board.
  SpringProbe { drill: Length = 1.4mm, land: Length = 1.8mm, reach: Length = 8mm },
  /// The row of `n` holes a tab of a panel breaks at (`std::panel::MouseBites`), from centre to centre `pitch`.
  MouseBites { n: Int = 5, drill: Length = 0.6mm, pitch: Length = 0.95mm },
  /// A fixed footprint by name: data a tool registers (an imported KiCad project's
  /// `footprints/<name>.kicad_mod`), not generated from numbers.
  Fixed(String),
  /// A `package` module of the project or a dependency.
  Custom(module(kind: package)),
}

/// The manufacturer's recommended land pattern of one part, as IPC-7351 writes a pair of opposite lands:
/// `z` the outer extent across both lands, `g` the gap between them, `x` the land width. It replaces the
/// computed lands of `Chip`, `ChipCap`, `Sot23`, `Sot223` (the leads), `Sod..`, `Sma`, `Smb`, `Soic`, `SoicEp8`, `Tssop`, `Qfn` and `Dfn`; the courtyard
/// still follows the density level, the other packages ignore it. Lands of `1.1mm x 0.6mm` whose centers
/// are `2.7mm` apart are `Land { z: 3.8mm, g: 1.6mm, x: 0.6mm }`.
struct Land {
  z: Length,
  g: Length,
  x: Length,
}

/// What the drawings of a land pattern take from the board's manufacturer.
struct Style {
  silk_width: Length = 0.12mm,
  /// Between silkscreen and pads.
  silk_clearance: Length = 0.2mm,
}
/// One or several pads by name or number (`1`, `"A4"`, `[1, 10]`): the literals convert (spec section 4.4).
struct PadId { names: [String] }
