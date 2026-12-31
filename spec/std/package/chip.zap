/// Two-terminal chips by their size.

use std::units::*
use std::geometry::*
use std::layout::*
use std::mech::*
use std::package::{ChipSize, Density, Land, Style}
use std::package::ipc::*
use std::package::drawing::*

/// Resistors are thin with short terminations; capacitors and inductors are tall.
enum ChipKind { Resistor, Capacitor }

struct ChipDims { length: Length, width: Length, terminal: Length, height: Length }

/// The resistors follow Yageo RC_L V.14 table 1 (the termination from `I2`, below the body). The capacitors are typical
/// values of Murata's GRM, not yet checked.
fn chip_dims(kind: ChipKind, size: ChipSize) -> ChipDims {
  match (kind, size) {
    // 01005 and the sizes above 1206 are typical values too, for both kinds.
    (Resistor, I01005) => ChipDims { length: 0.4mm ± 0.02mm, width: 0.2mm ± 0.02mm, terminal: 0.07mm .. 0.13mm, height: 0.13mm },
    (Resistor, I1210) => ChipDims { length: 3.1mm ± 0.1mm, width: 2.6mm ± 0.15mm, terminal: 0.3mm .. 0.7mm, height: 0.55mm },
    (Resistor, I1812) => ChipDims { length: 4.5mm ± 0.2mm, width: 3.2mm ± 0.2mm, terminal: 0.3mm .. 0.8mm, height: 0.55mm },
    (Resistor, I2010) => ChipDims { length: 5mm ± 0.1mm, width: 2.5mm ± 0.15mm, terminal: 0.35mm .. 0.85mm, height: 0.55mm },
    (Resistor, I2512) => ChipDims { length: 6.35mm ± 0.1mm, width: 3.1mm ± 0.15mm, terminal: 0.35mm .. 0.85mm, height: 0.55mm },
    (Capacitor, I01005) => ChipDims { length: 0.4mm ± 0.02mm, width: 0.2mm ± 0.02mm, terminal: 0.07mm .. 0.13mm, height: 0.2mm },
    (Capacitor, I1210) => ChipDims { length: 3.2mm ± 0.3mm, width: 2.5mm ± 0.2mm, terminal: 0.3mm .. 0.8mm, height: 1.9mm },
    (Capacitor, I1812) => ChipDims { length: 4.5mm ± 0.4mm, width: 3.2mm ± 0.3mm, terminal: 0.3mm .. 0.9mm, height: 2mm },
    (Capacitor, I2010) => ChipDims { length: 5mm ± 0.3mm, width: 2.5mm ± 0.2mm, terminal: 0.35mm .. 0.85mm, height: 2mm },
    (Capacitor, I2512) => ChipDims { length: 6.3mm ± 0.3mm, width: 3.2mm ± 0.3mm, terminal: 0.35mm .. 0.85mm, height: 2mm },
    (Resistor, I0201) => ChipDims { length: 0.6mm ± 0.03mm, width: 0.3mm ± 0.03mm, terminal: 0.1mm .. 0.2mm, height: 0.23mm },
    (Resistor, I0402) => ChipDims { length: 1mm ± 0.05mm, width: 0.5mm ± 0.05mm, terminal: 0.15mm .. 0.35mm, height: 0.35mm },
    (Resistor, I0603) => ChipDims { length: 1.6mm ± 0.1mm, width: 0.8mm ± 0.1mm, terminal: 0.1mm .. 0.4mm, height: 0.45mm },
    (Resistor, I0805) => ChipDims { length: 2mm ± 0.1mm, width: 1.25mm ± 0.1mm, terminal: 0.15mm .. 0.55mm, height: 0.5mm },
    (Resistor, I1206) => ChipDims { length: 3.1mm ± 0.1mm, width: 1.6mm ± 0.1mm, terminal: 0.25mm .. 0.65mm, height: 0.55mm },
    (Capacitor, I0201) => ChipDims { length: 0.6mm ± 0.03mm, width: 0.3mm ± 0.03mm, terminal: 0.1mm .. 0.2mm, height: 0.3mm },
    (Capacitor, I0402) => ChipDims { length: 1mm ± 0.05mm, width: 0.5mm ± 0.05mm, terminal: 0.15mm .. 0.35mm, height: 0.5mm },
    (Capacitor, I0603) => ChipDims { length: 1.6mm ± 0.1mm, width: 0.8mm ± 0.1mm, terminal: 0.2mm .. 0.5mm, height: 0.8mm },
    (Capacitor, I0805) => ChipDims { length: 2mm ± 0.1mm, width: 1.25mm ± 0.1mm, terminal: 0.2mm .. 0.7mm, height: 0.85mm },
    (Capacitor, I1206) => ChipDims { length: 3.2mm ± 0.2mm, width: 1.6mm ± 0.2mm, terminal: 0.3mm .. 0.8mm, height: 1.15mm },
  }
}

/// The imperial and the metric code of a size.
fn chip_codes(size: ChipSize) -> String {
  match size {
    I01005 => "01005_0402Metric",
    I0201 => "0201_0603Metric",
    I0402 => "0402_1005Metric",
    I0603 => "0603_1608Metric",
    I0805 => "0805_2012Metric",
    I1206 => "1206_3216Metric",
    I1210 => "1210_3225Metric",
    I1812 => "1812_4532Metric",
    I2010 => "2010_5025Metric",
    I2512 => "2512_6332Metric",
  }
}

package ChipPackage(
  kind: ChipKind,
  size: ChipSize,
  density: Density = Nominal, style: Style = Style {},
  land: Option<Land> = None,
  height: Option<Length> = None,
) -> [layout, body] {
  let d = chip_dims(kind, size)
  let small = match size { I01005 | I0201 | I0402 => true, _ => false }
  let goals = goals_of(if small then ChipSmall else Chip, density)
  let l = land.or(computed_land(d.length, d.terminal, d.width, goals))
  let shape = rounded(land_length(l), l.x)
  let p1 = pad("1", shape: shape, at: (-land_center(l), 0mm))
  let p2 = pad("2", shape: shape, at: (land_center(l), 0mm))

  let (hl, hw, t, h) = (middle(d.length) / 2, middle(d.width) / 2, middle(d.terminal), height.or(d.height))
  let core = body(cuboid((-hl + t, -hw, 0mm), (hl - t, hw, h)), material: if kind == Resistor then Epoxy else Ceramic)
  let end1 = body(cuboid((-hl, -hw, 0mm), (-hl + t, hw, h)), material: Metal)
  let end2 = body(cuboid((hl - t, -hw, 0mm), (hl, hw, h)), material: Metal)

  let seen = rect(2 * hl, 2 * hw)
  let family = if kind == Resistor then "R" else "C"
  footprint("{family}_{chip_codes(size)}_{suffix(density, land)}")
  yard([p1, p2], seen, goals.courtyard)
  assembled(seen)
  silkscreen([p1, p2], seen, style: style)
}
